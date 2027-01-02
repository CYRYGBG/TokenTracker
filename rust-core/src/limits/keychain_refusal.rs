use crate::fs_util::atomic_write_bytes;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{OnceLock, RwLock};

static MEMORY_REFUSALS: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();

fn mem_set() -> &'static RwLock<HashSet<String>> {
    MEMORY_REFUSALS.get_or_init(|| RwLock::new(HashSet::new()))
}

pub fn is_keychain_disabled_by_env() -> bool {
    matches!(
        std::env::var("TOKENTRACKER_DISABLE_KEYCHAIN").ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
}

pub fn refusal_file(tracker_dir: &Path) -> std::path::PathBuf {
    tracker_dir.join("fork-keychain-refusals.json")
}

pub fn is_refused(tracker_dir: &Path, account_key: &str) -> bool {
    if is_keychain_disabled_by_env() {
        return true;
    }
    if mem_set()
        .read()
        .map(|s| s.contains(account_key))
        .unwrap_or(false)
    {
        return true;
    }
    let Ok(bytes) = fs::read(refusal_file(tracker_dir)) else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return false;
    };
    val.get(account_key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn mark_refused(tracker_dir: &Path, account_key: &str) -> Result<()> {
    if let Ok(mut s) = mem_set().write() {
        s.insert(account_key.to_string());
    }
    let path = refusal_file(tracker_dir);
    let mut map: HashMap<String, bool> = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| v.as_bool().map(|b| (k, b)))
                .collect()
        })
        .unwrap_or_default();
    map.insert(account_key.to_string(), true);
    atomic_write_bytes(&path, serde_json::to_string_pretty(&json!(map))?.as_bytes())?;
    Ok(())
}

pub fn clear_refused(tracker_dir: &Path, account_key: &str) -> Result<()> {
    if let Ok(mut s) = mem_set().write() {
        s.remove(account_key);
    }
    let path = refusal_file(tracker_dir);
    let Ok(bytes) = fs::read(&path) else {
        return Ok(());
    };
    if let Ok(mut map) = serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes) {
        map.remove(account_key);
        atomic_write_bytes(&path, serde_json::to_string_pretty(&Value::Object(map))?.as_bytes())?;
    }
    Ok(())
}

/// Checks if a security CLI error indicates the user cancelled/denied Keychain access.
pub fn looks_like_keychain_denial(code: Option<i32>, stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    code == Some(36)
        || code == Some(51)
        || lower.contains("user interaction is not allowed")
        || lower.contains("user canceled the operation")
        || lower.contains("errsecusercanceled")
        || lower.contains("denied")
}
