use crate::collectors::dsh::{dsh_usage_to_totals, normalize_dsh_model_name, stream_dsh_lines};
use crate::collectors::pi::{pi_route_from_entry, pi_usage_to_totals, read_pi_side_usage};
use crate::fs_util::atomic_write_bytes;
use crate::journal;
use crate::pricing::{compute_row_cost, fork_price_fixes, global_pricing};
use crate::queue::canonicalize_project_ref;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use walkdir::WalkDir;

const SESSION_ROW_VERSION: u32 = 33;
const ACTIVE_GAP_MS: i64 = 30 * 60 * 1000;

fn sha256_short(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(&h.finalize()[..12])
}

fn stat_key(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    Some(format!("{size}:{mtime}"))
}

fn parse_ts_ms(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        return Some(if n < 10_000_000_000 { n * 1000 } else { n });
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f > 0.0 {
            let n = f as i64;
            return Some(if n < 10_000_000_000 { n * 1000 } else { n });
        }
    }
    if let Some(s) = v.as_str() {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s.trim()) {
            return Some(dt.timestamp_millis());
        }
    }
    None
}

#[derive(Clone, Default)]
struct TokenSums {
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_creation_input_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
    total_tokens: u64,
    usage_events: u64,
}

impl TokenSums {
    fn add(
        &mut self,
        inp: u64,
        cached: u64,
        cw: u64,
        out: u64,
        reas: u64,
        tot: u64,
    ) {
        self.input_tokens = self.input_tokens.saturating_add(inp);
        self.cached_input_tokens = self.cached_input_tokens.saturating_add(cached);
        self.cache_creation_input_tokens = self.cache_creation_input_tokens.saturating_add(cw);
        self.output_tokens = self.output_tokens.saturating_add(out);
        self.reasoning_output_tokens = self.reasoning_output_tokens.saturating_add(reas);
        self.total_tokens = self.total_tokens.saturating_add(tot);
        self.usage_events += 1;
    }
}

fn active_duration_ms(timestamps: &[i64]) -> u64 {
    if timestamps.is_empty() {
        return 0;
    }
    let mut sorted = timestamps.to_vec();
    sorted.sort_unstable();
    let mut total = 0i64;
    for w in sorted.windows(2) {
        let gap = w[1] - w[0];
        if gap > 0 && gap <= ACTIVE_GAP_MS {
            total += gap;
        }
    }
    total.max(0) as u64
}

fn build_session_row(
    session_hash: String,
    session_id: Option<String>,
    parent_session_id: Option<String>,
    title: Option<String>,
    source: &str,
    project_ref: Option<String>,
    machine_id: &str,
    by_model: &BTreeMap<String, TokenSums>,
    turns: u64,
    timestamps: &[i64],
) -> Option<Value> {
    if by_model.is_empty() || timestamps.is_empty() {
        return None;
    }
    let started_ms = *timestamps.iter().min().unwrap();
    let ended_ms = *timestamps.iter().max().unwrap();
    let started_at = chrono::DateTime::<Utc>::from_timestamp_millis(started_ms)?.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let ended_at = chrono::DateTime::<Utc>::from_timestamp_millis(ended_ms)?.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let mut total_in = 0u64;
    let mut total_cached = 0u64;
    let mut total_cw = 0u64;
    let mut total_out = 0u64;
    let mut total_reas = 0u64;
    let mut total_tok = 0u64;
    let mut total_cost = 0.0f64;
    let mut dominant_model = String::new();
    let mut max_model_tok = 0u64;
    let mut model_usage = Vec::new();
    let mut model_names = Vec::new();

    for (mdl, sums) in by_model {
        model_names.push(mdl.as_str());
        if sums.total_tokens >= max_model_tok {
            max_model_tok = sums.total_tokens;
            dominant_model = mdl.clone();
        }
        total_in += sums.input_tokens;
        total_cached += sums.cached_input_tokens;
        total_cw += sums.cache_creation_input_tokens;
        total_out += sums.output_tokens;
        total_reas += sums.reasoning_output_tokens;
        total_tok += sums.total_tokens;

        let cost_row = json!({
            "source": source,
            "model": mdl,
            "hour_start": &started_at,
            "input_tokens": sums.input_tokens,
            "cached_input_tokens": sums.cached_input_tokens,
            "cache_creation_input_tokens": sums.cache_creation_input_tokens,
            "output_tokens": sums.output_tokens,
            "reasoning_output_tokens": sums.reasoning_output_tokens,
            "total_tokens": sums.total_tokens,
        });
        let cost = compute_row_cost(&cost_row);
        total_cost += cost;
        let pinfo = global_pricing()
            .write()
            .unwrap()
            .get_model_pricing_info(mdl, Some(source), Some(&started_at));
        model_usage.push(json!({
            "model": mdl,
            "input_tokens": sums.input_tokens,
            "cached_input_tokens": sums.cached_input_tokens,
            "cache_creation_input_tokens": sums.cache_creation_input_tokens,
            "output_tokens": sums.output_tokens,
            "reasoning_output_tokens": sums.reasoning_output_tokens,
            "total_tokens": sums.total_tokens,
            "usage_events": sums.usage_events,
            "cost_usd": cost,
            "pricing": pinfo,
        }));
    }

    if total_tok == 0 {
        return None;
    }

    let proj_key = project_ref
        .as_deref()
        .map(|p| {
            Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
                .to_string()
        })
        .unwrap_or_else(|| "Unknown".to_string());
    let fork_project_key = project_ref
        .as_deref()
        .and_then(canonicalize_project_ref)
        .unwrap_or_else(|| format!("local:{}:unknown", sha256_short(machine_id)));

    let mut price_fix_set: Vec<&'static str> = Vec::new();
    for m in &model_names {
        for id in fork_price_fixes::correction_ids(m) {
            if !price_fix_set.contains(&id) {
                price_fix_set.push(id);
            }
        }
    }
    let price_fix_ids = price_fix_set;
    let sig_obj = json!({
        "price_fixes": if price_fix_ids.is_empty() { Value::Null } else { json!(price_fix_ids) },
        "tokens": {
            "input_tokens": total_in,
            "cached_input_tokens": total_cached,
            "cache_creation_input_tokens": total_cw,
            "output_tokens": total_out,
            "reasoning_output_tokens": total_reas,
            "total_tokens": total_tok,
        },
        "total": total_tok,
        "model": dominant_model,
        "start": started_at,
        "end": ended_at,
    });
    let signature = serde_json::to_string(&sig_obj).unwrap_or_default();
    let dur = active_duration_ms(timestamps);

    Some(json!({
        "version": SESSION_ROW_VERSION,
        "session_hash": session_hash,
        "session_id": session_id,
        "parent_session_id": parent_session_id,
        "title": title,
        "source": source,
        "project_key": proj_key,
        "project_ref": project_ref,
        "model": dominant_model,
        "model_usage": model_usage,
        "started_at": started_at,
        "ended_at": ended_at,
        "active_ms": dur,
        "duration_ms": dur,
        "turns": turns.max(1),
        "tokens": {
            "input_tokens": total_in,
            "cached_input_tokens": total_cached,
            "cache_creation_input_tokens": total_cw,
            "output_tokens": total_out,
            "reasoning_output_tokens": total_reas,
            "total_tokens": total_tok,
        },
        "total_tokens": total_tok,
        "cost_usd": total_cost,
        "fork_frozen_cost_usd": total_cost,
        "fork_project_key": fork_project_key,
        "fork_usage_revision": signature,
        "provenance": {
            "source": "local-session-log",
            "confidence": "observed",
            "content_retained": false,
        },
    }))
}

fn scan_codex_session(path: &Path, machine_id: &str) -> Option<Value> {
    let mut by_model: BTreeMap<String, TokenSums> = BTreeMap::new();
    let mut timestamps = Vec::new();
    let mut session_id: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut current_model = "gpt-5".to_string();
    let mut prev_total: Option<(u64, u64, u64, u64, u64, u64)> = None;
    let mut turns = 0u64;

    let mut process = |line: &str| {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        if let Some(ts) = v.get("timestamp").and_then(parse_ts_ms) {
            timestamps.push(ts);
        }
        let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let payload = v.get("payload");
        if t == "session_meta" {
            if session_id.is_none() {
                session_id = payload
                    .and_then(|p| p.get("id").or_else(|| p.get("session_id")))
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
            if cwd.is_none() {
                cwd = payload
                    .and_then(|p| p.get("cwd"))
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
        } else if t == "turn_context" {
            if let Some(m) = payload
                .and_then(|p| p.get("model"))
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
            {
                current_model = m.to_string();
            }
        } else if t == "event_msg" {
            let p = payload.unwrap_or(&Value::Null);
            if p.get("type").and_then(|x| x.as_str()) == Some("token_count") {
                turns += 1;
                if let Some(info) = p.get("info").and_then(|i| i.as_object()) {
                    if let Some(tu) = info.get("total_token_usage").and_then(|u| u.as_object()) {
                        let u = |k: &str| tu.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                        let raw_in = u("input_tokens");
                        let cached = u("cached_input_tokens");
                        let cw = u("cache_creation_input_tokens").max(u("cache_write_input_tokens"));
                        let out = u("output_tokens");
                        let reas = u("reasoning_output_tokens").min(out);
                        let nc_in = raw_in.saturating_sub(cached);
                        let tot = u("total_tokens").max(nc_in + cached + cw + out);
                        let cur = (nc_in, cached, cw, out, reas, tot);
                        let delta = if let Some(prev) = prev_total {
                            if cur.5 >= prev.5 && cur.0 >= prev.0 && cur.3 >= prev.3 {
                                (
                                    cur.0 - prev.0,
                                    cur.1.saturating_sub(prev.1),
                                    cur.2.saturating_sub(prev.2),
                                    cur.3 - prev.3,
                                    cur.4.saturating_sub(prev.4),
                                    cur.0 - prev.0
                                        + cur.1.saturating_sub(prev.1)
                                        + cur.2.saturating_sub(prev.2)
                                        + (cur.3 - prev.3),
                                )
                            } else {
                                cur
                            }
                        } else {
                            cur
                        };
                        prev_total = Some(cur);
                        if delta.5 > 0 {
                            by_model.entry(current_model.clone()).or_default().add(
                                delta.0, delta.1, delta.2, delta.3, delta.4, delta.5,
                            );
                        }
                    }
                }
            }
        }
    };

    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name.ends_with(".zst") || name.ends_with(".zstd") {
        let _ = crate::collectors::codex::stream_zstd_lines(path, process);
    } else if let Ok(f) = File::open(path) {
        let mut r = BufReader::with_capacity(64 * 1024, f);
        let mut buf = String::new();
        while r.read_line(&mut buf).unwrap_or(0) > 0 {
            process(&buf);
            buf.clear();
        }
    }

    let hash = sha256_short(&format!("codex:{}", path.display()));
    build_session_row(
        hash,
        session_id,
        None,
        None,
        "codex",
        cwd,
        machine_id,
        &by_model,
        turns,
        &timestamps,
    )
}

fn scan_pi_session(path: &Path, source: &str, machine_id: &str) -> Option<Value> {
    let Ok(f) = File::open(path) else {
        return None;
    };
    let mut reader = BufReader::new(f);
    let mut by_model: BTreeMap<String, TokenSums> = BTreeMap::new();
    let mut timestamps = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut session_id: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut turns = 0u64;
    let mut route: Option<(Option<String>, String)> = None;
    let mut buf = String::new();

    while reader.read_line(&mut buf).unwrap_or(0) > 0 {
        if let Ok(entry) = serde_json::from_str::<Value>(buf.trim()) {
            if session_id.is_none() {
                session_id = entry
                    .get("sessionId")
                    .or_else(|| entry.get("id"))
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
            if cwd.is_none() {
                cwd = entry
                    .get("cwd")
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
            if let Some(r) = pi_route_from_entry(&entry) {
                route = Some(r);
            }
            if let Some(id) = entry.get("id").and_then(|x| x.as_str()) {
                if !seen_ids.insert(id.to_string()) {
                    buf.clear();
                    continue;
                }
            }
            if let Some((_sp, sm, su)) = read_pi_side_usage(&entry) {
                if let Some(dt) = pi_usage_to_totals(su, source != "freepi", true) {
                    let mdl = sm
                        .or_else(|| route.as_ref().map(|r| r.1.clone()))
                        .unwrap_or_else(|| "pi-unknown".to_string());
                    by_model.entry(mdl).or_default().add(
                        dt.input_tokens,
                        dt.cached_input_tokens,
                        dt.cache_creation_input_tokens,
                        dt.output_tokens,
                        dt.reasoning_output_tokens,
                        dt.total_tokens,
                    );
                }
            } else if entry.get("type").and_then(|x| x.as_str()) == Some("message") {
                if let Some(msg) = entry.get("message") {
                    if let Some(ts) = msg
                        .get("timestamp")
                        .or_else(|| entry.get("timestamp"))
                        .and_then(parse_ts_ms)
                    {
                        timestamps.push(ts);
                    }
                    if msg.get("role").and_then(|x| x.as_str()) == Some("assistant") {
                        turns += 1;
                        if let Some(u) = msg.get("usage") {
                            if let Some(dt) = pi_usage_to_totals(u, source != "freepi", false) {
                                let mdl = msg
                                    .get("model")
                                    .and_then(|x| x.as_str())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("pi-unknown")
                                    .to_string();
                                by_model.entry(mdl).or_default().add(
                                    dt.input_tokens,
                                    dt.cached_input_tokens,
                                    dt.cache_creation_input_tokens,
                                    dt.output_tokens,
                                    dt.reasoning_output_tokens,
                                    dt.total_tokens,
                                );
                            }
                        }
                    }
                }
            }
        }
        buf.clear();
    }

    let hash = sha256_short(&format!("{source}:{}", path.display()));
    build_session_row(
        hash,
        session_id,
        None,
        None,
        source,
        cwd,
        machine_id,
        &by_model,
        turns,
        &timestamps,
    )
}

fn scan_dsh_session(path: &Path, machine_id: &str) -> Option<Value> {
    let mut by_model: BTreeMap<String, TokenSums> = BTreeMap::new();
    let mut timestamps = Vec::new();
    let mut seen_msgs = HashSet::new();
    let mut session_id: Option<String> = None;
    let mut header_model: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut turns = 0u64;

    let _ = stream_dsh_lines(path, |line| {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        let t = v.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let data = v.get("data");
        if t == "session" || t == "session/start" {
            if session_id.is_none() {
                session_id = v
                    .get("id")
                    .or_else(|| data.and_then(|d| d.get("id")))
                    .and_then(|x| x.as_str())
                    .map(|s| s.trim_start_matches("session-").to_string());
            }
            if cwd.is_none() {
                cwd = v
                    .get("cwd")
                    .or_else(|| data.and_then(|d| d.get("cwd")))
                    .and_then(|x| x.as_str())
                    .map(str::to_string);
            }
        } else if t == "request/header" {
            if let Some(m) = data
                .and_then(|d| d.get("header"))
                .and_then(|h| h.get("config"))
                .and_then(|c| c.get("model"))
                .and_then(|x| x.as_str())
            {
                header_model = normalize_dsh_model_name(Some(m));
            }
        } else if t == "assistant/message" || t == "message/assistant" {
            turns += 1;
            if let Some(tm) = v
                .get("time")
                .or_else(|| v.get("timestamp"))
                .or_else(|| data.and_then(|d| d.get("time").or_else(|| d.get("timestamp"))))
                .and_then(parse_ts_ms)
            {
                timestamps.push(tm);
            }
            if let Some(mid) = data
                .and_then(|d| d.get("message"))
                .and_then(|m| m.get("id"))
                .and_then(|x| x.as_str())
            {
                if !seen_msgs.insert(mid.to_string()) {
                    return;
                }
            }
            if let Some(dt) = data
                .and_then(|d| d.get("usage"))
                .or_else(|| v.get("usage"))
                .and_then(dsh_usage_to_totals)
            {
                let mdl = data
                    .and_then(|d| d.get("message"))
                    .and_then(|m| m.get("source"))
                    .and_then(|s| s.get("model"))
                    .and_then(|x| x.as_str())
                    .and_then(|m| normalize_dsh_model_name(Some(m)))
                    .or_else(|| header_model.clone())
                    .unwrap_or_else(|| "deepseek-chat".to_string());
                by_model.entry(mdl).or_default().add(
                    dt.input_tokens,
                    dt.cached_input_tokens,
                    dt.cache_creation_input_tokens,
                    dt.output_tokens,
                    dt.reasoning_output_tokens,
                    dt.total_tokens,
                );
            }
        }
    });

    let hash = sha256_short(&format!("dsh:{}", path.display()));
    build_session_row(
        hash,
        session_id,
        None,
        None,
        "dsh",
        cwd,
        machine_id,
        &by_model,
        turns,
        &timestamps,
    )
}

fn scan_zcode_sessions(home: &Path, tracker_dir: &Path, machine_id: &str) -> Vec<Value> {
    let db_path = home.join(".zcode/cli/db/db.sqlite");
    if !db_path.is_file() {
        return Vec::new();
    }
    let Ok(conn) = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };
    let mut imported = HashSet::new();
    if let Ok(bytes) = fs::read(tracker_dir.join("session-sync/registry.json")) {
        if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
            if let Some(m) = val.get("imported").and_then(|v| v.as_object()) {
                for entry in m.values() {
                    if entry.get("agent").and_then(|v| v.as_str()) == Some("zcode") {
                        if let Some(sid) = entry.get("sessionId").and_then(|v| v.as_str()) {
                            imported.insert(sid.to_string());
                        }
                    }
                }
            }
        }
    }

    let Ok(mut stmt) = conn.prepare(
        "SELECT mu.session_id, mu.model, mu.input_tokens, mu.output_tokens, \
         mu.cache_read_tokens, mu.cache_creation_tokens, mu.reasoning_tokens, \
         mu.created_at, s.cwd, s.title \
         FROM model_usage mu LEFT JOIN sessions s ON s.id = mu.session_id \
         ORDER BY mu.created_at ASC",
    ) else {
        return Vec::new();
    };

    #[derive(Default)]
    struct Acc {
        by_model: BTreeMap<String, TokenSums>,
        timestamps: Vec<i64>,
        cwd: Option<String>,
        title: Option<String>,
        turns: u64,
    }
    let mut grouped: BTreeMap<String, Acc> = BTreeMap::new();
    if let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<i64>>(6)?,
            r.get::<_, Option<i64>>(7)?,
            r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<String>>(9)?,
        ))
    }) {
        for (sid, mdl, inp, out, cr, cw, reas, ts_raw, cwd, title) in rows.flatten() {
            if imported.contains(&sid) {
                continue;
            }
            let raw_in = inp.unwrap_or(0).max(0) as u64;
            let cache_r = cr.unwrap_or(0).max(0) as u64;
            let cache_w = cw.unwrap_or(0).max(0) as u64;
            let raw_out = out.unwrap_or(0).max(0) as u64;
            let r_tok = reas.unwrap_or(0).max(0) as u64;
            let nc_in = raw_in.saturating_sub(cache_r).saturating_sub(cache_w);
            let adj_out = raw_out.saturating_sub(r_tok);
            let tot = nc_in + cache_r + cache_w + adj_out + r_tok;
            if tot == 0 {
                continue;
            }
            let entry = grouped.entry(sid).or_default();
            entry.turns += 1;
            if entry.cwd.is_none() {
                entry.cwd = cwd;
            }
            if entry.title.is_none() {
                entry.title = title;
            }
            if let Some(t) = ts_raw {
                entry
                    .timestamps
                    .push(if t < 10_000_000_000 { t * 1000 } else { t });
            }
            entry
                .by_model
                .entry(mdl.unwrap_or_else(|| "glm-4.5".to_string()))
                .or_default()
                .add(nc_in, cache_r, cache_w, adj_out, r_tok, tot);
        }
    }

    grouped
        .into_iter()
        .filter_map(|(sid, acc)| {
            let hash = sha256_short(&format!("zcode:{sid}"));
            build_session_row(
                hash,
                Some(sid),
                None,
                acc.title,
                "zcode",
                acc.cwd,
                machine_id,
                &acc.by_model,
                acc.turns,
                &acc.timestamps,
            )
        })
        .collect()
}

fn takes_away(new_row: &Value, old_row: &Value) -> bool {
    let old_tok = old_row
        .get("total_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let new_tok = new_row
        .get("total_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    new_tok < old_tok
}

/// Read durable retained session rows (creating/refreshing `fork-history/sessions.json` if needed).
pub fn collect_sessions(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    scan: bool,
) -> Result<Vec<Value>> {
    let history_dir = tracker_dir.join("fork-history");
    let groups_path = history_dir.join("session-groups.json");
    let sessions_path = history_dir.join("sessions.json");

    if !scan {
        let val = journal::read_store(&sessions_path, Value::Array(Vec::new()))?;
        return Ok(val.as_array().cloned().unwrap_or_default());
    }

    let meta_path = tracker_dir.join("session.queue.jsonl.meta.json");
    let mut meta_doc: Map<String, Value> = fs::read(&meta_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut file_meta: HashMap<String, Value> = meta_doc
        .get("files")
        .and_then(|v| v.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();

    let mut new_rows: Vec<Value> = Vec::new();
    let mut scan_incomplete = false;

    // 1. Codex rollouts (streaming .zst supported)
    for sub in ["sessions", "archived_sessions"] {
        let dir = home.join(".codex").join(sub);
        if dir.is_dir() {
            for entry in WalkDir::new(&dir).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path();
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !name.starts_with("rollout-")
                    || !(name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
                {
                    continue;
                }
                let key = sha256_short(&format!("codex:{}", p.display()));
                let sk = stat_key(p);
                let cached = file_meta
                    .get(&key)
                    .and_then(|v| v.get("stat_key"))
                    .and_then(|v| v.as_str());
                if sk.as_deref().is_some() && sk.as_deref() == cached {
                    continue;
                }
                if let Some(row) = scan_codex_session(p, machine_id) {
                    new_rows.push(row);
                }
                if let Some(s) = sk {
                    file_meta.insert(key, json!({ "stat_key": s }));
                }
            }
        }
    }

    // 2. DSH sessions
    let dsh_dir = home.join(".dsh/sessions");
    if dsh_dir.is_dir() {
        for entry in WalkDir::new(&dsh_dir).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !(name.starts_with("session")
                && (name.ends_with(".jsonl") || name.ends_with(".zst") || name.ends_with(".zstd")))
            {
                continue;
            }
            let key = sha256_short(&format!("dsh:{}", p.display()));
            let sk = stat_key(p);
            if sk.as_deref().is_some()
                && sk.as_deref()
                    == file_meta
                        .get(&key)
                        .and_then(|v| v.get("stat_key"))
                        .and_then(|v| v.as_str())
            {
                continue;
            }
            if let Some(row) = scan_dsh_session(p, machine_id) {
                new_rows.push(row);
            }
            if let Some(s) = sk {
                file_meta.insert(key, json!({ "stat_key": s }));
            }
        }
    }

    // 3. Pi / OMP / OMO sessions (#1384)
    for (rel, src) in [
        (".pi/agent/sessions", "pi"),
        (".omp/agent/sessions", "omp"),
        (".omo/agent/sessions", "omo"),
    ] {
        let dir = home.join(rel);
        if dir.is_dir() {
            for entry in WalkDir::new(&dir).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let key = sha256_short(&format!("{src}:{}", p.display()));
                let sk = stat_key(p);
                if sk.as_deref().is_some()
                    && sk.as_deref()
                        == file_meta
                            .get(&key)
                            .and_then(|v| v.get("stat_key"))
                            .and_then(|v| v.as_str())
                {
                    continue;
                }
                if let Some(row) = scan_pi_session(p, src, machine_id) {
                    new_rows.push(row);
                }
                if let Some(s) = sk {
                    file_meta.insert(key, json!({ "stat_key": s }));
                }
            }
        }
    }

    // 4. ZCode SQLite sessions
    if home.join(".zcode/cli/db/db.sqlite").is_file() {
        let zc_rows = scan_zcode_sessions(home, tracker_dir, machine_id);
        if zc_rows.is_empty() {
            scan_incomplete = true;
        }
        new_rows.extend(zc_rows);
    }

    // Merge into durable fork-history/session-groups.json & sessions.json
    let existing_groups = journal::read_store(&groups_path, Value::Object(Map::new()))?;
    let mut prior = existing_groups.as_object().cloned().unwrap_or_default();
    let before = serde_json::to_string(&prior).unwrap_or_default();

    for mut row in new_rows {
        let Some(shash) = row
            .get("session_hash")
            .and_then(|v| v.as_str())
            .map(str::to_string)
        else {
            continue;
        };
        let old_opt = prior
            .get(&shash)
            .and_then(|v| v.as_array())
            .and_then(|a| a.first());
        if scan_incomplete {
            if let Some(old) = old_opt {
                if takes_away(&row, old) {
                    continue;
                }
            }
        }
        if let Some(old) = old_opt {
            let same_sig = old.get("fork_usage_revision") == row.get("fork_usage_revision");
            let old_cost = old
                .get("fork_frozen_cost_usd")
                .or_else(|| old.get("cost_usd"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let new_cost = row.get("cost_usd").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let gained_rate = old_cost == 0.0 && new_cost > 0.0;
            if same_sig && !gained_rate {
                if let Some(obj) = row.as_object_mut() {
                    obj.insert("fork_frozen_cost_usd".to_string(), json!(old_cost));
                    obj.insert("cost_usd".to_string(), json!(old_cost));
                }
            }
        }
        prior.insert(shash, Value::Array(vec![row]));
    }

    let retained: Vec<Value> = prior
        .values()
        .filter_map(|v| v.as_array())
        .flat_map(|a| a.iter().cloned())
        .collect();

    let after = serde_json::to_string(&prior).unwrap_or_default();
    if before != after || !sessions_path.is_file() {
        journal::write_store(&groups_path, &Value::Object(prior))?;
        journal::write_store(&sessions_path, &Value::Array(retained.clone()))?;
    }

    meta_doc.insert(
        "checked_at".to_string(),
        json!(Utc::now().to_rfc3339()),
    );
    meta_doc.insert(
        "files".to_string(),
        Value::Object(file_meta.into_iter().collect()),
    );
    let _ = atomic_write_bytes(
        &meta_path,
        serde_json::to_string(&Value::Object(meta_doc))?.as_bytes(),
    );

    Ok(retained)
}
