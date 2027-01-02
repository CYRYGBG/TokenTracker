use crate::fs_util::{atomic_write_bytes, remove_file_retry};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

pub const MARKER_FILENAME: &str = "sync.skip.json";
const WORKER_FAILED_REASON: &str = "worker_failed";
const LOCK_DEBRIS_REASON: &str = "lock_debris";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSkipMarker {
    pub reason: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub signal: Option<String>,
}

pub fn marker_path_for(tracker_dir: &Path) -> PathBuf {
    tracker_dir.join(MARKER_FILENAME)
}

pub fn warning_codes_for(marker: Option<&SyncSkipMarker>) -> Vec<String> {
    match marker.map(|m| m.reason.as_str()) {
        Some(WORKER_FAILED_REASON) => vec!["local_sync_failed".to_string()],
        Some(LOCK_DEBRIS_REASON) => vec!["local_sync_skipped".to_string()],
        _ => Vec::new(),
    }
}

pub fn read_local_sync_health(tracker_dir: &Path) -> (Vec<String>, Option<SyncSkipMarker>) {
    let file = marker_path_for(tracker_dir);
    let marker = fs::read_to_string(file)
        .ok()
        .and_then(|s| serde_json::from_str::<SyncSkipMarker>(&s).ok());
    let codes = warning_codes_for(marker.as_ref());
    (codes, marker)
}

pub fn record_worker_failed(tracker_dir: &Path, detail: &str, exit_code: Option<i32>) {
    let marker = SyncSkipMarker {
        reason: WORKER_FAILED_REASON.to_string(),
        detail: Some(detail.chars().take(300).collect()),
        at: Some(Utc::now().to_rfc3339()),
        exit_code,
        signal: None,
    };
    if let Ok(mut bytes) = serde_json::to_vec(&marker) {
        bytes.push(b'\n');
        let _ = atomic_write_bytes(&marker_path_for(tracker_dir), &bytes);
    }
}

pub fn record_worker_ok(tracker_dir: &Path) {
    let _ = remove_file_retry(&marker_path_for(tracker_dir));
}

pub fn record_lock_debris(tracker_dir: &Path, detail: &str) {
    let marker = SyncSkipMarker {
        reason: LOCK_DEBRIS_REASON.to_string(),
        detail: Some(detail.chars().take(300).collect()),
        at: Some(Utc::now().to_rfc3339()),
        exit_code: None,
        signal: None,
    };
    if let Ok(mut bytes) = serde_json::to_vec(&marker) {
        bytes.push(b'\n');
        let _ = atomic_write_bytes(&marker_path_for(tracker_dir), &bytes);
    }
}

pub fn wait_for_local_sync_health_change(
    tracker_dir: &Path,
    snapshot: Option<&SyncSkipMarker>,
    timeout_ms: u64,
) -> Vec<String> {
    if warning_codes_for(snapshot).is_empty() {
        return read_local_sync_health(tracker_dir).0;
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let (codes, current) = read_local_sync_health(tracker_dir);
        let differs = match (snapshot, current.as_ref()) {
            (_, None) => true,
            (None, Some(_)) => true,
            (Some(a), Some(b)) => a.reason != b.reason || a.at != b.at,
        };
        if differs || Instant::now() >= deadline {
            return codes;
        }
        thread::sleep(Duration::from_millis(100));
    }
}
