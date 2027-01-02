use crate::fs_util::{atomic_write_bytes, ensure_private_dir};
use crate::journal;
use crate::webdav::{load_password, normalize_config, read_config, WebdavClient};
use anyhow::Result;
use chrono::Utc;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const MAX_PAYLOAD_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct LocalSessionItem {
    pub agent: String,
    pub session_id: String,
    pub title: String,
    pub updated_at: Option<String>,
    pub size_bytes: u64,
    pub paths: Vec<PathBuf>,
}

fn dir_size(p: &Path) -> u64 {
    if p.is_file() {
        return fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    }
    WalkDir::new(p)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum()
}

pub fn discover_local_items(home: &Path, tracker_dir: &Path) -> Vec<LocalSessionItem> {
    let mut items = Vec::new();
    let reg_path = tracker_dir.join("session-sync").join("registry.json");
    let imported_keys: HashSet<String> = fs::read(&reg_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("imported").and_then(|x| x.as_object()).cloned())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();

    // 1. Codex rollouts
    for sub in ["sessions", "archived_sessions"] {
        let dir = home.join(".codex").join(sub);
        if !dir.is_dir() {
            continue;
        }
        for e in WalkDir::new(&dir).into_iter().flatten() {
            if !e.file_type().is_file() {
                continue;
            }
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst")) {
                let sid = name
                    .trim_end_matches(".jsonl.zst")
                    .trim_end_matches(".jsonl")
                    .to_string();
                let sz = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                items.push(LocalSessionItem {
                    agent: "codex".to_string(),
                    session_id: sid.clone(),
                    title: sid,
                    updated_at: e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .and_then(|d| chrono::DateTime::from_timestamp(d.as_secs() as i64, 0))
                        .map(|dt| dt.to_rfc3339()),
                    size_bytes: sz,
                    paths: vec![p.to_path_buf()],
                });
            }
        }
    }

    // 2. ZCode SQLite sessions
    let zdb = home.join(".zcode/cli/db/db.sqlite");
    if zdb.is_file() {
        if let Ok(conn) = Connection::open_with_flags(
            &zdb,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            if let Ok(mut stmt) = conn.prepare("SELECT id, COALESCE(title, id), COALESCE(updated_at, 0) FROM sessions LIMIT 500") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                }) {
                    for (sid, title, ua) in rows.flatten() {
                        if imported_keys.contains(&format!("zcode:{sid}")) {
                            continue;
                        }
                        let ts = if ua > 0 {
                            let ms = if ua < 10_000_000_000 { ua * 1000 } else { ua };
                            chrono::DateTime::<Utc>::from_timestamp_millis(ms)
                                .map(|d| d.to_rfc3339())
                        } else {
                            None
                        };
                        items.push(LocalSessionItem {
                            agent: "zcode".to_string(),
                            session_id: sid,
                            title,
                            updated_at: ts,
                            size_bytes: 4096,
                            paths: vec![zdb.clone()],
                        });
                    }
                }
            }
        }
    }

    // 3. Antigravity cascades
    let agy_brain = home.join(".gemini/antigravity/brain");
    if agy_brain.is_dir() {
        if let Ok(entries) = fs::read_dir(&agy_brain) {
            for e in entries.flatten() {
                if !e.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
                    continue;
                }
                let sid = e.file_name().to_string_lossy().to_string();
                let sz = dir_size(&e.path());
                let db = home
                    .join(".gemini/antigravity/conversations")
                    .join(format!("{sid}.db"));
                let mut ps = vec![e.path()];
                if db.is_file() {
                    ps.push(db);
                }
                items.push(LocalSessionItem {
                    agent: "antigravity".to_string(),
                    session_id: sid.clone(),
                    title: sid,
                    updated_at: None,
                    size_bytes: sz,
                    paths: ps,
                });
            }
        }
    }

    items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    items
}

pub fn list_local_json(home: &Path, tracker_dir: &Path) -> Value {
    let items = discover_local_items(home, tracker_dir);
    let out: Vec<Value> = items
        .into_iter()
        .map(|i| {
            json!({
                "agent": i.agent,
                "sessionId": i.session_id,
                "title": i.title,
                "updatedAt": i.updated_at,
                "sizeBytes": i.size_bytes,
            })
        })
        .collect();
    json!({ "ok": true, "items": out })
}

fn webdav_client_for(tracker_dir: &Path) -> Result<(WebdavClient, String)> {
    let raw = read_config(tracker_dir).ok_or_else(|| anyhow::anyhow!("WebDAV not configured"))?;
    let cfg = normalize_config(&raw)
        .ok_or_else(|| anyhow::anyhow!("Invalid WebDAV configuration"))?;
    let pass = load_password(tracker_dir, &cfg.username)
        .ok_or_else(|| anyhow::anyhow!("Missing WebDAV password"))?;
    let client = WebdavClient::new(tracker_dir, &cfg.url, &cfg.username, &pass)?;
    let root = format!("/{}/session-sync", cfg.directory.trim_matches('/'));
    Ok((client, root))
}

fn gzip_compress(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(bytes)?;
    Ok(enc.finish()?)
}

fn gzip_decompress(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut dec = GzDecoder::new(bytes);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)?;
    Ok(out)
}

pub async fn start_upload(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    requested_items: &[Value],
) -> Result<Value> {
    let (client, root) = webdav_client_for(tracker_dir)?;
    client.ensure_collection(&root).await?;
    let local_all = discover_local_items(home, tracker_dir);

    let ss_dir = tracker_dir.join("session-sync");
    ensure_private_dir(&ss_dir)?;
    let mut uploaded = Vec::new();

    for req_item in requested_items {
        let agent = req_item
            .get("agent")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let sid = req_item
            .get("sessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let Some(found) = local_all
            .iter()
            .find(|i| i.agent == agent && i.session_id == sid)
        else {
            continue;
        };

        let mut files_payload = Vec::new();
        for p in &found.paths {
            if p.is_file() {
                if let Ok(raw) = fs::read(p) {
                    if raw.len() <= MAX_PAYLOAD_BYTES {
                        let b64 = base64::Engine::encode(
                            &base64::engine::general_purpose::STANDARD,
                            &raw,
                        );
                        files_payload.push(json!({
                            "name": p.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
                            "base64": b64,
                        }));
                    }
                }
            }
        }
        let bundle = json!({
            "version": 1,
            "agent": agent,
            "sessionId": sid,
            "sourceDevice": machine_id,
            "uploadedAt": Utc::now().to_rfc3339(),
            "files": files_payload,
        });
        let gz = gzip_compress(serde_json::to_string(&bundle)?.as_bytes())?;
        let agent_dir = format!("{root}/{agent}");
        client.ensure_collection(&agent_dir).await?;
        let rel = format!("{agent_dir}/{sid}.json.gz");
        client.put_bytes(&rel, gz, "application/gzip").await?;
        uploaded.push(json!({ "agent": agent, "sessionId": sid }));
    }

    let _ = update_job_status(tracker_dir, "upload", uploaded.len());
    Ok(json!({ "ok": true, "uploaded": uploaded }))
}

pub async fn refresh_remote(tracker_dir: &Path) -> Result<Value> {
    let (client, root) = webdav_client_for(tracker_dir)?;
    let mut remote_items = Vec::new();
    for agent in ["codex", "zcode", "antigravity"] {
        let dir = format!("{root}/{agent}");
        if let Ok(hrefs) = client.propfind_children(&dir).await {
            for h in hrefs {
                let seg = h.trim_end_matches('/').rsplit('/').next().unwrap_or("");
                if let Some(sid) = seg.strip_suffix(".json.gz") {
                    remote_items.push(json!({
                        "agent": agent,
                        "sessionId": sid,
                        "path": format!("{dir}/{seg}"),
                    }));
                }
            }
        }
    }
    let ss_dir = tracker_dir.join("session-sync");
    ensure_private_dir(&ss_dir)?;
    let cache = json!({
        "updatedAt": Utc::now().to_rfc3339(),
        "items": remote_items,
    });
    journal::write_store(&ss_dir.join("remote-cache.json"), &cache)?;
    Ok(json!({ "ok": true, "items": cache["items"].clone() }))
}

pub fn list_remote_cached(tracker_dir: &Path) -> Value {
    let cache_path = tracker_dir.join("session-sync").join("remote-cache.json");
    let v = journal::read_store(&cache_path, json!({ "items": [] }))
        .unwrap_or_else(|_| json!({ "items": [] }));
    json!({
        "ok": true,
        "items": v.get("items").cloned().unwrap_or_else(|| json!([])),
        "updatedAt": v.get("updatedAt").cloned().unwrap_or(Value::Null),
    })
}

pub async fn start_import(
    home: &Path,
    tracker_dir: &Path,
    requested_items: &[Value],
) -> Result<Value> {
    let (client, root) = webdav_client_for(tracker_dir)?;
    let ss_dir = tracker_dir.join("session-sync");
    ensure_private_dir(&ss_dir)?;
    let backups_dir = ss_dir.join("backups");
    ensure_private_dir(&backups_dir)?;

    let reg_path = ss_dir.join("registry.json");
    let mut reg = journal::read_store(&reg_path, json!({ "imported": {} }))?
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut imported_map: Map<String, Value> = reg
        .get("imported")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let mut imported_out = Vec::new();
    for item in requested_items {
        let agent = item.get("agent").and_then(|v| v.as_str()).unwrap_or("");
        let sid = item.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
        let rel = format!("{root}/{agent}/{sid}.json.gz");
        let Some(gz) = client.get_bytes(&rel).await? else {
            continue;
        };
        let plain = gzip_decompress(&gz)?;
        let bundle: Value = serde_json::from_slice(&plain)?;
        if let Some(files) = bundle.get("files").and_then(|v| v.as_array()) {
            let dest_dir = match agent {
                "codex" => home.join(".codex/sessions/imported"),
                "antigravity" => home.join(".gemini/antigravity/brain").join(sid),
                _ => ss_dir.join("imported").join(agent).join(sid),
            };
            ensure_private_dir(&dest_dir)?;
            for f in files {
                if let (Some(fname), Some(b64)) = (
                    f.get("name").and_then(|v| v.as_str()),
                    f.get("base64").and_then(|v| v.as_str()),
                ) {
                    let safe_name = Path::new(fname)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("session.dat");
                    if let Ok(raw) =
                        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64)
                    {
                        let target = dest_dir.join(safe_name);
                        if target.is_file() {
                            // Backup conflict before overwriting
                            if let Ok(existing) = fs::read(&target) {
                                let bname = format!("{agent}_{sid}_{safe_name}.bak");
                                let _ = atomic_write_bytes(&backups_dir.join(bname), &existing);
                            }
                        }
                        let _ = atomic_write_bytes(&target, &raw);
                    }
                }
            }
        }
        imported_map.insert(
            format!("{agent}:{sid}"),
            json!({
                "agent": agent,
                "sessionId": sid,
                "importedAt": Utc::now().to_rfc3339(),
            }),
        );
        imported_out.push(json!({ "agent": agent, "sessionId": sid }));
    }

    reg.insert("imported".to_string(), Value::Object(imported_map));
    journal::write_store(&reg_path, &Value::Object(reg))?;
    let _ = update_job_status(tracker_dir, "import", imported_out.len());
    Ok(json!({ "ok": true, "imported": imported_out }))
}

pub async fn delete_remote(tracker_dir: &Path, agent: &str, sid: &str) -> Result<Value> {
    let (client, root) = webdav_client_for(tracker_dir)?;
    client
        .delete_path(&format!("{root}/{agent}/{sid}.json.gz"))
        .await?;
    Ok(json!({ "ok": true }))
}

fn update_job_status(tracker_dir: &Path, op: &str, count: usize) -> Result<()> {
    let ss_dir = tracker_dir.join("session-sync");
    ensure_private_dir(&ss_dir)?;
    let job = json!({
        "state": "idle",
        "lastOp": op,
        "count": count,
        "updatedAt": Utc::now().to_rfc3339(),
    });
    journal::write_store(&ss_dir.join("job.json"), &job)?;
    let mut line = serde_json::to_string(&job)?;
    line.push('\n');
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(ss_dir.join("log.jsonl"))?;
    let _ = f.write_all(line.as_bytes());
    Ok(())
}

pub fn status_json(tracker_dir: &Path) -> Value {
    let ss_dir = tracker_dir.join("session-sync");
    let job = journal::read_store(&ss_dir.join("job.json"), json!({ "state": "idle" }))
        .unwrap_or_else(|_| json!({ "state": "idle" }));
    let reg = journal::read_store(&ss_dir.join("registry.json"), json!({ "imported": {} }))
        .unwrap_or_else(|_| json!({ "imported": {} }));
    json!({
        "ok": true,
        "job": job,
        "imported": reg.get("imported").cloned().unwrap_or_else(|| json!({})),
    })
}
