use crate::fs_util::{atomic_write_bytes, ensure_private_dir};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

const STORE_DIRNAME: &str = "cursor-store-v2";
const MANIFEST_FILENAME: &str = "manifest.json";
const GENERATIONS_DIRNAME: &str = "generations";
const CORE_FILENAME: &str = "core-v3.json";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FileFingerprint {
    pub dev: String,
    pub ino: String,
    pub size: String,
    #[serde(rename = "mtimeNs")]
    pub mtime_ns: String,
    #[serde(rename = "ctimeNs")]
    pub ctime_ns: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub current: String,
    #[serde(default)]
    pub rollback: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
    #[serde(rename = "legacyFingerprint", default)]
    pub legacy_fingerprint: Option<FileFingerprint>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Option<String>,
}

pub struct CursorStore {
    pub tracker_dir: PathBuf,
    pub store_root: PathBuf,
    pub manifest: Option<Manifest>,
    pub core: Map<String, Value>,
    pub codex_files: HashMap<String, Value>,
    pub codex_dirty_shards: HashSet<String>,
    pub codex_events: HashSet<String>,
    pub codex_new_events_by_shard: HashMap<String, Vec<String>>,
    pub generation_meta: Map<String, Value>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

pub fn fingerprint_file(path: &Path) -> Option<FileFingerprint> {
    let meta = fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(FileFingerprint {
            dev: meta.dev().to_string(),
            ino: meta.ino().to_string(),
            size: meta.size().to_string(),
            mtime_ns: format!(
                "{}",
                meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128
            ),
            ctime_ns: format!(
                "{}",
                meta.ctime() as i128 * 1_000_000_000 + meta.ctime_nsec() as i128
            ),
        })
    }
    #[cfg(not(unix))]
    {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Some(FileFingerprint {
            dev: "0".to_string(),
            ino: "0".to_string(),
            size: meta.len().to_string(),
            mtime_ns: mtime.to_string(),
            ctime_ns: mtime.to_string(),
        })
    }
}

pub fn codex_shard_key(file_path: &str) -> String {
    let name = Path::new(file_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if let Some(rest) = name.strip_prefix("rollout-") {
        if rest.len() >= 10 && rest.as_bytes()[4] == b'-' && rest.as_bytes()[7] == b'-' {
            return rest[..10].to_string();
        }
    }
    "undated".to_string()
}

pub fn open_cursor_store(tracker_dir: &Path) -> Result<CursorStore> {
    let store_root = tracker_dir.join(STORE_DIRNAME);
    let manifest_path = store_root.join(MANIFEST_FILENAME);
    let legacy_path = tracker_dir.join("cursors.json");

    if let Ok(raw) = fs::read(&manifest_path) {
        if let Ok(manifest) = serde_json::from_slice::<Manifest>(&raw) {
            let gen_dir = store_root.join(GENERATIONS_DIRNAME).join(&manifest.current);
            let core_path = gen_dir.join(CORE_FILENAME);
            let core_alt = gen_dir.join("core.json");
            let core_bytes = fs::read(&core_path).or_else(|_| fs::read(&core_alt));
            if let Ok(cb) = core_bytes {
                if let Ok(Value::Object(core)) = serde_json::from_slice::<Value>(&cb) {
                    let generation_meta = fs::read(gen_dir.join("generation.json"))
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        .and_then(|v| v.as_object().cloned())
                        .unwrap_or_default();

                    let mut codex_files = HashMap::new();
                    let cf_dir = gen_dir.join("codex-files");
                    if let Ok(entries) = fs::read_dir(&cf_dir) {
                        for ent in entries.flatten() {
                            if ent.path().extension().and_then(|e| e.to_str()) == Some("json") {
                                if let Ok(b) = fs::read(ent.path()) {
                                    if let Ok(Value::Object(m)) = serde_json::from_slice::<Value>(&b) {
                                        for (k, v) in m {
                                            codex_files.insert(k, v);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let mut codex_events = HashSet::new();
                    let ce_dir = gen_dir.join("codex-events");
                    if let Ok(entries) = fs::read_dir(&ce_dir) {
                        for ent in entries.flatten() {
                            if let Ok(text) = fs::read_to_string(ent.path()) {
                                for line in text.lines() {
                                    let t = line.trim();
                                    if !t.is_empty() {
                                        codex_events.insert(t.to_string());
                                    }
                                }
                            }
                        }
                    }

                    return Ok(CursorStore {
                        tracker_dir: tracker_dir.to_path_buf(),
                        store_root,
                        manifest: Some(manifest),
                        core,
                        codex_files,
                        codex_dirty_shards: HashSet::new(),
                        codex_events,
                        codex_new_events_by_shard: HashMap::new(),
                        generation_meta,
                    });
                }
            }
        }
    }

    // Fresh store or legacy cursors.json fallback
    let mut core = fs::read(&legacy_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let mut codex_files = HashMap::new();
    if let Some(Value::Object(files)) = core.get("files") {
        for (k, v) in files {
            if Path::new(k)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("rollout-"))
            {
                codex_files.insert(k.clone(), v.clone());
            }
        }
    }
    let mut codex_events = HashSet::new();
    if let Some(Value::Array(arr)) = core.remove("codexHashes") {
        for item in arr {
            if let Some(s) = item.as_str() {
                codex_events.insert(s.to_string());
            }
        }
    }

    let legacy_fp = fingerprint_file(&legacy_path);
    let gen_id = format!("gen-{}-rust", Utc::now().timestamp_millis());
    let manifest = Manifest {
        version: 2,
        current: gen_id.clone(),
        rollback: None,
        previous: None,
        legacy_fingerprint: legacy_fp,
        updated_at: Some(Utc::now().to_rfc3339()),
    };

    let mut generation_meta = Map::new();
    generation_meta.insert("version".to_string(), json!(2));
    generation_meta.insert("id".to_string(), json!(gen_id));
    generation_meta.insert("createdAt".to_string(), json!(Utc::now().to_rfc3339()));
    generation_meta.insert("coreFile".to_string(), json!(CORE_FILENAME));

    let codex_dirty_shards = codex_files.keys().map(|k| codex_shard_key(k)).collect();
    Ok(CursorStore {
        tracker_dir: tracker_dir.to_path_buf(),
        store_root,
        manifest: Some(manifest),
        core,
        codex_files,
        codex_dirty_shards,
        codex_events,
        codex_new_events_by_shard: HashMap::new(),
        generation_meta,
    })
}

impl CursorStore {
    pub fn get_file_cursor(&self, path: &str) -> Option<&Value> {
        self.core
            .get("files")
            .and_then(|v| v.as_object())
            .and_then(|m| m.get(path))
    }

    pub fn set_file_cursor(&mut self, path: &str, cursor: Value) {
        let files = self
            .core
            .entry("files".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(m) = files.as_object_mut() {
            m.insert(path.to_string(), cursor);
        }
    }

    pub fn get_codex_cursor(&self, path: &str) -> Option<&Value> {
        self.codex_files.get(path)
    }

    pub fn set_codex_cursor(&mut self, path: &str, cursor: Value) {
        self.codex_dirty_shards.insert(codex_shard_key(path));
        self.codex_files.insert(path.to_string(), cursor);
    }

    pub fn has_codex_event(&self, key: &str) -> bool {
        self.codex_events.contains(key)
    }

    pub fn record_codex_event(&mut self, key: String, day_shard: &str) {
        if self.codex_events.insert(key.clone()) {
            self.codex_new_events_by_shard
                .entry(day_shard.to_string())
                .or_default()
                .push(key);
        }
    }

    pub fn migration_done(&self, key: &str) -> bool {
        self.core
            .get("migrations")
            .and_then(|v| v.as_object())
            .and_then(|m| m.get(key))
            .is_some()
    }

    pub fn mark_migration(&mut self, key: &str) {
        let m = self
            .core
            .entry("migrations".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(obj) = m.as_object_mut() {
            obj.insert(
                key.to_string(),
                json!({ "completedAt": Utc::now().to_rfc3339() }),
            );
        }
    }

    pub fn commit(&mut self) -> Result<()> {
        let Some(manifest) = self.manifest.clone() else {
            return Ok(());
        };
        let gen_dir = self
            .store_root
            .join(GENERATIONS_DIRNAME)
            .join(&manifest.current);
        ensure_private_dir(&gen_dir)?;
        ensure_private_dir(&gen_dir.join("codex-files"))?;
        ensure_private_dir(&gen_dir.join("codex-events"))?;

        // Update core-v3.json
        self.core
            .insert("version".to_string(), json!(1));
        self.core
            .insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        let core_bytes = serde_json::to_vec(&Value::Object(self.core.clone()))?;
        atomic_write_bytes(&gen_dir.join(CORE_FILENAME), &core_bytes)?;

        // Group dirty codex-files shards
        if !self.codex_dirty_shards.is_empty() {
            let mut by_shard: HashMap<String, Map<String, Value>> = HashMap::new();
            for (k, v) in &self.codex_files {
                let sk = codex_shard_key(k);
                if self.codex_dirty_shards.contains(&sk) {
                    by_shard.entry(sk).or_default().insert(k.clone(), v.clone());
                }
            }
            let cf_meta = self
                .generation_meta
                .entry("codexFiles".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            for (sk, shard_map) in by_shard {
                let rel = format!("codex-files/{sk}.json");
                let bytes = serde_json::to_vec(&Value::Object(shard_map.clone()))?;
                let hash = sha256_hex(&bytes);
                atomic_write_bytes(&gen_dir.join(&rel), &bytes)?;
                if let Some(m) = cf_meta.as_object_mut() {
                    m.insert(
                        sk.clone(),
                        json!({
                            "file": rel,
                            "shardKey": sk,
                            "count": shard_map.len(),
                            "bytes": bytes.len(),
                            "sha256": hash,
                        }),
                    );
                }
            }
            self.codex_dirty_shards.clear();
        }

        // Flush new codex-events
        if !self.codex_new_events_by_shard.is_empty() {
            let ce_meta = self
                .generation_meta
                .entry("codexEvents".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            for (sk, items) in self.codex_new_events_by_shard.drain() {
                let rel = format!("codex-events/{sk}.txt");
                let path = gen_dir.join(&rel);
                let mut existing: Vec<String> = fs::read_to_string(&path)
                    .ok()
                    .map(|s| s.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
                    .unwrap_or_default();
                let mut seen: HashSet<String> = existing.iter().cloned().collect();
                for it in items {
                    if seen.insert(it.clone()) {
                        existing.push(it);
                    }
                }
                let content = if existing.is_empty() {
                    String::new()
                } else {
                    format!("{}\n", existing.join("\n"))
                };
                let bytes = content.as_bytes();
                let hash = sha256_hex(bytes);
                atomic_write_bytes(&path, bytes)?;
                if let Some(m) = ce_meta.as_object_mut() {
                    m.insert(
                        sk,
                        json!({
                            "file": rel,
                            "count": existing.len(),
                            "bytes": bytes.len(),
                            "sha256": hash,
                        }),
                    );
                }
            }
        }

        let non_codex_count = self
            .core
            .get("files")
            .and_then(|v| v.as_object())
            .map(|m| m.len())
            .unwrap_or(0);
        self.generation_meta.insert(
            "counts".to_string(),
            json!({
                "nonCodexFiles": non_codex_count,
                "codexFiles": self.codex_files.len(),
                "totalFiles": non_codex_count + self.codex_files.len(),
                "codexEvents": self.codex_events.len(),
            }),
        );
        atomic_write_bytes(
            &gen_dir.join("generation.json"),
            &serde_json::to_vec_pretty(&Value::Object(self.generation_meta.clone()))?,
        )?;

        let mut next_manifest = manifest;
        next_manifest.updated_at = Some(Utc::now().to_rfc3339());
        atomic_write_bytes(
            &self.store_root.join(MANIFEST_FILENAME),
            &serde_json::to_vec_pretty(&next_manifest)?,
        )?;
        self.manifest = Some(next_manifest);
        Ok(())
    }
}
