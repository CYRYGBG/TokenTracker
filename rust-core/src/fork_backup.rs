use crate::fork_prefs;
use crate::fork_view;
use crate::journal;
use crate::pricing::fork_costs;
use crate::queue;
use anyhow::{bail, Result};
use chrono::Utc;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

pub fn serialize_fork_sync_document(
    kind: &str,
    device: &str,
    seq: u64,
    since_seq: Option<u64>,
    rows: &[Value],
) -> Result<String> {
    let rows_json: Vec<String> = rows
        .iter()
        .map(serde_json::to_string)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let payload_body = if rows_json.is_empty() {
        String::new()
    } else {
        format!("{}\n", rows_json.join("\n"))
    };
    let sha = sha256_hex(payload_body.as_bytes());
    let mut header = Map::new();
    header.insert("format".to_string(), json!("fork_sync"));
    header.insert("version".to_string(), json!(1));
    header.insert("kind".to_string(), json!(kind));
    header.insert("device".to_string(), json!(device));
    header.insert("seq".to_string(), json!(seq));
    header.insert("since_seq".to_string(), json!(since_seq));
    header.insert("sha256".to_string(), json!(sha));
    let header_line = serde_json::to_string(&Value::Object(header))?;
    Ok(format!("{header_line}\n{payload_body}"))
}

pub fn parse_fork_sync_document(text: &str) -> Result<(Value, Vec<Value>)> {
    let mut lines = text.split('\n');
    let first = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("empty sync document"))?;
    let header: Value = serde_json::from_str(first)?;
    if header.get("format").and_then(|v| v.as_str()) != Some("fork_sync")
        || header.get("version").and_then(|v| v.as_u64()) != Some(1)
    {
        bail!("unsupported fork_sync header");
    }
    let body_start = text.find('\n').map(|i| &text[i + 1..]).unwrap_or("");
    if let Some(expected_sha) = header.get("sha256").and_then(|v| v.as_str()) {
        if sha256_hex(body_start.as_bytes()) != expected_sha {
            bail!("sync document checksum mismatch");
        }
    }
    let mut rows = Vec::new();
    for line in body_start.split('\n') {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        rows.push(serde_json::from_str::<Value>(t)?);
    }
    Ok((header, rows))
}

fn bucket_row_key(row: &Value) -> String {
    let s = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let m = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let h = row.get("hour_start").and_then(|v| v.as_str()).unwrap_or("");
    format!("{s}|{m}|{h}")
}

fn project_row_key(row: &Value) -> String {
    let pk = row.get("project_key").and_then(|v| v.as_str()).unwrap_or("");
    let s = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let h = row.get("hour_start").and_then(|v| v.as_str()).unwrap_or("");
    format!("{pk}|{s}|{h}")
}

fn session_row_key(row: &Value) -> String {
    row.get("session_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn pref_row_key(row: &Value) -> String {
    row.get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn is_valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn export_backup(home: &Path, tracker_dir: &Path, machine_id: &str) -> Result<Value> {
    let state = journal::read_store(&tracker_dir.join("webdav").join("state.json"), json!({}))?;
    let seq_for = |kind: &str| {
        state
            .get("docs")
            .and_then(|d| d.get(kind))
            .and_then(|k| k.get("seq"))
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1)
    };

    let (local_buckets, _) = queue::read_local_buckets_and_states(&tracker_dir.join("queue.jsonl"));
    let local_projects = queue::read_project_queue_rows(&tracker_dir.join("project.queue.jsonl"));
    let local_sessions = crate::sessions::collect_sessions(home, tracker_dir, machine_id, false)?;
    let local_prefs = fork_prefs::local(tracker_dir)?;

    let mut local_docs = Map::new();
    local_docs.insert(
        "buckets".to_string(),
        json!(serialize_fork_sync_document("buckets", machine_id, seq_for("buckets"), None, &local_buckets)?),
    );
    local_docs.insert(
        "projects".to_string(),
        json!(serialize_fork_sync_document("projects", machine_id, seq_for("projects"), None, &local_projects)?),
    );
    local_docs.insert(
        "sessions".to_string(),
        json!(serialize_fork_sync_document("sessions", machine_id, seq_for("sessions"), None, &local_sessions)?),
    );
    local_docs.insert(
        "prefs".to_string(),
        json!(serialize_fork_sync_document("prefs", machine_id, seq_for("prefs"), None, &local_prefs)?),
    );

    let mut devices = vec![json!({
        "id": machine_id,
        "documents": Value::Object(local_docs),
    })];

    for remote_dev in fork_view::remote(tracker_dir, machine_id)? {
        if remote_dev.machine_id == machine_id {
            continue;
        }
        let mut docs = Map::new();
        for (kind, rows, seq) in [
            ("buckets", &remote_dev.buckets, remote_dev.high_water.buckets),
            ("projects", &remote_dev.projects, remote_dev.high_water.projects),
            ("sessions", &remote_dev.sessions, remote_dev.high_water.sessions),
            ("prefs", &remote_dev.prefs, remote_dev.high_water.prefs),
        ] {
            docs.insert(
                kind.to_string(),
                json!(serialize_fork_sync_document(
                    kind,
                    &remote_dev.machine_id,
                    seq.max(1),
                    None,
                    rows
                )?),
            );
        }
        devices.push(json!({
            "id": remote_dev.machine_id,
            "documents": Value::Object(docs),
            "source_hashes": remote_dev.source_hashes,
        }));
    }

    let devices_val = Value::Array(devices);
    let sha = sha256_hex(serde_json::to_string(&devices_val)?.as_bytes());
    Ok(json!({
        "format": "tokentracker-personal-backup",
        "version": 1,
        "created_at": Utc::now().to_rfc3339(),
        "devices": devices_val,
        "sha256": sha,
    }))
}

pub fn restore_backup(tracker_dir: &Path, machine_id: &str, backup: &Value) -> Result<Value> {
    if backup.get("format").and_then(|v| v.as_str()) != Some("tokentracker-personal-backup")
        || backup.get("version").and_then(|v| v.as_u64()) != Some(1)
    {
        bail!("invalid backup format");
    }
    let devices = backup
        .get("devices")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() <= 128)
        .ok_or_else(|| anyhow::anyhow!("invalid backup devices"))?;
    let expected_sha = sha256_hex(serde_json::to_string(&backup["devices"])?.as_bytes());
    if backup.get("sha256").and_then(|v| v.as_str()) != Some(expected_sha.as_str()) {
        bail!("invalid backup or checksum");
    }

    let mut seen_devs = HashSet::new();
    let mut docs = Vec::new();
    for dev in devices {
        let id = dev
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| is_valid_id(s))
            .ok_or_else(|| anyhow::anyhow!("invalid backup device"))?;
        if !seen_devs.insert(id.to_string()) {
            bail!("duplicate backup device");
        }
        let doc_map = dev
            .get("documents")
            .and_then(|v| v.as_object())
            .ok_or_else(|| anyhow::anyhow!("invalid documents"))?;
        for (kind, text_val) in doc_map {
            if !matches!(kind.as_str(), "buckets" | "projects" | "sessions" | "prefs") {
                bail!("unsupported backup kind");
            }
            let text = text_val
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("invalid document text"))?;
            let (header, rows) = parse_fork_sync_document(text)?;
            if header.get("device").and_then(|v| v.as_str()) != Some(id)
                || header.get("kind").and_then(|v| v.as_str()) != Some(kind.as_str())
                || !header.get("since_seq").map(|v| v.is_null()).unwrap_or(true)
            {
                bail!("backup identity mismatch");
            }
            docs.push((kind.clone(), id.to_string(), rows));
        }
    }

    let mut added = 0usize;
    for (kind, dev_id, rows) in docs {
        if dev_id != machine_id {
            let import_dir = tracker_dir.join("webdav").join("imports").join(&dev_id);
            let target = import_dir.join(format!("{kind}.json"));
            let existing = journal::read_store(&target, json!([]))?;
            let mut merged = existing.as_array().cloned().unwrap_or_default();
            let mut known: HashSet<String> = merged
                .iter()
                .map(|r| match kind.as_str() {
                    "buckets" => bucket_row_key(r),
                    "projects" => project_row_key(r),
                    "sessions" => session_row_key(r),
                    _ => pref_row_key(r),
                })
                .collect();
            let mut changed = false;
            for r in rows {
                let k = match kind.as_str() {
                    "buckets" => bucket_row_key(&r),
                    "projects" => project_row_key(&r),
                    "sessions" => session_row_key(&r),
                    _ => pref_row_key(&r),
                };
                if known.insert(k) {
                    merged.push(r);
                    added += 1;
                    changed = true;
                }
            }
            if changed {
                journal::write_store(&target, &Value::Array(merged))?;
            }
            continue;
        }

        match kind.as_str() {
            "buckets" => {
                let qp = tracker_dir.join("queue.jsonl");
                let existing = queue::read_queue_rows(&qp);
                let known: HashSet<String> = existing.iter().map(bucket_row_key).collect();
                let missing: Vec<Value> = rows
                    .into_iter()
                    .filter(|r| !known.contains(&bucket_row_key(r)))
                    .collect();
                added += queue::append_queue_rows(&qp, &missing)?;
            }
            "projects" => {
                let pqp = tracker_dir.join("project.queue.jsonl");
                let existing = queue::read_project_queue_rows(&pqp);
                let known: HashSet<String> = existing.iter().map(project_row_key).collect();
                let missing: Vec<Value> = rows
                    .into_iter()
                    .filter(|r| !known.contains(&project_row_key(r)))
                    .collect();
                added += queue::append_queue_rows(&pqp, &missing)?;
            }
            "sessions" => {
                let gpath = tracker_dir.join("fork-history").join("session-groups.json");
                let spath = tracker_dir.join("fork-history").join("sessions.json");
                let mut groups = journal::read_store(&gpath, json!({}))?
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                let mut changed = false;
                for mut r in rows {
                    let key = session_row_key(&r);
                    if !key.is_empty() && !groups.contains_key(&key) {
                        if let Some(o) = r.as_object_mut() {
                            o.insert("restored".to_string(), json!(true));
                        }
                        groups.insert(key, Value::Array(vec![r]));
                        added += 1;
                        changed = true;
                    }
                }
                if changed {
                    let flat: Vec<Value> = groups
                        .values()
                        .filter_map(|v| v.as_array())
                        .flat_map(|a| a.iter().cloned())
                        .collect();
                    journal::write_store(&gpath, &Value::Object(groups))?;
                    journal::write_store(&spath, &Value::Array(flat))?;
                }
            }
            "prefs" => {
                let file = tracker_dir.join("fork-prefs.json");
                let mut current = fork_prefs::local(tracker_dir)?;
                let known: HashSet<String> = current.iter().map(pref_row_key).collect();
                let mut changed = false;
                for r in rows {
                    let k = pref_row_key(&r);
                    if !k.is_empty() && !known.contains(&k) {
                        current.push(r);
                        added += 1;
                        changed = true;
                    }
                }
                if changed {
                    journal::write_store(&file, &Value::Array(current))?;
                }
            }
            _ => {}
        }
    }

    fork_costs::invalidate(tracker_dir);
    Ok(json!({
        "ok": true,
        "added": added,
        "policy": "missing-records-only",
    }))
}
