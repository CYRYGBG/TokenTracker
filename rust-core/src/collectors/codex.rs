use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::fs_util::atomic_write_bytes;
use crate::queue::to_utc_half_hour_start;
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const CODEX_STREAM_MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024; // #1417 8 GiB bomb guard
const OPENAI_LONG_CONTEXT_INPUT_THRESHOLD: u64 = 272_000;

#[derive(Debug, Default)]
pub struct CodexCollectResult {
    pub files_processed: usize,
    pub skipped_files: usize,
}

#[derive(Debug, Clone, Default)]
struct CodexTokenCounters {
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_creation_input_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
    total_tokens: u64,
}

impl CodexTokenCounters {
    fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let u = |k: &str| obj.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        let raw_input = u("input_tokens");
        let cached = u("cached_input_tokens");
        let cw = u("cache_creation_input_tokens").max(u("cache_write_input_tokens"));
        let output = u("output_tokens");
        let reasoning = u("reasoning_output_tokens").min(output);
        let non_cached_input = raw_input.saturating_sub(cached);
        let total = obj
            .get("total_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(non_cached_input + cached + cw + output);
        Some(Self {
            input_tokens: non_cached_input,
            cached_input_tokens: cached,
            cache_creation_input_tokens: cw,
            output_tokens: output,
            reasoning_output_tokens: reasoning,
            total_tokens: total,
        })
    }

    fn from_cursor_last_total(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let u = |k: &str| obj.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        Some(Self {
            input_tokens: u("input_tokens"),
            cached_input_tokens: u("cached_input_tokens"),
            cache_creation_input_tokens: u("cache_creation_input_tokens")
                .max(u("cache_write_input_tokens")),
            output_tokens: u("output_tokens"),
            reasoning_output_tokens: u("reasoning_output_tokens"),
            total_tokens: u("total_tokens"),
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "input_tokens": self.input_tokens,
            "cached_input_tokens": self.cached_input_tokens,
            "cache_write_input_tokens": self.cache_creation_input_tokens,
            "output_tokens": self.output_tokens,
            "reasoning_output_tokens": self.reasoning_output_tokens,
            "total_tokens": self.total_tokens,
        })
    }

    fn delta_from(&self, prev: &CodexTokenCounters) -> Option<Self> {
        if self.total_tokens < prev.total_tokens
            || self.input_tokens < prev.input_tokens
            || self.output_tokens < prev.output_tokens
        {
            return None; // Reset/compaction -> treat as fresh baseline
        }
        let d_in = self.input_tokens - prev.input_tokens;
        let d_ca = self.cached_input_tokens.saturating_sub(prev.cached_input_tokens);
        let d_cw = self
            .cache_creation_input_tokens
            .saturating_sub(prev.cache_creation_input_tokens);
        let d_out = self.output_tokens - prev.output_tokens;
        let d_re = self
            .reasoning_output_tokens
            .saturating_sub(prev.reasoning_output_tokens);
        let d_tot = d_in + d_ca + d_cw + d_out;
        if d_tot == 0 && self.total_tokens == prev.total_tokens {
            return Some(Self::default());
        }
        Some(Self {
            input_tokens: d_in,
            cached_input_tokens: d_ca,
            cache_creation_input_tokens: d_cw,
            output_tokens: d_out,
            reasoning_output_tokens: d_re.min(d_out),
            total_tokens: self.total_tokens.saturating_sub(prev.total_tokens).max(d_tot),
        })
    }
}

pub fn is_compressed_rollout(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.starts_with("rollout-") && (name.ends_with(".jsonl.zst") || name.ends_with(".jsonl.zstd"))
}

pub fn is_rollout_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.starts_with("rollout-") && (name.ends_with(".jsonl") || is_compressed_rollout(path))
}

fn discover_codex_roots(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut roots = Vec::new();
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    if codex_home.join("sessions").is_dir() {
        roots.push(("codex", codex_home.join("sessions")));
    }
    if codex_home.join("archived_sessions").is_dir() {
        roots.push(("codex", codex_home.join("archived_sessions")));
    }
    let code_home = home.join(".code");
    if code_home.join("sessions").is_dir() {
        roots.push(("every-code", code_home.join("sessions")));
    }
    roots
}

fn file_inode(meta: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    }
    #[cfg(not(unix))]
    {
        meta.len()
    }
}

/// #1417 Streaming zstd line-by-line decoder with 8 GiB decompression cap and
/// multi-frame support, using O(1) memory regardless of uncompressed size.
pub fn stream_zstd_lines(path: &Path, mut on_line: impl FnMut(&str)) -> Result<()> {
    let f = File::open(path)?;
    let mut reader = BufReader::new(f);
    let mut decoder = zstd::stream::read::Decoder::new(&mut reader)?;
    decoder.window_log_max(31)?;
    let mut buf_dec = BufReader::with_capacity(64 * 1024, decoder);
    let mut total_bytes: u64 = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let n = buf_dec.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        total_bytes += n as u64;
        if total_bytes > CODEX_STREAM_MAX_BYTES {
            anyhow::bail!("Codex archive exceeds {CODEX_STREAM_MAX_BYTES} decompressed bytes");
        }
        on_line(line.trim_end_matches(['\r', '\n']));
    }
    Ok(())
}

pub fn collect_codex(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<CodexCollectResult> {
    let mut result = CodexCollectResult::default();
    let mut gaps: Vec<Value> = Vec::new();
    let mut discovered: Vec<(&'static str, PathBuf)> = Vec::new();

    for (src, root) in discover_codex_roots(home) {
        for entry in WalkDir::new(&root).follow_links(true).into_iter().flatten() {
            if entry.file_type().is_file() && is_rollout_file(entry.path()) {
                discovered.push((src, entry.path().to_path_buf()));
            }
        }
    }
    discovered.sort_by(|a, b| a.1.cmp(&b.1));

    // Preserve fork backfill key per UPSTREAM.md
    if !store.migration_done("codexArchiveBackfill_2026_10_fork") {
        store.mark_migration("codexArchiveBackfill_2026_10_fork");
    }

    for (source, path) in discovered {
        let key = path.to_string_lossy().to_string();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let inode = file_inode(&meta);
        let prev = store.get_codex_cursor(&key).cloned();
        let same_inode = prev
            .as_ref()
            .and_then(|p| p.get("inode"))
            .and_then(|v| v.as_u64())
            == Some(inode);
        let prev_offset = if same_inode {
            prev.as_ref()
                .and_then(|p| p.get("offset"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        } else {
            0
        };
        let compressed = is_compressed_rollout(&path);
        if same_inode && prev_offset == size && size > 0 {
            continue;
        }
        if !compressed && same_inode && prev_offset >= size {
            continue;
        }

        let start_offset = if !compressed && same_inode && prev_offset <= size {
            prev_offset
        } else {
            0
        };

        let mut last_total = if start_offset > 0 {
            prev.as_ref()
                .and_then(|p| p.get("lastTotal"))
                .and_then(CodexTokenCounters::from_cursor_last_total)
        } else {
            None
        };
        let mut current_model = prev
            .as_ref()
            .and_then(|p| p.get("lastModel"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| "gpt-5".to_string());
        let mut current_tier = prev
            .as_ref()
            .and_then(|p| p.get("lastServiceTier"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| "default".to_string());
        let mut session_id = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&key)
            .to_string();
        let mut cwd: Option<String> = None;
        let mut counted_session_bucket: HashSet<String> = HashSet::new();

        let use_dedup = start_offset == 0;
        let shard_day = crate::cursors::codex_shard_key(&key);
        let mut events_to_record: Vec<String> = Vec::new();
        let mut seen_local_events: HashSet<String> = HashSet::new();

        let mut process_line = |line: &str| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return;
            }
            let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                return;
            };
            let typ = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if typ == "session_meta" {
                if let Some(p) = obj.get("payload") {
                    if let Some(id) = p.get("id").and_then(|v| v.as_str()) {
                        session_id = id.to_string();
                    }
                    if let Some(c) = p.get("cwd").and_then(|v| v.as_str()) {
                        cwd = Some(c.to_string());
                    }
                }
                return;
            }
            if typ == "turn_context" {
                if let Some(p) = obj.get("payload") {
                    if let Some(m) = p.get("model").and_then(|v| v.as_str()) {
                        if !m.trim().is_empty() {
                            current_model = m.trim().to_string();
                        }
                    }
                    if let Some(t) = p.get("service_tier").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            current_tier = t.trim().to_string();
                        }
                    }
                    if cwd.is_none() {
                        if let Some(c) = p.get("cwd").and_then(|v| v.as_str()) {
                            cwd = Some(c.to_string());
                        }
                    }
                }
                return;
            }
            if typ != "event_msg" {
                return;
            }
            let Some(payload) = obj.get("payload") else {
                return;
            };
            if payload.get("type").and_then(|v| v.as_str()) != Some("token_count") {
                return;
            }
            let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) else {
                return;
            };
            let Some(hour_start) = to_utc_half_hour_start(ts) else {
                return;
            };
            let Some(info) = payload.get("info") else {
                return;
            };

            let delta_opt = if let Some(total_usage) = info.get("total_token_usage").and_then(CodexTokenCounters::from_value) {
                let d = if let Some(prev_tot) = &last_total {
                    total_usage.delta_from(prev_tot).unwrap_or_else(|| total_usage.clone())
                } else {
                    info.get("last_token_usage")
                        .and_then(CodexTokenCounters::from_value)
                        .unwrap_or_else(|| total_usage.clone())
                };
                last_total = Some(total_usage);
                Some(d)
            } else {
                info.get("last_token_usage").and_then(CodexTokenCounters::from_value)
            };

            let Some(delta) = delta_opt else {
                return;
            };
            if delta.total_tokens == 0 && delta.input_tokens == 0 && delta.output_tokens == 0 {
                return;
            }

            let ev_key = format!("{session_id}:{ts}");
            if !seen_local_events.insert(ev_key.clone()) {
                return;
            }
            if use_dedup && store.has_codex_event(&ev_key) {
                return;
            }
            events_to_record.push(ev_key);

            let is_long = delta.input_tokens + delta.cached_input_tokens > OPENAI_LONG_CONTEXT_INPUT_THRESHOLD;
            let is_priority = current_tier.eq_ignore_ascii_case("priority")
                || current_tier.eq_ignore_ascii_case("fast");
            let conv_add = if counted_session_bucket.insert(hour_start.clone()) {
                1
            } else {
                0
            };

            let mut bt = BucketTotals {
                input_tokens: delta.input_tokens,
                cached_input_tokens: delta.cached_input_tokens,
                cache_creation_input_tokens: delta.cache_creation_input_tokens,
                output_tokens: delta.output_tokens,
                reasoning_output_tokens: delta.reasoning_output_tokens,
                total_tokens: delta.total_tokens,
                billable_total_tokens: delta.total_tokens,
                conversation_count: conv_add,
                ..Default::default()
            };
            if is_long {
                bt.long_context_input_tokens = delta.input_tokens;
                bt.long_context_cached_input_tokens = delta.cached_input_tokens;
                bt.long_context_output_tokens = delta.output_tokens;
                bt.long_context_reasoning_output_tokens = delta.reasoning_output_tokens;
            }
            if is_priority {
                bt.priority_input_tokens = delta.input_tokens;
                bt.priority_cached_input_tokens = delta.cached_input_tokens;
                bt.priority_output_tokens = delta.output_tokens;
                bt.priority_reasoning_output_tokens = delta.reasoning_output_tokens;
                if is_long {
                    bt.priority_long_context_input_tokens = delta.input_tokens;
                    bt.priority_long_context_cached_input_tokens = delta.cached_input_tokens;
                    bt.priority_long_context_output_tokens = delta.output_tokens;
                    bt.priority_long_context_reasoning_output_tokens = delta.reasoning_output_tokens;
                }
            }

            acc.add_bucket(source, &current_model, &hour_start, &bt);
            if let Some(ref c) = cwd {
                if let Some((pk, pref)) = cached_project_for_cwd(c, machine_id, project_cache) {
                    acc.add_project_bucket(&pk, pref.as_deref(), source, &hour_start, &bt);
                }
            }
        };

        let mut end_offset = size;
        if compressed {
            if let Err(e) = stream_zstd_lines(&path, process_line) {
                result.skipped_files += 1;
                gaps.push(json!({
                    "file": key,
                    "reason": "zstd_decode_error",
                    "detail": e.to_string(),
                }));
                continue;
            }
        } else {
            let Ok(mut f) = File::open(&path) else {
                result.skipped_files += 1;
                continue;
            };
            f.seek(SeekFrom::Start(start_offset))?;
            let mut reader = BufReader::new(f);
            let mut pos = start_offset;
            let mut buf = Vec::new();
            loop {
                buf.clear();
                let n = reader.read_until(b'\n', &mut buf)?;
                if n == 0 {
                    break;
                }
                if !buf.ends_with(b"\n") {
                    // Defer incomplete trailing line until next write
                    break;
                }
                pos += n as u64;
                if let Ok(line) = std::str::from_utf8(&buf) {
                    process_line(line.trim_end_matches(['\r', '\n']));
                }
            }
            end_offset = pos;
        }

        for ev in events_to_record {
            store.record_codex_event(ev, &shard_day);
        }

        let mut cursor_obj = serde_json::Map::new();
        cursor_obj.insert("inode".to_string(), json!(inode));
        cursor_obj.insert("offset".to_string(), json!(end_offset));
        if let Some(lt) = &last_total {
            cursor_obj.insert("lastTotal".to_string(), lt.to_json());
        }
        cursor_obj.insert("lastModel".to_string(), json!(current_model));
        cursor_obj.insert("lastServiceTier".to_string(), json!(current_tier));
        cursor_obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        store.set_codex_cursor(&key, Value::Object(cursor_obj));
        result.files_processed += 1;
    }

    if !gaps.is_empty() {
        let _ = atomic_write_bytes(
            &tracker_dir.join("codex-collection-gaps.json"),
            serde_json::to_string_pretty(&json!({
                "updatedAt": Utc::now().to_rfc3339(),
                "gaps": gaps,
            }))?
            .as_bytes(),
        );
    }

    Ok(result)
}
