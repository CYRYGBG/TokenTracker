use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::{ms_to_utc_half_hour_start, to_utc_half_hour_start};
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Clone, Copy)]
struct PiVariantSpec {
    state_key: &'static str,
    family: &'static str,
    separate_reasoning: bool,
    dir_names: &'static [&'static str],
    env_var: Option<&'static str>,
}

const PI_VARIANTS: &[PiVariantSpec] = &[
    PiVariantSpec {
        state_key: "pi",
        family: "pi",
        separate_reasoning: true,
        dir_names: &[".pi/agent/sessions", ".pi/sessions"],
        env_var: Some("PI_CODING_AGENT_DIR"),
    },
    PiVariantSpec {
        state_key: "freePi",
        family: "freepi",
        separate_reasoning: false,
        dir_names: &[".freepi/agent/sessions", ".freepi/sessions"],
        env_var: Some("FREEPI_AGENT_DIR"),
    },
    PiVariantSpec {
        state_key: "omp",
        family: "omp",
        separate_reasoning: true,
        dir_names: &[".omp/agent/sessions", ".omp/sessions"],
        env_var: Some("OMP_AGENT_DIR"),
    },
    PiVariantSpec {
        state_key: "omo",
        family: "omo",
        separate_reasoning: true,
        dir_names: &[".omo/agent/sessions", ".omo/sessions"],
        env_var: Some("OMO_AGENT_DIR"),
    },
    PiVariantSpec {
        state_key: "deepai-code",
        family: "deepai-code",
        separate_reasoning: true,
        dir_names: &[".deepai/sessions"],
        env_var: None,
    },
    PiVariantSpec {
        state_key: "prime-agent",
        family: "prime-agent",
        separate_reasoning: true,
        dir_names: &[".prime-agent/sessions"],
        env_var: None,
    },
    PiVariantSpec {
        state_key: "minimax-code",
        family: "minimax-code",
        separate_reasoning: true,
        dir_names: &[".minimax/sessions"],
        env_var: None,
    },
];

pub fn pi_source_for_provider(family: &str, provider: Option<&str>) -> String {
    let Some(p) = provider.map(str::trim).filter(|s| !s.is_empty()) else {
        return family.to_string();
    };
    let clean: String = p
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = clean.trim_matches('-');
    if trimmed.is_empty() || trimmed == family {
        family.to_string()
    } else {
        format!("{family}-{trimmed}")
    }
}

/// Upstream #1384: side-usage outside `type == "message"` (`compaction`,
/// `branch_summary`, and non-subagent `usage` entries).
pub fn read_pi_side_usage(entry: &Value) -> Option<(Option<String>, Option<String>, &Value)> {
    let t = entry.get("type").and_then(|v| v.as_str())?;
    if t == "compaction" || t == "branch_summary" {
        let u = entry.get("usage").filter(|v| v.is_object())?;
        return Some((None, None, u));
    }
    if t == "usage" && entry.get("kind").and_then(|v| v.as_str()) != Some("subagent") {
        let u = entry.get("usage").filter(|v| v.is_object())?;
        let prov = entry
            .get("provider")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let mdl = entry
            .get("model")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        return Some((prov, mdl, u));
    }
    None
}

/// Upstream #1384: tracked route (`provider`, `model`) across `model_change` or assistant turns.
pub fn pi_route_from_entry(entry: &Value) -> Option<(Option<String>, String)> {
    let t = entry.get("type").and_then(|v| v.as_str())?;
    if t == "model_change" {
        let mdl = entry
            .get("modelId")
            .or_else(|| entry.get("model"))
            .and_then(|v| v.as_str())?
            .trim();
        if mdl.is_empty() {
            return None;
        }
        let prov = entry
            .get("provider")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string());
        return Some((prov, mdl.to_string()));
    }
    if t == "message" {
        let msg = entry.get("message")?;
        if msg.get("role").and_then(|v| v.as_str()) == Some("assistant") {
            let mdl = msg.get("model").and_then(|v| v.as_str())?.trim();
            if !mdl.is_empty() {
                let prov = msg
                    .get("provider")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string());
                return Some((prov, mdl.to_string()));
            }
        }
    }
    None
}

pub fn pi_usage_to_totals(usage: &Value, separate_reasoning: bool, is_side: bool) -> Option<BucketTotals> {
    let obj = usage.as_object()?;
    let u = |k: &str| obj.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let input = u("input");
    let output = u("output");
    let cache_read = u("cacheRead");
    let cache_write = u("cacheWrite");
    let reasoning = u("reasoningTokens");
    if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 && reasoning == 0 {
        return None;
    }
    let reported_total = u("totalTokens");
    let total = if reported_total > 0 {
        reported_total
    } else {
        input
            + output
            + cache_read
            + cache_write
            + if separate_reasoning { reasoning } else { 0 }
    };
    Some(BucketTotals {
        input_tokens: input,
        cached_input_tokens: cache_read,
        cache_creation_input_tokens: cache_write,
        output_tokens: output,
        reasoning_output_tokens: reasoning,
        total_tokens: total,
        billable_total_tokens: total,
        conversation_count: if is_side { 0 } else { 1 },
        ..Default::default()
    })
}

fn pi_timestamp_ms(entry: &Value, message: Option<&Value>) -> Option<i64> {
    let candidates = [
        message.and_then(|m| m.get("timestamp")),
        entry.get("timestamp"),
    ];
    for cand in candidates.into_iter().flatten() {
        if let Some(n) = cand.as_i64() {
            if n > 0 {
                return Some(if n < 10_000_000_000 { n * 1000 } else { n });
            }
        }
        if let Some(f) = cand.as_f64() {
            if f.is_finite() && f > 0.0 {
                let n = f as i64;
                return Some(if n < 10_000_000_000 { n * 1000 } else { n });
            }
        }
        if let Some(s) = cand.as_str() {
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s.trim()) {
                return Some(dt.timestamp_millis());
            }
        }
    }
    None
}

fn discover_variant_files(home: &Path, spec: &PiVariantSpec) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(env_name) = spec.env_var {
        if let Ok(val) = std::env::var(env_name) {
            if !val.trim().is_empty() {
                roots.push(PathBuf::from(val.trim()).join("sessions"));
            }
        }
    }
    for rel in spec.dir_names {
        roots.push(home.join(rel));
    }
    let mut out = Vec::new();
    let mut seen_paths = HashSet::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&root).into_iter().flatten() {
            if entry.file_type().is_file() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    let s = p.to_string_lossy().to_string();
                    if seen_paths.insert(s) {
                        out.push(p.to_path_buf());
                    }
                }
            }
        }
    }
    out.sort();
    out
}

pub fn collect_pi(
    home: &Path,
    _tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<usize> {
    let mut total_processed = 0usize;

    for spec in PI_VARIANTS {
        let files = discover_variant_files(home, spec);
        if files.is_empty() {
            continue;
        }

        let state_val = store
            .core
            .entry(spec.state_key.to_string())
            .or_insert_with(|| json!({ "seenIds": [], "fileOffsets": {} }));
        let mut seen_ids: Vec<String> = state_val
            .get("seenIds")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut seen_set: HashSet<String> = seen_ids.iter().cloned().collect();
        let mut file_offsets: HashMap<String, Value> = state_val
            .get("fileOffsets")
            .and_then(|v| v.as_object())
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();

        for file_path in files {
            let Ok(meta) = fs::metadata(&file_path) else {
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
            let ino = {
                use std::os::unix::fs::MetadataExt;
                meta.ino()
            };
            #[cfg(not(unix))]
            let ino = 0u64;

            let key = file_path.to_string_lossy().to_string();
            let prev = file_offsets.get(&key);
            let prev_size = prev
                .and_then(|p| p.get("size"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let prev_ino = prev.and_then(|p| p.get("ino")).and_then(|v| v.as_u64());
            let inode_changed = prev_ino.map(|pi| pi != ino).unwrap_or(false);
            let start_offset = if size < prev_size || inode_changed {
                0
            } else {
                prev_size
            };
            if size <= start_offset {
                continue;
            }

            let Ok(mut f) = File::open(&file_path) else {
                continue;
            };

            // Determine cwd from header & pre-offset route (#1384)
            let mut cwd: Option<String> = None;
            let mut route: Option<(Option<String>, String)> = None;
            {
                let mut head_reader = BufReader::new(&mut f);
                let mut scanned_head = 0u64;
                let mut buf = Vec::new();
                while scanned_head < start_offset.max(65536).min(size) {
                    buf.clear();
                    let Ok(n) = head_reader.read_until(b'\n', &mut buf) else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    scanned_head += n as u64;
                    if let Ok(line) = std::str::from_utf8(&buf) {
                        if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                            if cwd.is_none() {
                                cwd = v
                                    .get("cwd")
                                    .and_then(|x| x.as_str())
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty());
                            }
                            if scanned_head <= start_offset {
                                if let Some(r) = pi_route_from_entry(&v) {
                                    route = Some(r);
                                }
                            }
                        }
                    }
                    if start_offset == 0 && cwd.is_some() {
                        break;
                    }
                }
            }

            if f.seek(SeekFrom::Start(start_offset)).is_err() {
                continue;
            }
            let mut reader = BufReader::with_capacity(64 * 1024, f);
            let mut pos = start_offset;
            let mut end_offset = start_offset;
            let mut buf = Vec::new();
            let proj_meta = cwd
                .as_deref()
                .and_then(|c| cached_project_for_cwd(c, machine_id, project_cache));

            loop {
                buf.clear();
                let Ok(n) = reader.read_until(b'\n', &mut buf) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                pos += n as u64;
                let terminated = buf.ends_with(b"\n");
                if terminated {
                    end_offset = pos;
                }
                let Ok(line_str) = std::str::from_utf8(&buf) else {
                    continue;
                };
                let trimmed = line_str.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if cwd.is_none() {
                    cwd = entry
                        .get("cwd")
                        .and_then(|x| x.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if let Some(r) = pi_route_from_entry(&entry) {
                    route = Some(r);
                }

                let Some(id) = entry
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                if seen_set.contains(&id) {
                    continue;
                }

                let (is_side, prov_opt, mdl_opt, usage_val, msg_ref) =
                    if let Some((sp, sm, su)) = read_pi_side_usage(&entry) {
                        (true, sp, sm, Some(su), None)
                    } else if entry.get("type").and_then(|v| v.as_str()) == Some("message") {
                        let msg = entry.get("message");
                        let is_asst = msg
                            .and_then(|m| m.get("role"))
                            .and_then(|r| r.as_str())
                            == Some("assistant");
                        if !is_asst {
                            continue;
                        }
                        let m_ref = msg;
                        let u_ref = m_ref.and_then(|m| m.get("usage"));
                        let p = m_ref
                            .and_then(|m| m.get("provider"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let md = m_ref
                            .and_then(|m| m.get("model"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        (false, p, md, u_ref, m_ref)
                    } else {
                        continue;
                    };

                let Some(u) = usage_val else {
                    continue;
                };
                let Some(delta) = pi_usage_to_totals(u, spec.separate_reasoning, is_side) else {
                    continue;
                };

                let mut eff_prov = prov_opt;
                let mut eff_mdl = mdl_opt.filter(|s| !s.trim().is_empty());
                if is_side && eff_mdl.is_none() {
                    if let Some((ref rp, ref rm)) = route {
                        eff_prov = rp.clone().or(eff_prov);
                        eff_mdl = Some(rm.clone());
                    }
                }
                let model = eff_mdl.unwrap_or_else(|| "pi-unknown".to_string());
                let source = pi_source_for_provider(spec.family, eff_prov.as_deref());

                let bstart = pi_timestamp_ms(&entry, msg_ref)
                    .and_then(ms_to_utc_half_hour_start)
                    .or_else(|| {
                        entry
                            .get("timestamp")
                            .and_then(|v| v.as_str())
                            .and_then(to_utc_half_hour_start)
                    });
                let Some(bs) = bstart else {
                    continue;
                };

                seen_set.insert(id.clone());
                seen_ids.push(id);
                acc.add_bucket(&source, &model, &bs, &delta);
                if let Some((ref pk, ref pref)) = proj_meta {
                    acc.add_project_bucket(pk, pref.as_deref(), &source, &bs, &delta);
                }
            }

            file_offsets.insert(
                key,
                json!({
                    "size": end_offset,
                    "mtimeMs": mtime_ms,
                    "ino": ino,
                }),
            );
            total_processed += 1;
        }

        if seen_ids.len() > 10_000 {
            let keep = seen_ids.split_off(seen_ids.len() - 10_000);
            seen_ids = keep;
        }

        if let Some(obj) = store.core.get_mut(spec.state_key).and_then(|v| v.as_object_mut()) {
            obj.insert("seenIds".to_string(), json!(seen_ids));
            obj.insert(
                "fileOffsets".to_string(),
                Value::Object(file_offsets.into_iter().collect()),
            );
            obj.insert("updatedAt".to_string(), json!(Utc::now().to_rfc3339()));
        }
    }

    Ok(total_processed)
}
