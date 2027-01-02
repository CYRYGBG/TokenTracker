use crate::fs_util::atomic_write_bytes;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

pub const TRACKER_ROOT_COMPAT: &str = ".tokentracker";
pub const TRACKER_ROOT_PERSONAL: &str = ".tokentracker-personal";

pub fn is_personal_edition() -> bool {
    env::var("TOKENTRACKER_PERSONAL").ok().as_deref() == Some("1")
}

pub fn tracker_root_dir_name() -> &'static str {
    if is_personal_edition() {
        TRACKER_ROOT_PERSONAL
    } else {
        TRACKER_ROOT_COMPAT
    }
}

pub fn resolve_home_dir() -> PathBuf {
    if let Ok(home) = env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(windows)]
    if let Ok(up) = env::var("USERPROFILE") {
        let trimmed = up.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, Clone)]
pub struct TrackerPaths {
    pub home_dir: PathBuf,
    pub root_dir: PathBuf,
    pub tracker_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub queue_path: PathBuf,
}

pub fn resolve_tracker_paths(home_override: Option<&Path>) -> TrackerPaths {
    let home_dir = home_override
        .map(|p| p.to_path_buf())
        .unwrap_or_else(resolve_home_dir);
    let root_dir = home_dir.join(tracker_root_dir_name());
    let tracker_dir = root_dir.join("tracker");
    let bin_dir = root_dir.join("bin");
    let cache_dir = root_dir.join("cache");
    let queue_path = tracker_dir.join("queue.jsonl");
    TrackerPaths {
        home_dir,
        root_dir,
        tracker_dir,
        bin_dir,
        cache_dir,
        queue_path,
    }
}

pub fn resolve_dashboard_dir() -> Option<PathBuf> {
    if let Ok(dir) = env::var("TOKENTRACKER_DASHBOARD_DIR") {
        let p = PathBuf::from(dir.trim());
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for candidate in [
                exe_dir.join("dashboard").join("dist"),
                exe_dir.join("tokentracker").join("dashboard").join("dist"),
                exe_dir.join("..").join("dashboard").join("dist"),
            ] {
                if candidate.join("index.html").is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let cwd_dist = PathBuf::from("dashboard").join("dist");
    if cwd_dist.join("index.html").is_file() {
        return Some(cwd_dist);
    }
    None
}

pub fn is_valid_machine_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 8 || bytes.len() > 128 {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

fn default_seed_path(tracker_dir: &Path, home_dir: &Path) -> PathBuf {
    let folder = if is_personal_edition() {
        "tokentracker-personal"
    } else {
        "tokentracker"
    };
    let root_name = tracker_dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    let effective_home = if matches!(root_name, Some(".tokentracker" | ".tokentracker-personal")) {
        tracker_dir
            .parent()
            .and_then(|p| p.parent())
            .unwrap_or(home_dir)
    } else {
        home_dir
    };
    effective_home.join(".config").join(folder).join("machine-id")
}

fn read_seed_file(seed_path: &Path) -> Option<String> {
    let raw = fs::read_to_string(seed_path).ok()?;
    let trimmed = raw.trim();
    if is_valid_machine_id(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn mirror_seed_file(seed_path: &Path, machine_id: &str) {
    if !is_valid_machine_id(machine_id) {
        return;
    }
    if read_seed_file(seed_path).as_deref() == Some(machine_id) {
        return;
    }
    let _ = atomic_write_bytes(seed_path, format!("{machine_id}\n").as_bytes());
}

fn compute_stable_machine_id() -> Option<String> {
    let raw: Option<String> = {
        #[cfg(target_os = "macos")]
        {
            let out = Command::new("/usr/sbin/ioreg")
                .args(["-rd1", "-c", "IOPlatformExpertDevice"])
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines().find_map(|line| {
                if line.contains("IOPlatformUUID") {
                    let parts: Vec<&str> = line.split('"').collect();
                    parts.get(3).map(|s| s.to_string())
                } else {
                    None
                }
            })
        }
        #[cfg(windows)]
        {
            let out = Command::new("reg")
                .args([
                    "query",
                    r"HKLM\SOFTWARE\Microsoft\Cryptography",
                    "/v",
                    "MachineGuid",
                ])
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines().find_map(|line| {
                if line.contains("MachineGuid") {
                    line.split_whitespace().last().map(|s| s.to_string())
                } else {
                    None
                }
            })
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            fs::read_to_string("/etc/machine-id")
                .ok()
                .map(|s| s.trim().to_string())
        }
    };
    let raw = raw?;
    if raw.trim().is_empty() {
        return None;
    }
    let user = env::var("USER")
        .or_else(|_| env::var("USERNAME"))
        .unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(format!("tokentracker:machine-id:v1:{raw}:{user}").as_bytes());
    let hex_str = hex::encode(hasher.finalize());
    Some(format!("m_{}", &hex_str[..24]))
}

pub fn get_or_create_machine_id(tracker_dir: &Path, home_dir: &Path) -> String {
    let config_path = tracker_dir.join("config.json");
    let seed_path = default_seed_path(tracker_dir, home_dir);

    let mut cfg: Value = fs::read_to_string(&config_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|v: &Value| v.is_object())
        .unwrap_or_else(|| json!({}));

    if let Some(existing) = cfg.get("machineId").and_then(|v| v.as_str()) {
        if is_valid_machine_id(existing) {
            mirror_seed_file(&seed_path, existing);
            return existing.to_string();
        }
    }

    let chosen = read_seed_file(&seed_path)
        .or_else(compute_stable_machine_id)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    if let Some(obj) = cfg.as_object_mut() {
        obj.insert("machineId".to_string(), Value::String(chosen.clone()));
    }
    let _ = atomic_write_bytes(
        &config_path,
        serde_json::to_string_pretty(&cfg)
            .unwrap_or_default()
            .as_bytes(),
    );
    mirror_seed_file(&seed_path, &chosen);
    chosen
}

pub fn get_system_device_name() -> String {
    if let Ok(h) = env::var("COMPUTERNAME").or_else(|_| env::var("HOSTNAME")) {
        let trimmed = h.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    #[cfg(unix)]
    if let Ok(out) = Command::new("hostname").arg("-s").output() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    "Local Device".to_string()
}
