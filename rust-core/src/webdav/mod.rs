use crate::fs_util::{atomic_write_bytes, ensure_private_dir};
use crate::journal;
use crate::limits::keychain_refusal;
use crate::proxy::build_http_client;
use crate::sync_store::{build_local_wire_documents, merge_imported_rows, serialize_kind, stable_rows_hash};
use anyhow::{bail, Result};
use chrono::Utc;
use quick_xml::events::Event;
use quick_xml::Reader;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const WEBDAV_SERVICE: &str = "tokentracker-fork-webdav";
const WEBDAV_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebdavConfig {
    pub url: String,
    pub username: String,
    #[serde(default = "default_dir")]
    pub directory: String,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default = "default_true")]
    pub sync_titles: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_interval")]
    pub interval_minutes: u64,
}

fn default_dir() -> String {
    "tokentracker-fork".to_string()
}
fn default_true() -> bool {
    true
}
fn default_interval() -> u64 {
    5
}

pub fn normalize_config(raw: &Value) -> Option<WebdavConfig> {
    let url = raw
        .get("url")
        .and_then(|v| v.as_str())?
        .trim()
        .trim_end_matches('/')
        .to_string();
    let parsed = url::Url::parse(&url).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let username = raw
        .get("username")
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if username.is_empty() {
        return None;
    }
    let directory = raw
        .get("directory")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tokentracker-fork")
        .trim_matches('/')
        .to_string();
    Some(WebdavConfig {
        url,
        username,
        directory,
        device_name: raw
            .get("device_name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        sync_titles: raw
            .get("sync_titles")
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        enabled: raw.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
        interval_minutes: raw
            .get("interval_minutes")
            .and_then(|v| v.as_u64())
            .filter(|&n| n > 0)
            .unwrap_or(5),
    })
}

pub fn config_path(tracker_dir: &Path) -> PathBuf {
    tracker_dir.join("webdav").join("config.json")
}

pub fn state_path(tracker_dir: &Path) -> PathBuf {
    tracker_dir.join("webdav").join("state.json")
}

pub fn read_config(tracker_dir: &Path) -> Option<Value> {
    fs::read(config_path(tracker_dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn write_config(tracker_dir: &Path, cfg: &Value) -> Result<()> {
    let dir = tracker_dir.join("webdav");
    ensure_private_dir(&dir)?;
    atomic_write_bytes(&config_path(tracker_dir), serde_json::to_string_pretty(cfg)?.as_bytes())?;
    Ok(())
}

fn secret_file(tracker_dir: &Path) -> PathBuf {
    tracker_dir.join("webdav").join("credential.bin")
}

// --- Windows DPAPI native bindings ------------------------------------------
#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            null(),
            null(),
            null(),
            null(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!("DPAPI CryptProtectData failed");
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Ok(res)
}

#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};

    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut out_blob = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            null_mut(),
            null(),
            null(),
            null(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 {
        bail!("DPAPI CryptUnprotectData failed");
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    let res = slice.to_vec();
    unsafe {
        LocalFree(out_blob.pbData as _);
    }
    Ok(res)
}

pub fn save_password(tracker_dir: &Path, username: &str, password: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if !keychain_refusal::is_keychain_disabled_by_env() {
            let out = std::process::Command::new("security")
                .args([
                    "add-generic-password",
                    "-s",
                    WEBDAV_SERVICE,
                    "-a",
                    username,
                    "-w",
                    password,
                    "-U",
                ])
                .output()?;
            if !out.status.success() {
                bail!("Keychain rejected WebDAV password save");
            }
            let _ = keychain_refusal::clear_refused(tracker_dir, &format!("webdav:{username}"));
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        let blob = dpapi_protect(password.as_bytes())?;
        ensure_private_dir(&tracker_dir.join("webdav"))?;
        atomic_write_bytes(&secret_file(tracker_dir), &blob)?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = username;
        ensure_private_dir(&tracker_dir.join("webdav"))?;
        atomic_write_bytes(&secret_file(tracker_dir), password.as_bytes())?;
        Ok(())
    }
}

pub fn load_password(tracker_dir: &Path, username: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let refusal_key = format!("webdav:{username}");
        if !keychain_refusal::is_refused(tracker_dir, &refusal_key) {
            if let Ok(out) = std::process::Command::new("security")
                .args([
                    "find-generic-password",
                    "-s",
                    WEBDAV_SERVICE,
                    "-a",
                    username,
                    "-w",
                ])
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                } else {
                    let err_txt = String::from_utf8_lossy(&out.stderr);
                    if keychain_refusal::looks_like_keychain_denial(out.status.code(), &err_txt) {
                        let _ = keychain_refusal::mark_refused(tracker_dir, &refusal_key);
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Ok(bytes) = fs::read(secret_file(tracker_dir)) {
            if let Ok(plain) = dpapi_unprotect(&bytes) {
                let s = String::from_utf8_lossy(&plain).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(bytes) = fs::read(secret_file(tracker_dir)) {
            let s = String::from_utf8_lossy(&bytes).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn clear_password(tracker_dir: &Path, username: &str) {
    #[cfg(target_os = "macos")]
    if !keychain_refusal::is_keychain_disabled_by_env() {
        let _ = std::process::Command::new("security")
            .args([
                "delete-generic-password",
                "-s",
                WEBDAV_SERVICE,
                "-a",
                username,
            ])
            .output();
    }
    let _ = fs::remove_file(secret_file(tracker_dir));
}

pub struct WebdavClient {
    base_url: String,
    username: String,
    password: String,
    http: reqwest::Client,
}

impl WebdavClient {
    pub fn new(tracker_dir: &Path, base_url: &str, username: &str, password: &str) -> Result<Self> {
        let http = build_http_client(tracker_dir, WEBDAV_TIMEOUT, false)?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            username: username.to_string(),
            password: password.to_string(),
            http,
        })
    }

    pub fn allow_insecure_for_test(base_url: &str, username: &str, password: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(WEBDAV_TIMEOUT)
            .no_proxy()
            .build()?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            username: username.to_string(),
            password: password.to_string(),
            http,
        })
    }

    fn full_url(&self, rel: &str) -> String {
        let r = if rel.starts_with('/') {
            rel.to_string()
        } else {
            format!("/{rel}")
        };
        format!("{}{}", self.base_url, r)
    }

    pub async fn ensure_collection(&self, rel: &str) -> Result<bool> {
        let mkcol = Method::from_bytes(b"MKCOL")?;
        let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
        let mut cur = String::new();
        for seg in parts {
            cur.push('/');
            cur.push_str(seg);
            let resp = self
                .http
                .request(mkcol.clone(), self.full_url(&cur))
                .basic_auth(&self.username, Some(&self.password))
                .send()
                .await?;
            let st = resp.status().as_u16();
            if !(200..300).contains(&st) && st != 405 && st != 301 {
                if st == 401 || st == 403 {
                    bail!("WebDAV auth failed ({st})");
                }
                if st == 409 {
                    continue;
                }
            }
        }
        Ok(true)
    }

    pub async fn probe_capabilities(&self, rel: &str) -> Result<(String, Vec<String>)> {
        let resp = self
            .http
            .request(Method::OPTIONS, self.full_url(rel))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        let dav = resp
            .headers()
            .get("dav")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("1")
            .to_string();
        let allowed: Vec<String> = resp
            .headers()
            .get("allow")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("GET,PUT,MKCOL,DELETE,PROPFIND")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Ok((dav, allowed))
    }

    pub async fn get_bytes(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        let resp = self
            .http
            .get(self.full_url(rel))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if resp.status() == StatusCode::UNAUTHORIZED || resp.status() == StatusCode::FORBIDDEN {
            bail!("WebDAV unauthorized ({})", resp.status().as_u16());
        }
        if !resp.status().is_success() {
            bail!("WebDAV GET {} returned {}", rel, resp.status().as_u16());
        }
        Ok(Some(resp.bytes().await?.to_vec()))
    }

    pub async fn put_bytes(&self, rel: &str, body: Vec<u8>, content_type: &str) -> Result<()> {
        let resp = self
            .http
            .put(self.full_url(rel))
            .basic_auth(&self.username, Some(&self.password))
            .header("Content-Type", content_type)
            .body(body)
            .send()
            .await?;
        let st = resp.status();
        if st == StatusCode::UNAUTHORIZED || st == StatusCode::FORBIDDEN {
            bail!("WebDAV unauthorized ({})", st.as_u16());
        }
        if !st.is_success() {
            bail!("WebDAV PUT {} returned {}", rel, st.as_u16());
        }
        Ok(())
    }

    pub async fn delete_path(&self, rel: &str) -> Result<()> {
        let resp = self
            .http
            .delete(self.full_url(rel))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            bail!("WebDAV DELETE {} returned {}", rel, resp.status().as_u16());
        }
        Ok(())
    }

    pub async fn propfind_children(&self, rel: &str) -> Result<Vec<String>> {
        let propfind = Method::from_bytes(b"PROPFIND")?;
        let resp = self
            .http
            .request(propfind, self.full_url(rel))
            .basic_auth(&self.username, Some(&self.password))
            .header("Depth", "1")
            .send()
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() && resp.status().as_u16() != 207 {
            bail!("WebDAV PROPFIND {} returned {}", rel, resp.status().as_u16());
        }
        let xml = resp.text().await?;
        Ok(parse_propfind_hrefs(&xml))
    }
}

fn parse_propfind_hrefs(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    let mut hrefs = Vec::new();
    let mut in_href = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if name == "href" {
                    in_href = true;
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_lowercase();
                if name == "href" {
                    in_href = false;
                }
            }
            Ok(Event::Text(e)) if in_href => {
                if let Ok(t) = e.unescape() {
                    let s = t.trim().to_string();
                    if !s.is_empty() {
                        hrefs.push(s);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    hrefs
}

pub async fn sync_now_with_client(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    client: &WebdavClient,
    cfg: &WebdavConfig,
) -> Result<Value> {
    let base = format!("/{}", cfg.directory.trim_matches('/'));
    let own_dir = format!("{base}/devices/{machine_id}");
    client.ensure_collection(&own_dir).await?;

    let dev_name = cfg
        .device_name
        .clone()
        .unwrap_or_else(crate::paths::get_system_device_name);
    let dev_info = json!({
        "id": machine_id,
        "name": dev_name,
        "platform": if cfg!(target_os = "macos") { "darwin" } else if cfg!(target_os = "windows") { "win32" } else { "linux" },
        "updated_at": Utc::now().to_rfc3339(),
    });
    client
        .put_bytes(
            &format!("{own_dir}/device.json"),
            serde_json::to_vec_pretty(&dev_info)?,
            "application/json",
        )
        .await?;

    let state_file = state_path(tracker_dir);
    let mut state = journal::read_store(&state_file, json!({}))?
        .as_object()
        .cloned()
        .unwrap_or_default();

    let docs = build_local_wire_documents(home, tracker_dir, machine_id, cfg.sync_titles)?;
    let mut input_hashes: Map<String, Value> = state
        .get("input_hashes")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut state_docs: Map<String, Value> = state
        .get("docs")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let mut uploaded = 0usize;
    for (kind, rows) in &docs {
        let h = stable_rows_hash(rows);
        let prev_h = input_hashes.get(*kind).and_then(|v| v.as_str());
        let prev_seq = state_docs
            .get(*kind)
            .and_then(|k| k.get("seq"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if prev_h == Some(h.as_str()) && prev_seq > 0 {
            continue;
        }
        let next_seq = prev_seq + 1;
        let payload = serialize_kind(kind, machine_id, next_seq, None, rows)?;
        client
            .put_bytes(
                &format!("{own_dir}/{kind}.jsonl"),
                payload.into_bytes(),
                "application/x-ndjson",
            )
            .await?;
        input_hashes.insert((*kind).to_string(), json!(h));
        state_docs.insert((*kind).to_string(), json!({ "seq": next_seq }));
        uploaded += 1;
    }

    // Pull other devices
    let devices_root = format!("{base}/devices");
    let hrefs = client.propfind_children(&devices_root).await.unwrap_or_default();
    let mut seen_devs: HashSet<String> = HashSet::new();
    for href in hrefs {
        let trimmed = href.trim_end_matches('/');
        let seg = trimmed.rsplit('/').next().unwrap_or("");
        if seg.is_empty() || seg == "devices" || seg == machine_id {
            continue;
        }
        if !seen_devs.insert(seg.to_string()) {
            continue;
        }
        let dev_import_dir = tracker_dir.join("webdav").join("imports").join(seg);
        let _ = ensure_private_dir(&dev_import_dir);
        if let Ok(Some(dev_bytes)) = client.get_bytes(&format!("{devices_root}/{seg}/device.json")).await {
            if let Ok(dv) = serde_json::from_slice::<Value>(&dev_bytes) {
                let _ = journal::write_store(&dev_import_dir.join("device.json"), &dv);
            }
        }
        let imports_root = tracker_dir.join("webdav").join("imports");
        for kind in ["buckets", "projects", "sessions", "prefs"] {
            if let Ok(Some(raw)) = client.get_bytes(&format!("{devices_root}/{seg}/{kind}.jsonl")).await {
                if let Ok(txt) = String::from_utf8(raw) {
                    let _ = merge_imported_rows(&imports_root, seg, kind, &txt);
                }
            }
        }
    }

    // Clear stale failure banners upon success
    state.insert("last_success_at".to_string(), json!(Utc::now().to_rfc3339()));
    state.insert("last_failure".to_string(), Value::Null);
    state.insert("partial".to_string(), json!(false));
    state.insert("paused_auth".to_string(), json!(false));
    state.insert("input_hashes".to_string(), Value::Object(input_hashes));
    state.insert("docs".to_string(), Value::Object(state_docs));
    journal::write_store(&state_file, &Value::Object(state))?;

    Ok(json!({
        "ok": true,
        "uploaded": uploaded,
        "remote_devices": seen_devs.len(),
    }))
}

pub async fn sync_now(home: &Path, tracker_dir: &Path, machine_id: &str) -> Result<Value> {
    let raw = read_config(tracker_dir)
        .ok_or_else(|| anyhow::anyhow!("WebDAV not configured"))?;
    let cfg = normalize_config(&raw)
        .ok_or_else(|| anyhow::anyhow!("Invalid WebDAV configuration (HTTPS required)"))?;
    let pass = load_password(tracker_dir, &cfg.username)
        .ok_or_else(|| anyhow::anyhow!("Missing WebDAV password"))?;
    let client = WebdavClient::new(tracker_dir, &cfg.url, &cfg.username, &pass)?;
    match sync_now_with_client(home, tracker_dir, machine_id, &client, &cfg).await {
        Ok(res) => Ok(res),
        Err(e) => {
            let state_file = state_path(tracker_dir);
            let mut st = journal::read_store(&state_file, json!({}))
                .unwrap_or_else(|_| json!({}))
                .as_object()
                .cloned()
                .unwrap_or_default();
            st.insert("last_failure".to_string(), json!({
                "at": Utc::now().to_rfc3339(),
                "message": e.to_string(),
            }));
            st.insert("partial".to_string(), json!(true));
            let _ = journal::write_store(&state_file, &Value::Object(st));
            Err(e)
        }
    }
}

pub fn status_summary(tracker_dir: &Path, machine_id: &str) -> Value {
    let raw = read_config(tracker_dir).unwrap_or_else(|| json!({}));
    let url = raw.get("url").and_then(|v| v.as_str()).unwrap_or("");
    let username = raw.get("username").and_then(|v| v.as_str()).unwrap_or("");
    let configured = normalize_config(&raw).is_some();
    let has_password = if !username.is_empty() {
        load_password(tracker_dir, username).is_some()
    } else {
        false
    };
    let state = journal::read_store(&state_path(tracker_dir), json!({}))
        .unwrap_or_else(|_| json!({}));
    json!({
        "configured": configured,
        "has_password": has_password,
        "enabled": raw.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
        "url": url,
        "username": username,
        "directory": raw.get("directory").and_then(|v| v.as_str()).unwrap_or("tokentracker-fork"),
        "device_name": raw.get("device_name").cloned().unwrap_or(Value::Null),
        "sync_titles": raw.get("sync_titles").and_then(|v| v.as_bool()).unwrap_or(true),
        "interval_minutes": raw.get("interval_minutes").and_then(|v| v.as_u64()).unwrap_or(5),
        "machine_id": machine_id,
        "last_success_at": state.get("last_success_at").cloned().unwrap_or(Value::Null),
        "last_failure": state.get("last_failure").cloned().unwrap_or(Value::Null),
        "partial": state.get("partial").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}
