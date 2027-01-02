use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyConfig {
    pub mode: String,
    pub protocol: String,
    pub host: String,
    pub port: Option<u16>,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: "system".to_string(),
            protocol: "http".to_string(),
            host: String::new(),
            port: None,
        }
    }
}

pub fn normalize_proxy_config(raw: Option<&serde_json::Value>) -> ProxyConfig {
    let obj = match raw.and_then(|v| v.as_object()) {
        Some(o) => o,
        None => return ProxyConfig::default(),
    };
    let mode_raw = obj
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("system")
        .trim()
        .to_lowercase();
    let mode = match mode_raw.as_str() {
        "off" | "manual" | "system" => mode_raw,
        _ => "system".to_string(),
    };
    let protocol_raw = obj
        .get("protocol")
        .and_then(|v| v.as_str())
        .unwrap_or("http")
        .trim()
        .to_lowercase();
    let protocol = match protocol_raw.as_str() {
        "http" | "https" | "socks5" | "socks5h" => protocol_raw,
        _ => "http".to_string(),
    };
    let host = obj
        .get("host")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let port = obj.get("port").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    }).and_then(|p| if (1..=65535).contains(&p) { Some(p as u16) } else { None });

    if mode == "manual" && (host.is_empty() || port.is_none()) {
        return ProxyConfig {
            mode: "system".to_string(),
            protocol,
            host,
            port,
        };
    }

    ProxyConfig {
        mode,
        protocol,
        host,
        port,
    }
}

pub fn build_proxy_url(cfg: &ProxyConfig) -> Option<String> {
    if cfg.mode != "manual" || cfg.host.trim().is_empty() {
        return None;
    }
    let port = cfg.port?;
    let host = if cfg.host.contains(':') && !cfg.host.starts_with('[') {
        format!("[{}]", cfg.host)
    } else {
        cfg.host.clone()
    };
    Some(format!("{}://{}:{}", cfg.protocol, host, port))
}

pub fn read_persisted_proxy_raw(tracker_dir: &Path) -> Option<serde_json::Value> {
    let config_path = tracker_dir.join("config.json");
    let raw = fs::read_to_string(config_path).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
    parsed.get("proxy").cloned()
}

struct SystemProxyCache {
    filled: bool,
    at: Instant,
    url: Option<String>,
}

static SYSTEM_PROXY_CACHE: Mutex<Option<SystemProxyCache>> = Mutex::new(None);

pub fn invalidate_system_proxy_cache() {
    if let Ok(mut guard) = SYSTEM_PROXY_CACHE.lock() {
        *guard = None;
    }
}

#[cfg(target_os = "macos")]
fn parse_mac_scutil_proxy(output: &str) -> Option<String> {
    let mut vals: HashMap<&str, &str> = HashMap::new();
    for line in output.lines() {
        if let Some((k, v)) = line.split_once(':') {
            vals.insert(k.trim(), v.trim());
        }
    }
    if vals.get("HTTPSEnable").copied() == Some("1") {
        if let (Some(h), Some(p)) = (vals.get("HTTPSProxy"), vals.get("HTTPSPort")) {
            if !h.is_empty() && !p.is_empty() {
                return Some(format!("http://{h}:{p}"));
            }
        }
    }
    if vals.get("HTTPEnable").copied() == Some("1") {
        if let (Some(h), Some(p)) = (vals.get("HTTPProxy"), vals.get("HTTPPort")) {
            if !h.is_empty() && !p.is_empty() {
                return Some(format!("http://{h}:{p}"));
            }
        }
    }
    None
}

fn probe_system_proxy_url() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("scutil").arg("--proxy").output().ok()?;
        if !out.status.success() {
            return None;
        }
        return parse_mac_scutil_proxy(&String::from_utf8_lossy(&out.stdout));
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
            REG_DWORD, REG_SZ,
        };
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
            .encode_utf16()
            .collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                return None;
            }
            let enable_name: Vec<u16> = "ProxyEnable\0".encode_utf16().collect();
            let mut enable_val: u32 = 0;
            let mut enable_sz: u32 = std::mem::size_of::<u32>() as u32;
            let mut kind: u32 = 0;
            let enabled = RegQueryValueExW(
                hkey,
                enable_name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                &mut enable_val as *mut u32 as *mut u8,
                &mut enable_sz,
            ) == 0
                && kind == REG_DWORD
                && enable_val == 1;
            if !enabled {
                RegCloseKey(hkey);
                return None;
            }
            let srv_name: Vec<u16> = "ProxyServer\0".encode_utf16().collect();
            let mut buf = vec![0u16; 512];
            let mut buf_sz: u32 = (buf.len() * 2) as u32;
            let ok = RegQueryValueExW(
                hkey,
                srv_name.as_ptr(),
                std::ptr::null_mut(),
                &mut kind,
                buf.as_mut_ptr() as *mut u8,
                &mut buf_sz,
            ) == 0
                && kind == REG_SZ;
            RegCloseKey(hkey);
            if !ok {
                return None;
            }
            let len = (buf_sz as usize) / 2;
            let s = String::from_utf16_lossy(&buf[..len])
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if s.is_empty() {
                return None;
            }
            // Handle either `host:port` or `http=host:port;https=host:port`
            let picked = if s.contains('=') {
                s.split(';')
                    .find_map(|part| part.strip_prefix("https="))
                    .or_else(|| s.split(';').find_map(|part| part.strip_prefix("http=")))
                    .unwrap_or("")
                    .to_string()
            } else {
                s
            };
            if picked.is_empty() {
                return None;
            }
            if picked.contains("://") {
                return Some(picked);
            }
            return Some(format!("http://{picked}"));
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

fn get_cached_system_proxy_url() -> Option<String> {
    if let Ok(mut guard) = SYSTEM_PROXY_CACHE.lock() {
        if let Some(cache) = guard.as_ref() {
            if cache.filled && cache.at.elapsed() < Duration::from_secs(30) {
                return cache.url.clone();
            }
        }
        let url = probe_system_proxy_url();
        *guard = Some(SystemProxyCache {
            filled: true,
            at: Instant::now(),
            url: url.clone(),
        });
        return url;
    }
    probe_system_proxy_url()
}

fn pick_env_proxy() -> Option<String> {
    for k in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(v) = env::var(k) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct EffectiveProxy {
    pub source: String,
    pub proxy_url: Option<String>,
    pub config: ProxyConfig,
}

pub fn resolve_effective_proxy(raw_proxy: Option<&serde_json::Value>) -> EffectiveProxy {
    let declared_manual = raw_proxy
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("mode"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().eq_ignore_ascii_case("manual"))
        .unwrap_or(false);
    let config = normalize_proxy_config(raw_proxy);

    if config.mode == "off" {
        return EffectiveProxy {
            source: "none".to_string(),
            proxy_url: None,
            config,
        };
    }
    if declared_manual && config.mode != "manual" {
        return EffectiveProxy {
            source: "blocked".to_string(),
            proxy_url: None,
            config,
        };
    }
    if config.mode == "manual" {
        let proxy_url = build_proxy_url(&config);
        return EffectiveProxy {
            source: if proxy_url.is_some() {
                "manual".to_string()
            } else {
                "blocked".to_string()
            },
            proxy_url,
            config,
        };
    }
    if let Some(env_url) = pick_env_proxy() {
        return EffectiveProxy {
            source: "env".to_string(),
            proxy_url: Some(env_url),
            config,
        };
    }
    if let Some(sys_url) = get_cached_system_proxy_url() {
        return EffectiveProxy {
            source: "system".to_string(),
            proxy_url: Some(sys_url),
            config,
        };
    }
    EffectiveProxy {
        source: "none".to_string(),
        proxy_url: None,
        config,
    }
}

pub fn build_http_client(
    tracker_dir: &Path,
    timeout: Duration,
    follow_redirects: bool,
) -> anyhow::Result<reqwest::Client> {
    let raw = read_persisted_proxy_raw(tracker_dir);
    let eff = resolve_effective_proxy(raw.as_ref());
    if eff.source == "blocked" {
        anyhow::bail!("manual proxy is not applied; outbound traffic is blocked");
    }
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy();
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if let Some(url) = eff.proxy_url {
        let proxy = reqwest::Proxy::all(&url)?;
        builder = builder.proxy(proxy);
    }
    Ok(builder.build()?)
}

pub fn build_loopback_client(timeout: Duration) -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .build()?)
}
