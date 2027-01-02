use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::ms_to_utc_half_hour_start;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

fn resolve_zcode_db_path(home: &Path) -> Option<PathBuf> {
    let custom = std::env::var("ZCODE_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let candidate = custom
        .unwrap_or_else(|| home.join(".zcode"))
        .join("cli")
        .join("db")
        .join("db.sqlite");
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn is_zcode_native_provider(provider: &str) -> bool {
    let p = provider.trim().to_lowercase();
    if p.is_empty() {
        return false;
    }
    !(p.contains("anthropic") || p.contains("openai") || p.contains("google"))
}

fn imported_zcode_session_ids(tracker_dir: &Path) -> HashSet<String> {
    let reg_path = tracker_dir.join("session-sync").join("registry.json");
    let Ok(bytes) = fs::read(reg_path) else {
        return HashSet::new();
    };
    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
        return HashSet::new();
    };
    let mut out = HashSet::new();
    if let Some(imp) = val.get("imported").and_then(|v| v.as_object()) {
        for entry in imp.values() {
            if entry.get("agent").and_then(|v| v.as_str()) == Some("zcode") {
                if let Some(sid) = entry.get("sessionId").and_then(|v| v.as_str()) {
                    out.insert(sid.to_string());
                }
            }
        }
    }
    out
}

pub fn collect_zcode(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<usize> {
    let Some(db_path) = resolve_zcode_db_path(home) else {
        return Ok(0);
    };
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Ok(0);
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));

    let zcode_state = store
        .core
        .entry("zcode".to_string())
        .or_insert_with(|| json!({ "messages": {}, "dbCursor": {} }));
    let mut seen_msgs: HashMap<String, Value> = zcode_state
        .get("messages")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();

    let imported_sessions = imported_zcode_session_ids(tracker_dir);
    let mut processed = 0usize;

    // Check if native model_usage table exists
    let has_native_table: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='model_usage'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        > 0;

    if has_native_table {
        let mut stmt = conn.prepare(
            "SELECT m.id, m.session_id, m.provider_id, m.model_id, m.status, m.started_at, \
             m.input_tokens, m.output_tokens, m.reasoning_tokens, \
             m.cache_creation_input_tokens, m.cache_read_input_tokens, s.directory \
             FROM model_usage m LEFT JOIN session s ON s.id = m.session_id \
             WHERE m.status = 'completed' OR m.output_tokens > 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1).unwrap_or_default(),
                row.get::<_, String>(2).unwrap_or_default(),
                row.get::<_, String>(3).unwrap_or_default(),
                row.get::<_, i64>(5).unwrap_or(0),
                row.get::<_, i64>(6).unwrap_or(0).max(0) as u64,
                row.get::<_, i64>(7).unwrap_or(0).max(0) as u64,
                row.get::<_, i64>(8).unwrap_or(0).max(0) as u64,
                row.get::<_, i64>(9).unwrap_or(0).max(0) as u64,
                row.get::<_, i64>(10).unwrap_or(0).max(0) as u64,
                row.get::<_, Option<String>>(11).unwrap_or(None),
            ))
        })?;

        let mut counted_sessions: HashSet<String> = HashSet::new();
        for row_res in rows.flatten() {
            let (id, sid, provider, model, started_at, raw_in, raw_out, reas, cw, cr, dir) = row_res;
            if !is_zcode_native_provider(&provider) || imported_sessions.contains(&sid) {
                continue;
            }
            let msg_key = format!("mu:{id}");
            if seen_msgs.contains_key(&msg_key) {
                continue;
            }
            let Some(hs) = ms_to_utc_half_hour_start(started_at) else {
                continue;
            };
            // ZCode stores inclusive parent counters: input includes cache_read + cache_write,
            // output includes reasoning.
            let inp = raw_in.saturating_sub(cr).saturating_sub(cw);
            let out = raw_out.saturating_sub(reas);
            let total = inp + out + cw + cr + reas;
            if total == 0 {
                continue;
            }

            let conv_add = if counted_sessions.insert(format!("{sid}|{hs}")) {
                1
            } else {
                0
            };
            let bt = BucketTotals {
                input_tokens: inp,
                cached_input_tokens: cr,
                cache_creation_input_tokens: cw,
                output_tokens: out,
                reasoning_output_tokens: reas,
                total_tokens: total,
                billable_total_tokens: total,
                conversation_count: conv_add,
                ..Default::default()
            };
            let model_name = if model.trim().is_empty() {
                "glm-5"
            } else {
                model.trim()
            };
            acc.add_bucket("zcode", model_name, &hs, &bt);
            if let Some(d) = dir {
                if let Some((pk, pref)) = cached_project_for_cwd(&d, machine_id, project_cache) {
                    acc.add_project_bucket(&pk, pref.as_deref(), "zcode", &hs, &bt);
                }
            }
            seen_msgs.insert(msg_key, json!({ "ts": started_at }));
            processed += 1;
        }
    }

    let mut msgs_map = serde_json::Map::new();
    for (k, v) in seen_msgs {
        msgs_map.insert(k, v);
    }
    store.core.insert(
        "zcode".to_string(),
        json!({
            "messages": Value::Object(msgs_map),
            "dbCursor": { "updatedAt": Utc::now().to_rfc3339() },
            "updatedAt": Utc::now().to_rfc3339(),
        }),
    );

    Ok(processed)
}
