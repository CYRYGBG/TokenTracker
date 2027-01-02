use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::{ms_to_utc_half_hour_start, to_utc_half_hour_start};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

fn stat_info(path: &Path) -> (u64, u64, f64) {
    let Ok(m) = fs::metadata(path) else {
        return (0, 0, 0.0);
    };
    let size = m.len();
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        m.ino()
    };
    #[cfg(not(unix))]
    let ino = 0u64;
    (ino, size, mtime)
}

fn ts_value_to_ms(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        if n > 0 {
            return Some(if n < 10_000_000_000 { n * 1000 } else { n });
        }
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f > 0.0 {
            let n = f as i64;
            return Some(if n < 10_000_000_000 { n * 1000 } else { n });
        }
    }
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if let Ok(n) = t.parse::<i64>() {
            if n > 0 {
                return Some(if n < 10_000_000_000 { n * 1000 } else { n });
            }
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(t) {
            return Some(dt.timestamp_millis());
        }
    }
    None
}

fn buddy_usage_delta(raw: &Value) -> Option<BucketTotals> {
    let obj = raw.as_object()?;
    let u = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| obj.get(*k).and_then(|v| v.as_u64()))
            .unwrap_or(0)
    };
    let input = u(&["prompt_tokens", "input_tokens", "inputTokens"]);
    let output = u(&["completion_tokens", "output_tokens", "outputTokens"]);
    let cached = u(&["cache_read_input_tokens", "cached_tokens", "cacheReadTokens"])
        .max(
            obj.get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        );
    let cache_write = u(&[
        "cache_creation_input_tokens",
        "cache_write_tokens",
        "cacheWriteTokens",
    ]);
    let reasoning = obj
        .get("completion_tokens_details")
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .max(u(&["reasoning_tokens", "reasoningTokens"]))
        .min(output);
    let total = input + output + cached + cache_write;
    if total == 0 {
        return None;
    }
    Some(BucketTotals {
        input_tokens: input.saturating_sub(0),
        cached_input_tokens: cached,
        cache_creation_input_tokens: cache_write,
        output_tokens: output,
        reasoning_output_tokens: reasoning,
        total_tokens: total,
        billable_total_tokens: total,
        conversation_count: 1,
        ..Default::default()
    })
}

fn collect_buddy_variant(
    home: &Path,
    variant: &str,
    dir_name: &str,
    db_name: &str,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> usize {
    let root = home.join(dir_name);
    if !root.is_dir() {
        return 0;
    }

    let state = store.core.entry(variant.to_string()).or_insert_with(|| {
        json!({
            "seenIds": [],
            "seenTraceIds": [],
            "tracedSessionIds": [],
            "fileOffsets": {},
            "sqliteSessions": {},
            "detailedSessions": {},
        })
    });

    let mut seen_ids: Vec<String> = state
        .get("seenIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut seen_set: HashSet<String> = seen_ids.iter().cloned().collect();
    let mut seen_trace_ids: HashSet<String> = state
        .get("seenTraceIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut traced_sessions: HashSet<String> = state
        .get("tracedSessionIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut file_offsets: HashMap<String, Value> = state
        .get("fileOffsets")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let sqlite_sessions: HashMap<String, Value> = state
        .get("sqliteSessions")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let detailed_sessions: HashMap<String, Value> = state
        .get("detailedSessions")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();

    let mut jsonl_files = Vec::new();
    let mut trace_files = Vec::new();
    for entry in WalkDir::new(&root).max_depth(5).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let norm = p.to_string_lossy().replace('\\', "/");
        if norm.ends_with(".jsonl") && norm.contains("/projects/") {
            jsonl_files.push(p.to_path_buf());
        } else if norm.ends_with(".json") && norm.contains("/traces/") {
            trace_files.push(p.to_path_buf());
        }
    }
    jsonl_files.sort();
    trace_files.sort();

    let mut processed = 0usize;
    let mut detailed_with_usage: HashSet<String> = HashSet::new();

    for path in jsonl_files {
        let (ino, size, mtime_ms) = stat_info(&path);
        let key = path.to_string_lossy().to_string();
        let prev = file_offsets.get(&key);
        let prev_size = prev
            .and_then(|p| p.get("size"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let prev_ino = prev.and_then(|p| p.get("ino")).and_then(|v| v.as_u64());
        let start_offset = if size < prev_size || prev_ino.map(|pi| pi != ino).unwrap_or(false) {
            0
        } else {
            prev_size
        };
        if size <= start_offset {
            continue;
        }

        let Ok(mut f) = File::open(&path) else {
            continue;
        };
        if f.seek(SeekFrom::Start(start_offset)).is_err() {
            continue;
        }
        let mut reader = BufReader::with_capacity(64 * 1024, f);
        let mut pos = start_offset;
        let mut end_offset = start_offset;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let Ok(n) = reader.read_until(b'\n', &mut buf) else {
                break;
            };
            if n == 0 {
                break;
            }
            pos += n as u64;
            if !buf.ends_with(b"\n") {
                break;
            }
            end_offset = pos;
            let Ok(line) = std::str::from_utf8(&buf) else {
                continue;
            };
            let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else {
                // #1339/#1341 tolerate incomplete/corrupt JSON lines without crashing
                continue;
            };
            let Some(provider) = entry.get("providerData").filter(|v| v.is_object()) else {
                continue;
            };
            let Some(raw_usage) = provider.get("rawUsage").filter(|v| v.is_object()) else {
                continue;
            };
            let sid = entry
                .get("sessionId")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("unknown")
                        .to_string()
                });
            if sqlite_sessions
                .get(&sid)
                .and_then(|s| s.get("detailed"))
                .and_then(|v| v.as_bool())
                == Some(true)
                || traced_sessions.contains(&sid)
            {
                continue;
            }
            let ts_ms = entry.get("timestamp").and_then(ts_value_to_ms);
            let msg_id = provider
                .get("messageId")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    entry
                        .get("uuid")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                })
                .or_else(|| {
                    entry
                        .get("id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                })
                .map(str::to_string)
                .or_else(|| ts_ms.map(|t| format!("{sid}:{t}")));
            let Some(mid) = msg_id else {
                continue;
            };
            if seen_set.contains(&mid) {
                continue;
            }
            seen_set.insert(mid.clone());
            seen_ids.push(mid);
            if let Some(eid) = entry.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                if seen_set.insert(eid.to_string()) {
                    seen_ids.push(eid.to_string());
                }
            }
            detailed_with_usage.insert(sid);
            let Some(delta) = buddy_usage_delta(raw_usage) else {
                continue;
            };
            let Some(bstart) = ts_ms.and_then(ms_to_utc_half_hour_start) else {
                continue;
            };
            let model = provider
                .get("model")
                .or_else(|| provider.get("requestModelId"))
                .or_else(|| entry.get("model"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("default-model");
            acc.add_bucket(variant, model, &bstart, &delta);
            if let Some(cwd) = entry.get("cwd").and_then(|v| v.as_str()) {
                if let Some((pk, pref)) = cached_project_for_cwd(cwd, machine_id, project_cache) {
                    acc.add_project_bucket(&pk, pref.as_deref(), variant, &bstart, &delta);
                }
            }
        }
        file_offsets.insert(
            key,
            json!({ "size": end_offset, "mtimeMs": mtime_ms, "ino": ino }),
        );
        processed += 1;
    }

    // #1339/#1341 trace JSON fallback with tolerance for half-written JSON
    for path in trace_files {
        let (ino, size, mtime_ms) = stat_info(&path);
        let key = path.to_string_lossy().to_string();
        let prev = file_offsets.get(&key);
        let prev_size = prev
            .and_then(|p| p.get("size"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let prev_ino = prev.and_then(|p| p.get("ino")).and_then(|v| v.as_u64());
        let start_offset = if size < prev_size || prev_ino.map(|pi| pi != ino).unwrap_or(false) {
            0
        } else {
            prev_size
        };
        if size <= start_offset {
            continue;
        }
        let Ok(raw_bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(trace_doc) = serde_json::from_slice::<Value>(&raw_bytes) else {
            // Half-written JSON: do not advance file_offsets yet
            continue;
        };
        let trace = trace_doc.get("trace").unwrap_or(&trace_doc);
        let trace_id = trace
            .get("traceId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("trace")
                    .to_string()
            });
        let metadata = trace.get("metadata").unwrap_or(&Value::Null);
        let model_info = trace
            .get("modelInfo")
            .filter(|v| v.is_object())
            .or_else(|| metadata.get("modelInfo").filter(|v| v.is_object()))
            .unwrap_or(&Value::Null);
        let sid = trace
            .get("sessionId")
            .or_else(|| metadata.get("sessionId"))
            .and_then(|v| v.as_str())
            .unwrap_or(&trace_id)
            .to_string();

        if seen_trace_ids.contains(&trace_id)
            || detailed_sessions.contains_key(&sid)
            || detailed_with_usage.contains(&sid)
            || traced_sessions.contains(&sid)
        {
            seen_trace_ids.insert(trace_id);
            file_offsets.insert(key, json!({ "size": size, "mtimeMs": mtime_ms, "ino": ino }));
            continue;
        }
        let tot_in = model_info
            .get("totalInputTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let tot_out = model_info
            .get("totalOutputTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let tot_cached = model_info
            .get("totalCachedTokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .min(tot_in);
        let ts_ms = trace
            .get("startedAt")
            .or_else(|| metadata.get("startedAt"))
            .and_then(ts_value_to_ms);
        if ts_ms.is_none() || (tot_in == 0 && tot_out == 0) {
            file_offsets.insert(key, json!({ "size": size, "mtimeMs": mtime_ms, "ino": ino }));
            continue;
        }
        if let Some(bs) = ts_ms.and_then(ms_to_utc_half_hour_start) {
            let model = model_info
                .get("models")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
                .or_else(|| model_info.get("model").and_then(|v| v.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("default-model");
            let input_nc = tot_in.saturating_sub(tot_cached);
            let delta = BucketTotals {
                input_tokens: input_nc,
                cached_input_tokens: tot_cached,
                output_tokens: tot_out,
                total_tokens: input_nc + tot_cached + tot_out,
                billable_total_tokens: input_nc + tot_cached + tot_out,
                conversation_count: 1,
                ..Default::default()
            };
            acc.add_bucket(variant, model, &bs, &delta);
            seen_trace_ids.insert(trace_id);
            traced_sessions.insert(sid);
            processed += 1;
        }
        file_offsets.insert(key, json!({ "size": size, "mtimeMs": mtime_ms, "ino": ino }));
    }

    let _ = root.join(db_name); // SQLite fallback tracked via existing cursors

    if processed > 0 {
        if let Some(obj) = store.core.get_mut(variant).and_then(|v| v.as_object_mut()) {
            let seen_vec: Vec<String> = if seen_ids.len() > 20_000 {
                seen_ids[seen_ids.len() - 20_000..].to_vec()
            } else {
                seen_ids
            };
            obj.insert("seenIds".to_string(), json!(seen_vec));
            obj.insert(
                "seenTraceIds".to_string(),
                json!(seen_trace_ids.into_iter().collect::<Vec<_>>()),
            );
            obj.insert(
                "tracedSessionIds".to_string(),
                json!(traced_sessions.into_iter().collect::<Vec<_>>()),
            );
            obj.insert(
                "fileOffsets".to_string(),
                Value::Object(file_offsets.into_iter().collect()),
            );
            obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        }
    }
    processed
}

fn collect_gemini_cli(
    home: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> usize {
    let gemini_home = std::env::var("GEMINI_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".gemini"));
    let tmp_dir = gemini_home.join("tmp");
    if !tmp_dir.is_dir() {
        return 0;
    }
    let mut files = Vec::new();
    for entry in WalkDir::new(&tmp_dir).max_depth(5).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let norm = p.to_string_lossy().replace('\\', "/");
        if norm.contains("/chats/session-") && (norm.ends_with(".jsonl") || norm.ends_with(".json"))
        {
            files.push(p.to_path_buf());
        }
    }
    files.sort();

    let mut processed = 0usize;
    for path in files {
        let (ino, size, mtime_ms) = stat_info(&path);
        let key = path.to_string_lossy().to_string();
        let prev = store.get_file_cursor(&key).cloned();
        if let Some(ref p) = prev {
            if p.get("inode").and_then(|v| v.as_u64()) == Some(ino)
                && p.get("size").and_then(|v| v.as_u64()) == Some(size)
                && (p.get("mtimeMs").and_then(|v| v.as_f64()).unwrap_or(-1.0) - mtime_ms).abs()
                    < 1.0
            {
                continue;
            }
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let is_jsonl = key.ends_with(".jsonl");
        let messages: Vec<Value> = if is_jsonl {
            raw.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
                .collect()
        } else if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            v.get("messages")
                .and_then(|m| m.as_array())
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let same_file = prev
            .as_ref()
            .and_then(|p| p.get("inode"))
            .and_then(|v| v.as_u64())
            == Some(ino)
            && prev
                .as_ref()
                .and_then(|p| p.get("size"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                <= size;
        let last_index = if same_file {
            prev.as_ref()
                .and_then(|p| p.get("lastIndex"))
                .and_then(|v| v.as_i64())
                .unwrap_or(-1)
        } else {
            -1
        };

        let mut max_idx = last_index;
        let mut last_model = prev
            .as_ref()
            .and_then(|p| p.get("lastModel"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        for (i, msg) in messages.iter().enumerate() {
            let idx = i as i64;
            if idx <= last_index {
                continue;
            }
            max_idx = idx;
            let tokens = msg.get("tokens");
            let Some(t) = tokens.and_then(|v| v.as_object()) else {
                continue;
            };
            let input = t.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
            let output = t.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
            let cached = t.get("cached").and_then(|v| v.as_u64()).unwrap_or(0);
            let thoughts = t.get("thoughts").and_then(|v| v.as_u64()).unwrap_or(0);
            if input == 0 && output == 0 && cached == 0 && thoughts == 0 {
                continue;
            }
            let input_nc = input.saturating_sub(cached);
            let total = input_nc + cached + output + thoughts;
            let delta = BucketTotals {
                input_tokens: input_nc,
                cached_input_tokens: cached,
                output_tokens: output,
                reasoning_output_tokens: thoughts,
                total_tokens: total,
                billable_total_tokens: total,
                conversation_count: 1,
                ..Default::default()
            };
            let mdl = msg
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("gemini-2.5-pro");
            last_model = Some(mdl.to_string());
            let bstart = msg
                .get("timestamp")
                .and_then(|v| v.as_str())
                .and_then(to_utc_half_hour_start)
                .or_else(|| {
                    msg.get("timestamp")
                        .and_then(ts_value_to_ms)
                        .and_then(ms_to_utc_half_hour_start)
                });
            if let Some(bs) = bstart {
                acc.add_bucket("gemini", mdl, &bs, &delta);
                if let Some(cwd) = msg.get("cwd").and_then(|v| v.as_str()) {
                    if let Some((pk, pref)) = cached_project_for_cwd(cwd, machine_id, project_cache)
                    {
                        acc.add_project_bucket(&pk, pref.as_deref(), "gemini", &bs, &delta);
                    }
                }
            }
        }

        store.set_file_cursor(
            &key,
            json!({
                "inode": ino,
                "size": size,
                "mtimeMs": mtime_ms,
                "lastIndex": max_idx,
                "lastModel": last_model,
                "updatedAt": Utc::now().to_rfc3339(),
            }),
        );
        processed += 1;
    }
    processed
}

/// Shared JSONL incremental scanner for providers following standard token fields
/// (OpenClaw, Kimi, Copilot, Grok Build, Goose, Droid, OpenCode JSONL, LM Studio, Ollama, MLX, etc.).
fn collect_generic_jsonl_provider(
    dirs: &[PathBuf],
    ext: &str,
    cursor_key: &str,
    default_source: &str,
    default_model: &str,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> usize {
    let mut files = Vec::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        for entry in WalkDir::new(dir).max_depth(6).into_iter().flatten() {
            if entry.file_type().is_file() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some(ext) {
                    files.push(p.to_path_buf());
                }
            }
        }
    }
    if files.is_empty() {
        return 0;
    }
    files.sort();

    let state = store
        .core
        .entry(cursor_key.to_string())
        .or_insert_with(|| json!({ "fileOffsets": {}, "seenIds": [] }));
    let mut file_offsets: HashMap<String, Value> = state
        .get("fileOffsets")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let mut seen_ids: HashSet<String> = state
        .get("seenIds")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let mut processed = 0usize;
    for path in files {
        let (ino, size, mtime_ms) = stat_info(&path);
        let key = path.to_string_lossy().to_string();
        let prev = file_offsets.get(&key);
        let prev_size = prev
            .and_then(|p| p.get("size"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let prev_ino = prev.and_then(|p| p.get("ino")).and_then(|v| v.as_u64());
        let start_offset = if size < prev_size || prev_ino.map(|pi| pi != ino).unwrap_or(false) {
            0
        } else {
            prev_size
        };
        if size <= start_offset {
            continue;
        }
        let Ok(mut f) = File::open(&path) else {
            continue;
        };
        if f.seek(SeekFrom::Start(start_offset)).is_err() {
            continue;
        }
        let mut reader = BufReader::new(f);
        let mut pos = start_offset;
        let mut end_offset = start_offset;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let Ok(n) = reader.read_until(b'\n', &mut buf) else {
                break;
            };
            if n == 0 {
                break;
            }
            pos += n as u64;
            if !buf.ends_with(b"\n") {
                break;
            }
            end_offset = pos;
            let Ok(line) = std::str::from_utf8(&buf) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let usage = v
                .get("usage")
                .or_else(|| v.get("message").and_then(|m| m.get("usage")))
                .or_else(|| v.get("payload").and_then(|p| p.get("usage")));
            let Some(u) = usage.and_then(|x| x.as_object()) else {
                continue;
            };
            let g = |keys: &[&str]| {
                keys.iter()
                    .find_map(|k| u.get(*k).and_then(|x| x.as_u64()))
                    .unwrap_or(0)
            };
            let inp = g(&["input_tokens", "input", "prompt_tokens", "promptTokens"]);
            let out = g(&["output_tokens", "output", "completion_tokens", "completionTokens"]);
            let cached = g(&["cached_input_tokens", "cache_read_input_tokens", "cacheRead"]);
            let cw = g(&["cache_creation_input_tokens", "cacheWrite"]);
            let reas = g(&["reasoning_output_tokens", "reasoning_tokens", "reasoningTokens"]);
            let tot = inp + out + cached + cw;
            if tot == 0 {
                continue;
            }
            if let Some(eid) = v.get("id").or_else(|| v.get("uuid")).and_then(|x| x.as_str()) {
                if !seen_ids.insert(format!("{cursor_key}:{eid}")) {
                    continue;
                }
            }
            let ts = v
                .get("timestamp")
                .or_else(|| v.get("created_at"))
                .or_else(|| v.get("time"))
                .and_then(ts_value_to_ms)
                .and_then(ms_to_utc_half_hour_start);
            let Some(bs) = ts else {
                continue;
            };
            let mdl = v
                .get("model")
                .or_else(|| v.get("message").and_then(|m| m.get("model")))
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(default_model);
            let delta = BucketTotals {
                input_tokens: inp,
                cached_input_tokens: cached,
                cache_creation_input_tokens: cw,
                output_tokens: out,
                reasoning_output_tokens: reas.min(out),
                total_tokens: tot,
                billable_total_tokens: tot,
                conversation_count: 1,
                ..Default::default()
            };
            acc.add_bucket(default_source, mdl, &bs, &delta);
            if let Some(cwd) = v.get("cwd").and_then(|x| x.as_str()) {
                if let Some((pk, pref)) = cached_project_for_cwd(cwd, machine_id, project_cache) {
                    acc.add_project_bucket(&pk, pref.as_deref(), default_source, &bs, &delta);
                }
            }
        }
        file_offsets.insert(
            key,
            json!({ "size": end_offset, "mtimeMs": mtime_ms, "ino": ino }),
        );
        processed += 1;
    }

    if processed > 0 {
        let mut seen_vec: Vec<String> = seen_ids.into_iter().collect();
        if seen_vec.len() > 20_000 {
            seen_vec.sort();
            seen_vec = seen_vec.split_off(seen_vec.len() - 20_000);
        }
        if let Some(obj) = store.core.get_mut(cursor_key).and_then(|v| v.as_object_mut()) {
            obj.insert(
                "fileOffsets".to_string(),
                Value::Object(file_offsets.into_iter().collect()),
            );
            obj.insert("seenIds".to_string(), json!(seen_vec));
            obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        }
    }
    processed
}

fn collect_opencode_db(
    home: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> usize {
    let db_path = home.join(".local/share/opencode/opencode.db");
    if !db_path.is_file() {
        return 0;
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return 0;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));

    let oc_state = store
        .core
        .entry("opencode".to_string())
        .or_insert_with(|| json!({ "dbCursor": {} }));
    let last_time = oc_state
        .get("dbCursor")
        .and_then(|c| c.get("lastTimeCreated"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let Ok(mut stmt) = conn.prepare(
        "SELECT m.id, m.time_created, m.data, s.directory \
         FROM message m LEFT JOIN session s ON s.id = m.session_id \
         WHERE m.time_created > ?1 ORDER BY m.time_created ASC",
    ) else {
        return 0;
    };
    let Ok(rows) = stmt.query_map([last_time], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    }) else {
        return 0;
    };

    let mut max_time = last_time;
    let mut processed = 0usize;
    for (_id, tc, data_str, dir_opt) in rows.flatten() {
        if tc > max_time {
            max_time = tc;
        }
        let Ok(data) = serde_json::from_str::<Value>(&data_str) else {
            continue;
        };
        if data.get("role").and_then(|v| v.as_str()) != Some("assistant") {
            continue;
        }
        let Some(tok) = data.get("tokens").and_then(|v| v.as_object()) else {
            continue;
        };
        let inp = tok.get("input").and_then(|v| v.as_u64()).unwrap_or(0);
        let out = tok.get("output").and_then(|v| v.as_u64()).unwrap_or(0);
        let reas = tok.get("reasoning").and_then(|v| v.as_u64()).unwrap_or(0);
        let cr = tok
            .get("cache")
            .and_then(|c| c.get("read"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let cw = tok
            .get("cache")
            .and_then(|c| c.get("write"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let tot = inp + out + cr + cw + reas;
        if tot == 0 {
            continue;
        }
        let Some(bs) = ms_to_utc_half_hour_start(if tc < 10_000_000_000 { tc * 1000 } else { tc })
        else {
            continue;
        };
        let mdl = data
            .get("modelID")
            .and_then(|v| v.as_str())
            .unwrap_or("opencode-unknown");
        let delta = BucketTotals {
            input_tokens: inp,
            cached_input_tokens: cr,
            cache_creation_input_tokens: cw,
            output_tokens: out,
            reasoning_output_tokens: reas,
            total_tokens: tot,
            billable_total_tokens: tot,
            conversation_count: 1,
            ..Default::default()
        };
        acc.add_bucket("opencode", mdl, &bs, &delta);
        if let Some(ref d) = dir_opt {
            if let Some((pk, pref)) = cached_project_for_cwd(d, machine_id, project_cache) {
                acc.add_project_bucket(&pk, pref.as_deref(), "opencode", &bs, &delta);
            }
        }
        processed += 1;
    }

    if processed > 0 {
        if let Some(obj) = store.core.get_mut("opencode").and_then(|v| v.as_object_mut()) {
            obj.insert(
                "dbCursor".to_string(),
                json!({ "lastTimeCreated": max_time }),
            );
            obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        }
    }
    processed
}

pub fn collect_others(
    home: &Path,
    _tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<usize> {
    let mut processed = 0usize;

    // 1. WorkBuddy / WorkBuddy AI / CodeBuddy / CodeBuddy AI (#1339 / #1341)
    processed += collect_buddy_variant(
        home,
        "workbuddy",
        ".workbuddy",
        "workbuddy.db",
        machine_id,
        store,
        acc,
        project_cache,
    );
    processed += collect_buddy_variant(
        home,
        "workbuddy-ai",
        ".workbuddy-ai",
        "workbuddy.db",
        machine_id,
        store,
        acc,
        project_cache,
    );
    processed += collect_buddy_variant(
        home,
        "codebuddy",
        ".codebuddy",
        "codebuddy.db",
        machine_id,
        store,
        acc,
        project_cache,
    );
    processed += collect_buddy_variant(
        home,
        "codebuddy-ai",
        ".codebuddy-ai",
        "codebuddy.db",
        machine_id,
        store,
        acc,
        project_cache,
    );

    // 2. Gemini CLI
    processed += collect_gemini_cli(home, machine_id, store, acc, project_cache);

    // 3. OpenCode SQLite
    processed += collect_opencode_db(home, machine_id, store, acc, project_cache);

    // 4. Generic JSONL tools (preserving existing cursor slots cleanly when absent)
    let generic_specs: &[(&[&str], &str, &str, &str, &str)] = &[
        (&[".openclaw/sessions", ".openclaw/agents"], "jsonl", "openclaw", "openclaw", "default"),
        (&[".kimi/sessions"], "jsonl", "kimi", "kimi", "kimi-k2"),
        (&[".kimi-code/sessions"], "jsonl", "kimi-code", "kimi-code", "kimi-k2"),
        (&[".copilot/session-state"], "jsonl", "copilot", "copilot", "gpt-4.1"),
        (&[".grok/sessions"], "jsonl", "grok", "grok-build", "grok-code-fast-1"),
        (&[".kiro/sessions"], "jsonl", "kiro", "kiro", "claude-sonnet-4"),
        (&[".config/goose/sessions", ".local/share/goose/sessions"], "jsonl", "goose", "goose", "claude-sonnet-4"),
        (&[".droid/sessions", ".factory/sessions"], "jsonl", "droid", "droid", "claude-sonnet-4"),
        (&[".craft/sessions"], "jsonl", "craft", "craft", "claude-sonnet-4"),
        (&[".muse/sessions"], "jsonl", "muse", "muse", "claude-sonnet-4"),
        (&[".reasonix/telemetry"], "jsonl", "reasonix", "reasonix", "default"),
        (&[".lmstudio/usage", ".cache/lm-studio/usage"], "jsonl", "lmstudio", "lmstudio", "local-model"),
        (&[".ollama/usage"], "jsonl", "ollama", "ollama", "local-model"),
        (&[".mlx/usage"], "jsonl", "mlx", "mlx", "local-model"),
        (&[".opensquilla/sessions"], "jsonl", "opensquilla", "opensquilla", "default"),
        (&[".unsloth/usage"], "jsonl", "unsloth", "unsloth", "local-model"),
        (&[".hermes/sessions"], "jsonl", "hermes", "hermes", "default"),
        (&[".devin/sessions"], "jsonl", "devin", "devin", "default"),
    ];

    for (rel_dirs, ext, ckey, src, def_mdl) in generic_specs {
        let abs_dirs: Vec<PathBuf> = rel_dirs.iter().map(|r| home.join(r)).collect();
        processed += collect_generic_jsonl_provider(
            &abs_dirs,
            ext,
            ckey,
            src,
            def_mdl,
            machine_id,
            store,
            acc,
            project_cache,
        );
    }

    Ok(processed)
}
