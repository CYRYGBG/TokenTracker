use crate::fork_backup::{parse_fork_sync_document, serialize_fork_sync_document};
use crate::fork_prefs::{project_identity, safe_text};
use crate::fork_view;
use crate::fs_util::atomic_write_bytes;
use crate::journal;
use crate::pricing::fork_costs;
use crate::queue;
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

pub fn stable_rows_hash(rows: &[Value]) -> String {
    let mut lines: Vec<String> = rows
        .iter()
        .filter_map(|r| serde_json::to_string(r).ok())
        .collect();
    lines.sort();
    sha256_hex(lines.join("\n").as_bytes())
}

pub fn contains_credential_hint(value: &str) -> bool {
    let lower = value.to_lowercase();
    if lower.contains("://") && lower.contains('@') {
        if let Some(pos) = lower.find("://") {
            let tail = &lower[pos + 3..];
            let slash = tail.find('/').unwrap_or(tail.len());
            if tail[..slash].contains('@') {
                return true;
            }
        }
    }
    lower.trim_start().starts_with("git@") || lower.contains("/oauth2:") || lower.contains("/token:")
}

const BUCKET_COUNTS: &[&str] = &[
    "input_tokens",
    "output_tokens",
    "cached_input_tokens",
    "cache_creation_input_tokens",
    "reasoning_output_tokens",
    "total_tokens",
    "billable_total_tokens",
    "total_cost_usd",
    "conversation_count",
    "fork_estimated_cost_usd",
];

fn copy_non_neg_numbers(row: &Value, keys: &[&str], out: &mut Map<String, Value>) {
    for k in keys {
        if let Some(v) = row.get(*k) {
            if let Some(n) = v.as_f64() {
                if n.is_finite() && n >= 0.0 {
                    if v.is_u64() || v.is_i64() {
                        out.insert((*k).to_string(), v.clone());
                    } else if n == 0.0 {
                        out.insert((*k).to_string(), json!(0));
                    } else {
                        out.insert((*k).to_string(), v.clone());
                    }
                }
            }
        }
    }
}

pub fn sanitize_bucket_for_wire(row: &Value, device: &str) -> Option<Value> {
    if row.get("kind").and_then(|v| v.as_str()) == Some("account_session_state") {
        let mut out = Map::new();
        for k in [
            "kind",
            "source",
            "session_id",
            "user_id",
            "snapshot_verified_at",
            "bucket_start",
            "hour_start",
            "model",
            "started_at",
            "ended_at",
        ] {
            if let Some(s) = safe_text(row.get(k).and_then(|v| v.as_str()), 500) {
                out.insert(k.to_string(), json!(s));
            }
        }
        copy_non_neg_numbers(row, BUCKET_COUNTS, &mut out);
        out.insert("device".to_string(), json!(device));
        return Some(Value::Object(out));
    }

    let source = safe_text(row.get("source").and_then(|v| v.as_str()), 120)?;
    let model = safe_text(row.get("model").and_then(|v| v.as_str()), 200)?;
    let hour_start = safe_text(row.get("hour_start").and_then(|v| v.as_str()), 64)?;
    let mut out = Map::new();
    // Exact privacy.bucket key order so sha256(JSON.stringify(raw)) matches JS fork-cost-basis.json
    out.insert("source".to_string(), json!(source));
    out.insert("model".to_string(), json!(model));
    out.insert("hour_start".to_string(), json!(hour_start));
    copy_non_neg_numbers(row, BUCKET_COUNTS, &mut out);
    if let Some(obj) = row.as_object() {
        for (k, v) in obj {
            if (k.starts_with("priority_")
                || k.starts_with("long_context_")
                || k.starts_with("ultrafast_"))
                && k.ends_with("tokens")
            {
                if let Some(n) = v.as_f64() {
                    if n.is_finite() && n >= 0.0 {
                        out.insert(k.clone(), if n == 0.0 { json!(0) } else { v.clone() });
                    }
                }
            }
        }
    }
    if let Some(pv) = safe_text(row.get("fork_price_version").and_then(|v| v.as_str()), 120) {
        out.insert("fork_price_version".to_string(), json!(pv));
    }
    if let Some(pa) = safe_text(
        row.get("fork_price_observed_at").and_then(|v| v.as_str()),
        64,
    ) {
        out.insert("fork_price_observed_at".to_string(), json!(pa));
    }
    if let Some(up) = safe_text(row.get("usage_precision").and_then(|v| v.as_str()), 64) {
        out.insert("usage_precision".to_string(), json!(up));
    }
    out.insert("device".to_string(), json!(device));
    Some(Value::Object(out))
}

pub fn sanitize_project_for_wire(row: &Value, device: &str) -> Option<Value> {
    let source = safe_text(row.get("source").and_then(|v| v.as_str()), 120)?;
    let hour_start = safe_text(row.get("hour_start").and_then(|v| v.as_str()), 64)?;
    let pk = project_identity(row, device);
    let mut out = Map::new();
    out.insert("device".to_string(), json!(device));
    out.insert("project_key".to_string(), json!(pk));
    if let Some(pr) = safe_text(row.get("project_ref").and_then(|v| v.as_str()), 500) {
        if !pr.starts_with('/') && !pr.contains('\\') && !contains_credential_hint(&pr) {
            out.insert("project_ref".to_string(), json!(pr));
        }
    }
    out.insert("source".to_string(), json!(source));
    out.insert("hour_start".to_string(), json!(hour_start));
    copy_non_neg_numbers(row, BUCKET_COUNTS, &mut out);
    Some(Value::Object(out))
}

pub fn sanitize_session_for_wire(
    row: &Value,
    device: &str,
    sync_titles: bool,
) -> Option<Value> {
    let shash = safe_text(row.get("session_hash").and_then(|v| v.as_str()), 120)?;
    let source = safe_text(row.get("source").and_then(|v| v.as_str()), 120)?;
    let mut out = Map::new();
    out.insert("device".to_string(), json!(device));
    out.insert("session_hash".to_string(), json!(shash));
    out.insert("source".to_string(), json!(source));
    out.insert("project_key".to_string(), json!(project_identity(row, device)));
    if let Some(mdl) = safe_text(row.get("model").and_then(|v| v.as_str()), 200) {
        out.insert("model".to_string(), json!(mdl));
    }
    for k in ["started_at", "ended_at"] {
        if let Some(s) = safe_text(row.get(k).and_then(|v| v.as_str()), 64) {
            out.insert(k.to_string(), json!(s));
        }
    }
    if sync_titles {
        if let Some(t) = safe_text(row.get("title").and_then(|v| v.as_str()), 300) {
            out.insert("title".to_string(), json!(t));
        }
    }
    if let Some(tok) = row.get("tokens") {
        out.insert("tokens".to_string(), tok.clone());
    }
    copy_non_neg_numbers(
        row,
        &[
            "duration_ms",
            "active_ms",
            "turns",
            "edit_turns",
            "retry_turns",
            "subagent_calls",
            "fork_frozen_cost_usd",
            "total_tokens",
            "cost_usd",
        ],
        &mut out,
    );
    Some(Value::Object(out))
}

pub fn build_local_wire_documents(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    sync_titles: bool,
) -> Result<HashMap<&'static str, Vec<Value>>> {
    let (mut local_buckets, local_states) =
        queue::read_local_buckets_and_states(&tracker_dir.join("queue.jsonl"));
    local_buckets.extend(local_states);
    let captured_buckets = fork_costs::capture_frozen_costs(tracker_dir, local_buckets, false)?;
    let safe_buckets: Vec<Value> = captured_buckets
        .iter()
        .filter_map(|r| sanitize_bucket_for_wire(r, machine_id))
        .collect();
    let final_buckets = fork_view::own_snapshot(tracker_dir, "buckets", &safe_buckets, |r| {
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
    })?;

    let local_projects = queue::read_project_queue_rows(&tracker_dir.join("project.queue.jsonl"));
    let safe_projects: Vec<Value> = local_projects
        .iter()
        .filter_map(|r| sanitize_project_for_wire(r, machine_id))
        .collect();
    let final_projects = fork_view::own_snapshot(tracker_dir, "projects", &safe_projects, |r| {
        format!(
            "{}|{}|{}",
            r.get("project_key").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
        )
    })?;

    let local_sessions = crate::sessions::collect_sessions(home, tracker_dir, machine_id, false)?;
    let safe_sessions: Vec<Value> = local_sessions
        .iter()
        .filter_map(|r| sanitize_session_for_wire(r, machine_id, sync_titles))
        .collect();
    let final_sessions = fork_view::own_snapshot(tracker_dir, "sessions", &safe_sessions, |r| {
        r.get("session_hash")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    })?;

    let local_prefs = crate::fork_prefs::local(tracker_dir)?;

    let mut out = HashMap::new();
    out.insert("buckets", final_buckets);
    out.insert("projects", final_projects);
    out.insert("sessions", final_sessions);
    out.insert("prefs", local_prefs);
    Ok(out)
}

pub fn serialize_kind(
    kind: &str,
    machine_id: &str,
    seq: u64,
    since_seq: Option<u64>,
    rows: &[Value],
) -> Result<String> {
    serialize_fork_sync_document(kind, machine_id, seq, since_seq, rows)
}

pub fn merge_imported_rows(
    imports_dir: &Path,
    device_id: &str,
    kind: &str,
    text: &str,
) -> Result<usize> {
    let (_header, rows) = parse_fork_sync_document(text)?;
    let dev_dir = imports_dir.join(device_id);
    let target = dev_dir.join(format!("{kind}.json"));
    let existing_val = journal::read_store(&target, json!({ "seq": 0, "rows": [] }))?;
    let existing_arr: Vec<Value> = if let Some(a) = existing_val.as_array() {
        a.clone()
    } else {
        existing_val
            .get("rows")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
    };
    let prev_seq = existing_val.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
    let mut map: HashMap<String, Value> = HashMap::new();
    let key_of = |r: &Value| -> String {
        match kind {
            "buckets" => format!(
                "{}|{}|{}",
                r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
            ),
            "projects" => format!(
                "{}|{}|{}",
                r.get("project_key").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
            ),
            "sessions" => r
                .get("session_hash")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            _ => r
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        }
    };
    for r in existing_arr {
        map.insert(key_of(&r), r);
    }
    let mut added_or_updated = 0usize;
    for r in rows {
        let k = key_of(&r);
        if !k.is_empty() {
            map.insert(k, r);
            added_or_updated += 1;
        }
    }
    let mut merged: Vec<Value> = map.into_values().collect();
    merged.sort_by(|a, b| key_of(a).cmp(&key_of(b)));
    let next_seq = prev_seq.max(1) + 1;
    let hash = stable_rows_hash(&merged);
    journal::write_store(&target, &json!({ "seq": next_seq, "hash": hash, "rows": merged }))?;

    // Save high-water and updatedAt metadata
    let hw_path = dev_dir.join("high-water.json");
    let mut hw = journal::read_store(&hw_path, json!({}))?
        .as_object()
        .cloned()
        .unwrap_or_default();
    let prev = hw.get(kind).and_then(|v| v.as_u64()).unwrap_or(0);
    hw.insert(kind.to_string(), json!(prev.max(1) + 1));
    journal::write_store(&hw_path, &Value::Object(hw))?;
    Ok(added_or_updated)
}

pub fn export_local_usage_snapshot(tracker_dir: &Path, machine_id: &str) -> Result<Value> {
    let rows = queue::read_queue_rows(&tracker_dir.join("queue.jsonl"));
    let captured = fork_costs::capture_frozen_costs(tracker_dir, rows, false)?;
    let safe: Vec<Value> = captured
        .iter()
        .filter_map(|r| sanitize_bucket_for_wire(r, machine_id))
        .collect();
    let seq = 1u64;
    Ok(json!({
        "format": "tokentracker-local-usage",
        "version": 1,
        "machine": {
            "id": machine_id,
            "name": crate::paths::get_system_device_name(),
            "platform": if cfg!(target_os = "macos") { "darwin" } else if cfg!(target_os = "windows") { "win32" } else { "linux" },
        },
        "sequence": seq,
        "generated_at": Utc::now().to_rfc3339(),
        "rows": safe,
    }))
}

pub fn import_local_usage_snapshot(tracker_dir: &Path, snapshot: &Value) -> Result<usize> {
    let machine = snapshot
        .get("machine")
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("invalid snapshot"))?;
    let rows = snapshot
        .get("rows")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow::anyhow!("invalid snapshot rows"))?;
    let imports_dir = tracker_dir.join("webdav").join("imports").join(machine);
    journal::write_store(&imports_dir.join("device.json"), &snapshot["machine"])?;
    let existing = journal::read_store(&imports_dir.join("buckets.json"), json!([]))?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut merged = Vec::new();
    if let Some(arr) = existing.as_array() {
        for r in arr {
            let k = format!(
                "{}|{}|{}",
                r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
            );
            seen.insert(k);
            merged.push(r.clone());
        }
    }
    let mut count = 0usize;
    for r in rows {
        let k = format!(
            "{}|{}|{}",
            r.get("source").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("model").and_then(|v| v.as_str()).unwrap_or(""),
            r.get("hour_start").and_then(|v| v.as_str()).unwrap_or("")
        );
        if seen.insert(k) {
            merged.push(r.clone());
            count += 1;
        }
    }
    journal::write_store(&imports_dir.join("buckets.json"), &Value::Array(merged))?;
    let _ = atomic_write_bytes(
        &tracker_dir.join("local-usage.json"),
        serde_json::to_string_pretty(&json!({ "updated_at": Utc::now().to_rfc3339() }))?.as_bytes(),
    );
    Ok(count)
}
