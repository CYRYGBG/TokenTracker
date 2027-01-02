use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::ms_to_utc_half_hour_start;
use anyhow::{bail, Result};
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const DSH_ACCOUNTING_VERSION: i64 = 2;
const DSH_DECODE_MAX_BYTES: u64 = 512 * 1024 * 1024;

pub fn stream_dsh_lines<F>(path: &Path, mut on_line: F) -> Result<()>
where
    F: FnMut(&str),
{
    let file = File::open(path)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let is_zstd = name.ends_with(".zst") || name.ends_with(".zstd");
    if is_zstd {
        let decoder = zstd::stream::read::Decoder::new(file)?;
        let mut bounded = decoder.take(DSH_DECODE_MAX_BYTES);
        let mut reader = BufReader::with_capacity(64 * 1024, &mut bounded);
        let mut buf = Vec::with_capacity(8192);
        let mut total = 0u64;
        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total >= DSH_DECODE_MAX_BYTES && !buf.ends_with(b"\n") {
                bail!("DSH zstd decompressed size exceeded bound");
            }
            if let Ok(line) = std::str::from_utf8(&buf) {
                on_line(line.trim_end_matches(['\r', '\n']));
            }
        }
    } else {
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut buf = Vec::with_capacity(8192);
        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            if !buf.ends_with(b"\n") {
                break;
            }
            if let Ok(line) = std::str::from_utf8(&buf) {
                on_line(line.trim_end_matches(['\r', '\n']));
            }
        }
    }
    Ok(())
}

pub fn normalize_dsh_model_name(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    let tail = s.rsplit('/').next().unwrap_or(s).trim();
    if tail.is_empty() {
        None
    } else {
        Some(tail.to_string())
    }
}

pub fn dsh_usage_to_totals(usage: &Value) -> Option<BucketTotals> {
    let obj = usage.as_object()?;
    let u = |k: &str| obj.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let input = u("inputTokens");
    let output = u("outputTokens");
    let cache_read = u("cacheReadTokens");
    let cache_write = u("cacheWriteTokens");
    let reasoning = u("reasoningTokens");
    if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 && reasoning == 0 {
        return None;
    }
    Some(BucketTotals {
        input_tokens: input,
        cached_input_tokens: cache_read,
        cache_creation_input_tokens: cache_write,
        output_tokens: output,
        reasoning_output_tokens: reasoning,
        total_tokens: input + output + cache_read + cache_write + reasoning,
        billable_total_tokens: input + output + cache_read + cache_write + reasoning,
        conversation_count: 1,
        ..Default::default()
    })
}

fn parse_dsh_version(name: &str) -> (bool, i64, bool) {
    // Returns (is_session_file, version_num, is_zstd)
    let is_zstd = name.ends_with(".zst") || name.ends_with(".zstd");
    let stem = name
        .trim_end_matches(".zstd")
        .trim_end_matches(".zst");
    if stem == "session.jsonl" {
        return (true, 0, is_zstd);
    }
    if let Some(rest) = stem.strip_prefix("session.v").and_then(|r| r.strip_suffix(".jsonl")) {
        if let Ok(v) = rest.parse::<i64>() {
            return (true, v, is_zstd);
        }
    }
    (false, -1, false)
}

fn discover_dsh_session_files(home: &Path) -> Vec<PathBuf> {
    let dsh_home = std::env::var("DSH_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".dsh"));
    let sessions_dir = dsh_home.join("sessions");
    if !sessions_dir.is_dir() {
        return Vec::new();
    }
    // Keep highest version per session directory (preferring zstd over jsonl if tied)
    let mut best_by_dir: HashMap<PathBuf, (i64, bool, PathBuf)> = HashMap::new();
    for entry in WalkDir::new(&sessions_dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let (ok, ver, is_zstd) = parse_dsh_version(name);
        if !ok {
            continue;
        }
        let Some(parent) = p.parent().map(Path::to_path_buf) else {
            continue;
        };
        let replace = match best_by_dir.get(&parent) {
            None => true,
            Some((pv, pz, _)) => ver > *pv || (ver == *pv && is_zstd && !*pz),
        };
        if replace {
            best_by_dir.insert(parent, (ver, is_zstd, p.to_path_buf()));
        }
    }
    let mut out: Vec<PathBuf> = best_by_dir.into_values().map(|x| x.2).collect();
    out.sort();
    out
}

pub fn collect_dsh(
    home: &Path,
    _tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<usize> {
    let files = discover_dsh_session_files(home);
    if files.is_empty() {
        return Ok(0);
    }

    let dsh_obj = store
        .core
        .entry("dsh".to_string())
        .or_insert_with(|| json!({ "files": {}, "sessions": {}, "messageOwners": {} }));

    let mut file_cursors: HashMap<String, Value> = dsh_obj
        .get("files")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let mut message_owners: HashMap<String, String> = dsh_obj
        .get("messageOwners")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let mut processed = 0usize;
    for path in files {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            meta.ino()
        };
        #[cfg(not(unix))]
        let inode = 0u64;

        let key = path.to_string_lossy().to_string();
        let prev = file_cursors.get(&key);
        if let Some(p) = prev {
            let ver = p
                .get("accountingVersion")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let same_stat = p.get("inode").and_then(|v| v.as_u64()) == Some(inode)
                && p.get("size").and_then(|v| v.as_u64()) == Some(size)
                && (p.get("mtimeMs").and_then(|v| v.as_f64()).unwrap_or(-1.0) - mtime_ms).abs()
                    < 1.0;
            if ver == DSH_ACCOUNTING_VERSION && same_stat {
                continue;
            }
        }

        let file_reset = prev
            .map(|p| {
                let pi = p.get("inode").and_then(|v| v.as_u64());
                let ps = p.get("size").and_then(|v| v.as_u64());
                let pv = p.get("accountingVersion").and_then(|v| v.as_i64()).unwrap_or(0);
                pv != DSH_ACCOUNTING_VERSION
                    || (pi.is_some() && pi != Some(inode))
                    || (ps.is_some() && size < ps.unwrap())
            })
            .unwrap_or(true);

        let last_seq = if file_reset {
            -1
        } else {
            prev.and_then(|p| p.get("lastSeq"))
                .and_then(|v| v.as_i64())
                .unwrap_or(-1)
        };
        let last_line = if file_reset {
            -1
        } else {
            prev.and_then(|p| p.get("lastLine"))
                .and_then(|v| v.as_i64())
                .unwrap_or(-1)
        };

        struct DshRow {
            seq: Option<i64>,
            line: i64,
            msg_id: Option<String>,
            model: String,
            time_ms: i64,
            totals: BucketTotals,
        }

        let mut session_id: Option<String> = None;
        let mut header_model: Option<String> = None;
        let mut cwd: Option<String> = None;
        let mut is_seeded = false;
        let mut seed_length: Option<i64> = None;
        let mut inherited_through: i64 = -1;
        let mut max_seq = last_seq;
        let mut max_line: i64 = -1;
        let mut raw_rows: Vec<DshRow> = Vec::new();
        let mut line_idx: i64 = -1;

        if stream_dsh_lines(&path, |line| {
            line_idx += 1;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return;
            }
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                return;
            };
            max_line = line_idx;
            let ev_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
            let data = v.get("data");
            if ev_type == "session" || ev_type == "session/start" {
                if let Some(id) = v
                    .get("id")
                    .or_else(|| data.and_then(|d| d.get("id").or_else(|| d.get("sessionId"))))
                    .and_then(|x| x.as_str())
                {
                    let trimmed_id = id.trim();
                    if !trimmed_id.is_empty() {
                        session_id = Some(trimmed_id.to_string());
                    }
                }
                if cwd.is_none() {
                    if let Some(c) = v
                        .get("cwd")
                        .or_else(|| data.and_then(|d| d.get("cwd").or_else(|| d.get("workspace"))))
                        .and_then(|x| x.as_str())
                    {
                        if !c.trim().is_empty() {
                            cwd = Some(c.trim().to_string());
                        }
                    }
                }
                is_seeded = v.get("isSeeded").and_then(|x| x.as_bool()).unwrap_or(false)
                    || data
                        .and_then(|d| d.get("isSeeded"))
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false);
                seed_length = v
                    .get("seedLength")
                    .or_else(|| data.and_then(|d| d.get("seedLength")))
                    .and_then(|x| x.as_i64());
                return;
            }
            if let Some(seq) = v.get("seq").and_then(|x| x.as_i64()) {
                if seq > max_seq {
                    max_seq = seq;
                }
            }
            let Some(data_obj) = data else {
                return;
            };
            if ev_type == "session/end-seed" {
                if data_obj.get("inherited").and_then(|x| x.as_bool()) == Some(true) {
                    inherited_through = line_idx;
                }
                return;
            }
            if ev_type == "request/header" {
                if let Some(m) = data_obj
                    .get("header")
                    .and_then(|h| h.get("config"))
                    .and_then(|c| c.get("model"))
                    .and_then(|x| x.as_str())
                {
                    if let Some(nm) = normalize_dsh_model_name(Some(m)) {
                        header_model = Some(nm);
                    }
                }
                return;
            }
            if ev_type != "assistant/message" && ev_type != "message/assistant" {
                return;
            }
            // Exclude failed finish states in v1 when finishReason indicates failure with no tokens
            let model = data_obj
                .get("message")
                .and_then(|m| m.get("source"))
                .and_then(|s| s.get("model"))
                .and_then(|x| x.as_str())
                .or_else(|| data_obj.get("model").and_then(|x| x.as_str()))
                .and_then(|m| normalize_dsh_model_name(Some(m)))
                .or_else(|| header_model.clone());
            let usage_val = data_obj.get("usage").or_else(|| v.get("usage"));
            let totals = usage_val.and_then(dsh_usage_to_totals);
            let time_ms = v
                .get("time")
                .or_else(|| v.get("timestamp"))
                .or_else(|| data_obj.get("time"))
                .or_else(|| data_obj.get("timestamp"))
                .and_then(|x| x.as_i64());
            let (Some(mdl), Some(tot), Some(tm)) = (model, totals, time_ms) else {
                return;
            };
            if tm <= 0 {
                return;
            }
            let msg_id = data_obj
                .get("message")
                .and_then(|m| m.get("id"))
                .and_then(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            raw_rows.push(DshRow {
                seq: v.get("seq").and_then(|x| x.as_i64()),
                line: line_idx,
                msg_id,
                model: mdl,
                time_ms: tm,
                totals: tot,
            });
        })
        .is_err()
        {
            continue;
        }

        let seed_complete = !is_seeded || inherited_through >= 0 || seed_length.is_some();
        let mut seen_local = HashSet::new();
        let proj_meta = cwd
            .as_deref()
            .and_then(|c| cached_project_for_cwd(c, machine_id, project_cache));

        for row in raw_rows {
            if let Some(ref mid) = row.msg_id {
                if !seen_local.insert(mid.clone()) {
                    continue;
                }
            }
            if !seed_complete || row.line <= inherited_through {
                continue;
            }
            if let Some(sl) = seed_length {
                if row.seq.map(|s| s < sl).unwrap_or(true) {
                    continue;
                }
            }
            let is_new = match row.seq {
                Some(s) => s > last_seq,
                None => row.line > last_line,
            };
            if !is_new {
                continue;
            }
            if let Some(ref mid) = row.msg_id {
                if let Some(owner) = message_owners.get(mid) {
                    if session_id.as_deref() != Some(owner.as_str()) {
                        continue;
                    }
                } else if let Some(ref sid) = session_id {
                    message_owners.insert(mid.clone(), sid.clone());
                }
            }
            let Some(bstart) = ms_to_utc_half_hour_start(row.time_ms) else {
                continue;
            };
            acc.add_bucket("dsh", &row.model, &bstart, &row.totals);
            if let Some((ref pk, ref pref)) = proj_meta {
                acc.add_project_bucket(pk, pref.as_deref(), "dsh", &bstart, &row.totals);
            }
        }

        file_cursors.insert(
            key,
            json!({
                "inode": inode,
                "size": size,
                "mtimeMs": mtime_ms,
                "sessionId": session_id,
                "lastSeq": max_seq,
                "lastLine": max_line,
                "accountingVersion": DSH_ACCOUNTING_VERSION,
                "updatedAt": Utc::now().to_rfc3339(),
            }),
        );
        processed += 1;
    }

    if processed > 0 {
        let owners_val = Value::Object(
            message_owners
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        );
        let files_val = Value::Object(file_cursors.into_iter().collect());
        if let Some(obj) = store.core.get_mut("dsh").and_then(|v| v.as_object_mut()) {
            obj.insert("files".to_string(), files_val);
            obj.insert("messageOwners".to_string(), owners_val);
            obj.insert("accountingVersion".to_string(), json!(DSH_ACCOUNTING_VERSION));
            obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        }
    }

    Ok(processed)
}
