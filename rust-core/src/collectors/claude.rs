use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::to_utc_half_hour_start;
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Default)]
pub struct ClaudeCollectResult {
    pub files_processed: usize,
}

fn claude_dedup_keys(obj: &Value) -> Vec<String> {
    let Some(msg_id) = obj
        .get("message")
        .and_then(|m| m.get("id"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    else {
        return Vec::new();
    };
    let req_id = obj
        .get("requestId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty());
    match req_id {
        Some(r) => vec![format!("{msg_id}:{r}"), msg_id.to_string()],
        None => vec![msg_id.to_string()],
    }
}

fn discover_claude_files(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut out = Vec::new();
    let cfg_dir = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));
    let projects_dir = cfg_dir.join("projects");
    if projects_dir.is_dir() {
        for ent in WalkDir::new(&projects_dir).follow_links(true).into_iter().flatten() {
            if ent.file_type().is_file()
                && ent.path().extension().and_then(|e| e.to_str()) == Some("jsonl")
            {
                out.push(("claude", ent.path().to_path_buf()));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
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

pub fn collect_claude(
    home: &Path,
    _tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<ClaudeCollectResult> {
    let mut result = ClaudeCollectResult::default();
    let files = discover_claude_files(home);
    if files.is_empty() {
        return Ok(result);
    }

    let mut seen_hashes: HashSet<String> = store
        .core
        .get("claudeHashes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    // Index bare msgIds from msgId:reqId pairs (#1167)
    let extras: Vec<String> = seen_hashes
        .iter()
        .filter_map(|h| h.split_once(':').map(|(bare, _)| bare.to_string()))
        .collect();
    for b in extras {
        seen_hashes.insert(b);
    }

    let mut ordered_hashes: Vec<String> = store
        .core
        .get("claudeHashes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    for (source, path) in files {
        let key = path.to_string_lossy().to_string();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let inode = file_inode(&meta);
        let prev = store.get_file_cursor(&key).cloned();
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
        if same_inode && prev_offset >= size {
            continue;
        }
        let start_offset = if same_inode && prev_offset <= size {
            prev_offset
        } else {
            0
        };

        let Ok(mut f) = File::open(&path) else {
            continue;
        };
        f.seek(SeekFrom::Start(start_offset))?;
        let mut reader = BufReader::new(f);
        let mut pos = start_offset;
        let mut buf = Vec::new();
        let mut cwd: Option<String> = prev
            .as_ref()
            .and_then(|p| p.get("claudeCwd"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let mut counted_buckets: HashSet<String> = HashSet::new();

        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            if !buf.ends_with(b"\n") {
                break;
            }
            pos += n as u64;
            let Ok(line) = std::str::from_utf8(&buf) else {
                continue;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(obj) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };

            if cwd.is_none() {
                if let Some(c) = obj.get("cwd").and_then(|v| v.as_str()) {
                    if !c.is_empty() {
                        cwd = Some(c.to_string());
                    }
                }
            }

            let typ = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if typ == "user" {
                if let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) {
                    if let Some(hs) = to_utc_half_hour_start(ts) {
                        if let Some(uuid) = obj.get("uuid").and_then(|v| v.as_str()) {
                            let u_key = format!("u:{uuid}");
                            if seen_hashes.insert(u_key.clone()) {
                                ordered_hashes.push(u_key);
                                if counted_buckets.insert(hs.clone()) {
                                    let bt = BucketTotals {
                                        conversation_count: 1,
                                        ..Default::default()
                                    };
                                    acc.add_bucket(source, "claude-unknown", &hs, &bt);
                                }
                            }
                        }
                    }
                }
                continue;
            }

            let Some(msg) = obj.get("message") else {
                continue;
            };
            let Some(usage) = msg.get("usage") else {
                continue;
            };
            let Some(ts) = obj.get("timestamp").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(hs) = to_utc_half_hour_start(ts) else {
                continue;
            };

            let dedup_keys = claude_dedup_keys(&obj);
            if !dedup_keys.is_empty() && dedup_keys.iter().any(|k| seen_hashes.contains(k)) {
                continue;
            }
            for dk in dedup_keys {
                if seen_hashes.insert(dk.clone()) {
                    ordered_hashes.push(dk);
                }
            }

            let model = msg
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "<synthetic>")
                .unwrap_or("claude-sonnet-4-5");

            let inp = usage.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let out = usage.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let cw = usage
                .get("cache_creation_input_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let cr = usage
                .get("cache_read_input_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let reas = usage
                .get("output_tokens_details")
                .and_then(|d| d.get("thinking_tokens").or_else(|| d.get("reasoning_tokens")))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .min(out);
            let total = inp + out + cw + cr;
            if total == 0 {
                continue;
            }

            let conv_add = if counted_buckets.insert(hs.clone()) {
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
            acc.add_bucket(source, model, &hs, &bt);
            if let Some(ref c) = cwd {
                if let Some((pk, pref)) = cached_project_for_cwd(c, machine_id, project_cache) {
                    acc.add_project_bucket(&pk, pref.as_deref(), source, &hs, &bt);
                }
            }
        }

        store.set_file_cursor(
            &key,
            json!({
                "inode": inode,
                "offset": pos,
                "claudeCwd": cwd,
                "claudeForkIndexed": true,
                "claudeSdkRecoveryDone": true,
                "updatedAt": Utc::now().to_rfc3339(),
            }),
        );
        result.files_processed += 1;
    }

    if ordered_hashes.len() > 100_000 {
        let start = ordered_hashes.len() - 100_000;
        ordered_hashes = ordered_hashes[start..].to_vec();
    }
    store
        .core
        .insert("claudeHashes".to_string(), json!(ordered_hashes));

    Ok(result)
}
