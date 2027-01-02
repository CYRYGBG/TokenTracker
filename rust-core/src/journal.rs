use crate::fs_util::{atomic_write_bytes, ProcessLock};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MIN_BASE_BYTES: u64 = 256 * 1024;
const COMPACTION_FLOOR_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotKind {
    Buckets,
    Projects,
    Sessions,
    Prefs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotShape {
    Object,
    Array(SnapshotKind),
    Envelope(SnapshotKind),
}

impl SnapshotShape {
    fn type_name(&self) -> &'static str {
        match self {
            SnapshotShape::Object => "object",
            SnapshotShape::Array(_) => "array",
            SnapshotShape::Envelope(_) => "envelope",
        }
    }
}

pub fn descriptor(file: &Path) -> Option<SnapshotShape> {
    let name = file.file_name()?.to_str()?;
    let parent = file.parent()?.file_name()?.to_str()?;
    if name == "fork-cost-basis.json"
        || (parent == "fork-history" && name == "session-groups.json")
    {
        return Some(SnapshotShape::Object);
    }
    if parent == "fork-history" {
        if name == "sessions.json" {
            return Some(SnapshotShape::Array(SnapshotKind::Sessions));
        }
        if let Some(kind) = name
            .strip_prefix("wire-")
            .and_then(|s| s.strip_suffix(".json"))
        {
            return match kind {
                "buckets" => Some(SnapshotShape::Array(SnapshotKind::Buckets)),
                "projects" => Some(SnapshotShape::Array(SnapshotKind::Projects)),
                "sessions" => Some(SnapshotShape::Array(SnapshotKind::Sessions)),
                "prefs" => Some(SnapshotShape::Array(SnapshotKind::Prefs)),
                _ => None,
            };
        }
    }
    let full_slash = file.to_string_lossy().replace('\\', "/");
    if full_slash.contains("/webdav/imports/") || full_slash.contains("/webdav/recovery/") {
        return match name {
            "buckets.json" => Some(SnapshotShape::Envelope(SnapshotKind::Buckets)),
            "projects.json" => Some(SnapshotShape::Envelope(SnapshotKind::Projects)),
            "sessions.json" => Some(SnapshotShape::Envelope(SnapshotKind::Sessions)),
            "prefs.json" => Some(SnapshotShape::Envelope(SnapshotKind::Prefs)),
            _ => None,
        };
    }
    None
}

pub fn row_key(kind: SnapshotKind, r: &Value) -> String {
    match kind {
        SnapshotKind::Sessions => r
            .get("session_hash")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        SnapshotKind::Prefs => r
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        SnapshotKind::Projects => format!(
            "{}|{}|{}",
            r.get("project_key").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
        ),
        SnapshotKind::Buckets => {
            if r.get("kind").and_then(|v| v.as_str()) == Some("account_session_state") {
                format!(
                    "state|{}|{}",
                    r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("session_id").and_then(|v| v.as_str()).unwrap_or("")
                )
            } else {
                format!(
                    "{}|{}|{}",
                    r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                    r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
                )
            }
        }
    }
}

fn sha256_hex(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex::encode(h.finalize())
}

pub fn journal_path_for(file: &Path) -> std::path::PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    file.with_file_name(format!("{name}.journal"))
}

fn lock_path_for(file: &Path) -> std::path::PathBuf {
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    file.with_file_name(format!("{name}.lock"))
}

#[derive(Debug, Deserialize)]
struct JournalRecord {
    payload: String,
    sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct JournalTxn {
    version: u32,
    #[serde(rename = "type")]
    shape_type: String,
    set: Vec<(String, Value)>,
    remove: Vec<String>,
    meta: Option<Value>,
}

struct SplitValue {
    entries: Vec<(String, Value)>,
    meta: Option<Value>,
}

fn split_value(value: &Value, shape: SnapshotShape) -> SplitValue {
    match shape {
        SnapshotShape::Object => {
            let entries = value
                .as_object()
                .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default();
            SplitValue {
                entries,
                meta: None,
            }
        }
        SnapshotShape::Array(kind) => {
            let entries = value
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|r| (row_key(kind, r), r.clone()))
                        .collect()
                })
                .unwrap_or_default();
            SplitValue {
                entries,
                meta: None,
            }
        }
        SnapshotShape::Envelope(kind) => {
            let entries = value
                .get("rows")
                .and_then(|r| r.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|r| (row_key(kind, r), r.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let mut meta_map = Map::new();
            if let Some(obj) = value.as_object() {
                for (k, v) in obj {
                    if k != "rows" {
                        meta_map.insert(k.clone(), v.clone());
                    }
                }
            }
            SplitValue {
                entries,
                meta: Some(Value::Object(meta_map)),
            }
        }
    }
}

fn join_value(map: &BTreeMap<String, Value>, meta: Option<&Value>, shape: SnapshotShape) -> Value {
    match shape {
        SnapshotShape::Object => {
            let mut out = Map::new();
            for (k, v) in map {
                out.insert(k.clone(), v.clone());
            }
            Value::Object(out)
        }
        SnapshotShape::Array(_) => Value::Array(map.values().cloned().collect()),
        SnapshotShape::Envelope(_) => {
            let mut out = meta
                .and_then(|m| m.as_object())
                .cloned()
                .unwrap_or_default();
            out.insert("rows".to_string(), Value::Array(map.values().cloned().collect()));
            Value::Object(out)
        }
    }
}

struct LoadedSnapshot {
    value: Value,
    complete_bytes: u64,
    base_size: Option<u64>,
    has_journal: bool,
}

fn load_snapshot(file: &Path, fallback: &Value, shape: SnapshotShape) -> Result<LoadedSnapshot> {
    let jpath = journal_path_for(file);
    let (mut value, base_size) = match fs::read(file) {
        Ok(bytes) => {
            let len = bytes.len() as u64;
            let parsed: Value = serde_json::from_slice(&bytes)
                .map_err(|_| anyhow!("FORK_JOURNAL_CORRUPT: base is not valid JSON"))?;
            (parsed, Some(len))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (fallback.clone(), None),
        Err(e) => return Err(e.into()),
    };

    let (jbytes, has_journal) = match fs::read(&jpath) {
        Ok(b) => (b, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), false),
        Err(e) => return Err(e.into()),
    };

    let mut complete_bytes = 0u64;
    if !jbytes.is_empty() {
        let jtext = String::from_utf8_lossy(&jbytes);
        if let Some(last_nl) = jtext.rfind('\n') {
            let complete = &jtext[..=last_nl];
            complete_bytes = complete.len() as u64;
            let split = split_value(&value, shape);
            let mut map: BTreeMap<String, Value> = split.entries.into_iter().collect();
            let mut meta = split.meta;
            for line in complete.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let rec: JournalRecord = serde_json::from_str(line)
                    .map_err(|e| anyhow!("FORK_JOURNAL_CORRUPT: bad journal line: {e}"))?;
                if sha256_hex(&rec.payload) != rec.sha256 {
                    return Err(anyhow!("FORK_JOURNAL_CORRUPT: checksum mismatch"));
                }
                let txn: JournalTxn = serde_json::from_str(&rec.payload)
                    .map_err(|e| anyhow!("FORK_JOURNAL_CORRUPT: bad payload json: {e}"))?;
                if txn.version != 1 || txn.shape_type != shape.type_name() {
                    return Err(anyhow!("FORK_JOURNAL_CORRUPT: unsupported transaction"));
                }
                for k in txn.remove {
                    map.remove(&k);
                }
                for (k, v) in txn.set {
                    map.insert(k, v);
                }
                if matches!(shape, SnapshotShape::Envelope(_)) {
                    meta = txn.meta;
                }
            }
            value = join_value(&map, meta.as_ref(), shape);
        }
    }

    Ok(LoadedSnapshot {
        value,
        complete_bytes,
        base_size,
        has_journal,
    })
}

pub fn read_store(file: &Path, fallback: Value) -> Result<Value> {
    if let Some(shape) = descriptor(file) {
        return Ok(load_snapshot(file, &fallback, shape)?.value);
    }
    match fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fallback),
        Err(e) => Err(e.into()),
    }
}

pub fn write_store(file: &Path, data: &Value) -> Result<()> {
    let Some(shape) = descriptor(file) else {
        let json_bytes = serde_json::to_vec(data)?;
        return Ok(atomic_write_bytes(file, &json_bytes)?);
    };
    let lpath = lock_path_for(file);
    let _lock = ProcessLock::acquire_wait(&lpath, 60_000)?
        .ok_or_else(|| anyhow!("Fork snapshot is busy"))?;
    write_unlocked(file, data, shape)
}

pub fn update_store<F>(file: &Path, fallback: Value, transform: F) -> Result<Value>
where
    F: FnOnce(Value) -> Result<Value>,
{
    let shape = descriptor(file);
    let lpath = lock_path_for(file);
    let _lock = ProcessLock::acquire_wait(&lpath, 60_000)?
        .ok_or_else(|| anyhow!("Fork snapshot is busy"))?;
    let current = match shape {
        Some(s) => match load_snapshot(file, &fallback, s) {
            Ok(loaded) => loaded.value,
            Err(e) if e.to_string().contains("FORK_JOURNAL_CORRUPT") => {
                quarantine_corrupt_journal(file);
                load_snapshot(file, &fallback, s)?.value
            }
            Err(e) => return Err(e),
        },
        None => read_store(file, fallback)?,
    };
    let next = transform(current)?;
    match shape {
        Some(s) => write_unlocked(file, &next, s)?,
        None => atomic_write_bytes(file, &serde_json::to_vec(&next)?)?,
    }
    Ok(next)
}

fn quarantine_corrupt_journal(file: &Path) {
    let jpath = journal_path_for(file);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let name = jpath.file_name().and_then(|n| n.to_str()).unwrap_or("j");
    let target = jpath.with_file_name(format!("{name}.corrupt-{ts}"));
    let _ = fs::rename(&jpath, target);
}

fn write_unlocked(file: &Path, data: &Value, shape: SnapshotShape) -> Result<()> {
    let fallback = match shape {
        SnapshotShape::Object => Value::Object(Map::new()),
        SnapshotShape::Array(_) => Value::Array(Vec::new()),
        SnapshotShape::Envelope(_) => serde_json::json!({ "rows": [] }),
    };
    let previous = match load_snapshot(file, &fallback, shape) {
        Ok(loaded) => loaded,
        Err(e) if e.to_string().contains("FORK_JOURNAL_CORRUPT") => {
            quarantine_corrupt_journal(file);
            load_snapshot(file, &fallback, shape)?
        }
        Err(e) => return Err(e),
    };

    let prior = split_value(&previous.value, shape);
    let next = split_value(data, shape);
    let old_map: HashMap<String, Value> = prior.entries.into_iter().collect();
    let new_map: HashMap<String, Value> = next.entries.iter().cloned().collect();

    let mut changed = Vec::new();
    for (k, v) in &next.entries {
        if old_map.get(k) != Some(v) {
            changed.push((k.clone(), v.clone()));
        }
    }
    let mut removed = Vec::new();
    for k in old_map.keys() {
        if !new_map.contains_key(k) {
            removed.push(k.clone());
        }
    }
    if changed.is_empty()
        && removed.is_empty()
        && prior.meta == next.meta
        && previous.base_size.is_some()
    {
        return Ok(());
    }

    let base_size = previous.base_size.unwrap_or(0);
    if previous.base_size.is_none() || (base_size < MIN_BASE_BYTES && !previous.has_journal) {
        atomic_write_bytes(file, &serde_json::to_vec(data)?)?;
        return Ok(());
    }

    let txn = JournalTxn {
        version: 1,
        shape_type: shape.type_name().to_string(),
        set: changed,
        remove: removed,
        meta: next.meta,
    };
    let payload = serde_json::to_string(&txn)?;
    let line = format!(
        "{}\n",
        serde_json::to_string(&serde_json::json!({
            "payload": payload,
            "sha256": sha256_hex(&payload),
        }))?
    );
    let line_bytes = line.len() as u64;

    let jpath = journal_path_for(file);
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut handle = opts.open(&jpath)?;
    let cur_len = handle.metadata()?.len();
    if cur_len != previous.complete_bytes {
        handle.set_len(previous.complete_bytes)?;
    }
    handle.seek(SeekFrom::Start(previous.complete_bytes))?;
    handle.write_all(line.as_bytes())?;
    handle.sync_all()?;
    drop(handle);

    let budget = (base_size / 2).max(COMPACTION_FLOOR_BYTES);
    if previous.complete_bytes + line_bytes >= budget {
        atomic_write_bytes(file, &serde_json::to_vec(data)?)?;
        atomic_write_bytes(&jpath, b"")?;
    }
    Ok(())
}

/// Retain rows into `fork-history/<kind>.json` via upsert.
pub fn retain_rows(
    tracker_dir: &Path,
    kind: &str,
    rows: &[Value],
    key_fn: impl Fn(&Value) -> String,
) -> Result<Value> {
    let file = tracker_dir.join("fork-history").join(format!("{kind}.json"));
    update_store(&file, Value::Array(Vec::new()), |prior| {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        if let Some(arr) = prior.as_array() {
            for r in arr {
                let k = key_fn(r);
                if !k.is_empty() {
                    map.insert(k, r.clone());
                }
            }
        }
        for r in rows {
            let k = key_fn(r);
            if !k.is_empty() {
                map.insert(k, r.clone());
            }
        }
        Ok(Value::Array(map.into_values().collect()))
    })
}

/// Helper to read a file with simple JSON without throwing on ENOENT.
#[allow(dead_code)]
pub fn read_raw_string(path: &Path) -> std::io::Result<String> {
    let mut s = String::new();
    OpenOptions::new().read(true).open(path)?.read_to_string(&mut s)?;
    Ok(s)
}
