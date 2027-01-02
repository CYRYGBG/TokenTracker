use crate::fs_util::{atomic_write_bytes, ensure_private_dir};
use anyhow::Result;
use chrono::{DateTime, Datelike, FixedOffset, Local, SecondsFormat, Timelike, Utc};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

pub fn to_utc_half_hour_start(ts: &str) -> Option<String> {
    let dt = DateTime::parse_from_rfc3339(ts.trim()).ok()?;
    let utc = dt.with_timezone(&Utc);
    let half_min = if utc.minute() >= 30 { 30 } else { 0 };
    let bucket = utc
        .with_minute(half_min)?
        .with_second(0)?
        .with_nanosecond(0)?;
    Some(bucket.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub fn ms_to_utc_half_hour_start(ms: i64) -> Option<String> {
    let dt = DateTime::from_timestamp_millis(ms)?;
    let half_min = if dt.minute() >= 30 { 30 } else { 0 };
    let bucket = dt
        .with_minute(half_min)?
        .with_second(0)?
        .with_nanosecond(0)?;
    Some(bucket.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub fn is_account_level_source(source: &str) -> bool {
    matches!(source.trim().to_lowercase().as_str(), "cursor" | "trae-cn")
}

pub fn source_scope(source: &str) -> &'static str {
    if is_account_level_source(source) {
        "account"
    } else {
        "local"
    }
}

#[derive(Debug, Clone, Default)]
pub struct TimeZoneContext {
    pub time_zone: Option<String>,
    pub offset_minutes: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ZonedParts {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub day_key: String,
    pub hour_key: String,
}

pub fn resolve_zoned_parts(ts: &str, tz_ctx: &TimeZoneContext) -> Option<ZonedParts> {
    let dt = DateTime::parse_from_rfc3339(ts.trim()).ok()?;
    resolve_zoned_parts_dt(dt.with_timezone(&Utc), tz_ctx)
}

pub fn resolve_zoned_parts_dt(utc: DateTime<Utc>, tz_ctx: &TimeZoneContext) -> Option<ZonedParts> {
    if let Some(tz_name) = tz_ctx.time_zone.as_deref() {
        if let Ok(tz) = tz_name.parse::<chrono_tz::Tz>() {
            let local = utc.with_timezone(&tz);
            return Some(parts_from_ymd_hm(
                local.year(),
                local.month(),
                local.day(),
                local.hour(),
                local.minute(),
            ));
        }
    }
    if let Some(offset_min) = tz_ctx.offset_minutes {
        if let Some(offset) = FixedOffset::east_opt(offset_min.saturating_mul(60)) {
            let local = utc.with_timezone(&offset);
            return Some(parts_from_ymd_hm(
                local.year(),
                local.month(),
                local.day(),
                local.hour(),
                local.minute(),
            ));
        }
    }
    let local = utc.with_timezone(&Local);
    Some(parts_from_ymd_hm(
        local.year(),
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
    ))
}

fn parts_from_ymd_hm(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> ZonedParts {
    let day_key = format!("{year:04}-{month:02}-{day:02}");
    let hour_key = format!("{day_key}T{hour:02}:{minute:02}");
    ZonedParts {
        year,
        month,
        day,
        hour,
        minute,
        day_key,
        hour_key,
    }
}

pub fn row_day_key(row: &Value, tz_ctx: &TimeZoneContext) -> String {
    let Some(hs) = row.get("hour_start").and_then(|v| v.as_str()) else {
        return String::new();
    };
    if tz_ctx.time_zone.is_some() || tz_ctx.offset_minutes.is_some() {
        if let Some(p) = resolve_zoned_parts(hs, tz_ctx) {
            return p.day_key;
        }
    } else if let Some(p) = resolve_zoned_parts(hs, tz_ctx) {
        return p.day_key;
    }
    hs.chars().take(10).collect()
}

pub fn normalize_queue_row(row: Value) -> Value {
    let mut obj = match row {
        Value::Object(m) => m,
        other => return other,
    };
    let source = obj
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    if source == "codex" || source == "every-code" {
        let inp = obj.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let cached = obj
            .get("cached_input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let out = obj
            .get("output_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let tot = obj.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        if cached > 0 && inp >= cached && tot == inp + out {
            obj.insert("input_tokens".to_string(), json!(inp - cached));
        }
    }
    if source == "cursor" || source == "antigravity" {
        let tot = obj.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
        let billable = obj
            .get("billable_total_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if tot > 0 && billable < tot {
            obj.insert("billable_total_tokens".to_string(), json!(tot));
        }
    }
    Value::Object(obj)
}

pub fn read_queue_rows(queue_path: &Path) -> Vec<Value> {
    let Ok(f) = fs::File::open(queue_path) else {
        return Vec::new();
    };
    let reader = BufReader::new(f);
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(mut row) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "account_session_state" || kind == "account_sync_watermark" {
            continue;
        }
        if row.get("superseded_hourly").and_then(|v| v.as_bool()) == Some(true) {
            if let Some(o) = row.as_object_mut() {
                o.remove("kind");
                o.remove("superseded_hourly");
            }
        }
        let Some(hs) = row.get("hour_start").and_then(|v| v.as_str()) else {
            continue;
        };
        if hs.is_empty() {
            continue;
        }
        let source = row
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "codex".to_string());
        let model = row
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
        let key = format!("{source}|{model}|{hs}");
        if let Some(o) = row.as_object_mut() {
            o.insert("source".to_string(), json!(source));
            o.insert("model".to_string(), json!(model));
        }
        map.insert(key, normalize_queue_row(row));
    }
    map.into_values().collect()
}

pub fn read_local_buckets_and_states(queue_path: &Path) -> (Vec<Value>, Vec<Value>) {
    let Ok(f) = fs::File::open(queue_path) else {
        return (Vec::new(), Vec::new());
    };
    let reader = BufReader::new(f);
    let mut buckets: BTreeMap<String, Value> = BTreeMap::new();
    let mut states: BTreeMap<String, Value> = BTreeMap::new();
    let mut state_stamps: HashMap<String, i64> = HashMap::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(mut row) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "account_session_state" {
            let src = row
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_lowercase();
            let sid = row
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !src.is_empty() && !sid.is_empty() {
                let key = format!("{src}|{sid}");
                let stamp = row
                    .get("snapshot_verified_at")
                    .and_then(|v| v.as_str())
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.timestamp_millis());
                let prev = state_stamps.get(&key).copied();
                if !states.contains_key(&key)
                    || stamp.is_some_and(|st| prev.is_none_or(|p| st > p))
                {
                    states.insert(key.clone(), row);
                    if let Some(st) = stamp {
                        state_stamps.insert(key, st);
                    }
                }
            }
            continue;
        }
        if kind == "account_sync_watermark" {
            continue;
        }
        if row.get("superseded_hourly").and_then(|v| v.as_bool()) == Some(true) {
            if let Some(o) = row.as_object_mut() {
                o.remove("kind");
                o.remove("superseded_hourly");
            }
        }
        let Some(hs) = row.get("hour_start").and_then(|v| v.as_str()) else {
            continue;
        };
        if hs.is_empty() {
            continue;
        }
        let source = row
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "codex".to_string());
        let model = row
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
        let key = format!("{source}|{model}|{hs}");
        if let Some(o) = row.as_object_mut() {
            o.insert("source".to_string(), json!(source));
            o.insert("model".to_string(), json!(model));
        }
        buckets.insert(key, normalize_queue_row(row));
    }
    (buckets.into_values().collect(), states.into_values().collect())
}

pub fn read_project_queue_rows(project_queue_path: &Path) -> Vec<Value> {
    let Ok(f) = fs::File::open(project_queue_path) else {
        return Vec::new();
    };
    let reader = BufReader::new(f);
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(mut row) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(hs) = row.get("hour_start").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(pk) = row.get("project_key").and_then(|v| v.as_str()) else {
            continue;
        };
        if hs.is_empty() || pk.is_empty() {
            continue;
        }
        let source = row
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "codex".to_string());
        let pk_owned = pk.to_string();
        let hs_owned = hs.to_string();
        if let Some(o) = row.as_object_mut() {
            o.insert("source".to_string(), json!(source));
        }
        map.insert(format!("{pk_owned}|{source}|{hs_owned}"), normalize_queue_row(row));
    }
    map.into_values().collect()
}

pub fn append_queue_rows(queue_path: &Path, rows: &[Value]) -> Result<usize> {
    if rows.is_empty() {
        return Ok(0);
    }
    if let Some(p) = queue_path.parent() {
        ensure_private_dir(p)?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(queue_path)?;
    for row in rows {
        let line = serde_json::to_string(row)?;
        writeln!(f, "{line}")?;
    }
    f.sync_all()?;

    let state_path = queue_path.with_file_name(format!(
        "{}.state.json",
        queue_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("queue.jsonl")
            .trim_end_matches(".jsonl")
    ));
    let meta = fs::metadata(queue_path)?;
    let _ = atomic_write_bytes(
        &state_path,
        serde_json::to_string(&json!({
            "size": meta.len(),
            "updatedAt": Utc::now().to_rfc3339(),
        }))?
        .as_bytes(),
    );
    Ok(rows.len())
}

pub fn canonicalize_project_ref(remote_url: &str) -> Option<String> {
    let mut r = remote_url.trim().to_string();
    if r.is_empty() || r.starts_with("file://") || Path::new(&r).is_absolute() {
        return None;
    }
    if r.len() >= 2 && r.as_bytes()[0].is_ascii_alphabetic() && r.as_bytes()[1] == b':' {
        return None;
    }
    if let Some(rest) = r.strip_prefix("git@") {
        if let Some((host, path_part)) = rest.split_once(':') {
            r = format!("https://{host}/{path_part}");
        }
    } else if r.starts_with("ssh://") {
        let u = url::Url::parse(&r).ok()?;
        let host = u.host_str()?;
        r = format!("https://{host}{}", u.path());
    } else if let Some(rest) = r.strip_prefix("git://") {
        r = format!("https://{rest}");
    } else if let Some(rest) = r.strip_prefix("http://") {
        r = format!("https://{rest}");
    } else if !r.starts_with("https://") {
        return None;
    }
    let u = url::Url::parse(&r).ok()?;
    let host = u.host_str()?;
    let mut clean = format!("https://{host}{}", u.path());
    if clean.ends_with(".git") {
        clean.truncate(clean.len() - 4);
    }
    clean = clean.trim_end_matches('/').to_string();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn derive_project_key_from_ref(project_ref: &str) -> String {
    let norm = project_ref
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .trim_end_matches(".git");
    if let Some(rest) = norm.strip_prefix("github.com/") {
        return rest.to_lowercase();
    }
    norm.to_lowercase()
}

pub fn resolve_project_meta_for_path(
    cwd: &Path,
    machine_id: &str,
) -> Option<(String, Option<String>)> {
    let mut cur = Some(cwd);
    while let Some(dir) = cur {
        let git_cfg = dir.join(".git").join("config");
        if git_cfg.is_file() {
            if let Ok(text) = fs::read_to_string(&git_cfg) {
                let mut in_origin = false;
                for line in text.lines() {
                    let t = line.trim();
                    if t.starts_with('[') {
                        in_origin = t == "[remote \"origin\"]";
                    } else if in_origin {
                        if let Some(url_val) = t.strip_prefix("url") {
                            let url_val = url_val.trim_start().trim_start_matches('=').trim();
                            if let Some(canon) = canonicalize_project_ref(url_val) {
                                let pk = derive_project_key_from_ref(&canon);
                                return Some((pk, Some(canon)));
                            }
                        }
                    }
                }
            }
            let base = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown");
            let mut h = Sha256::new();
            h.update(dir.to_string_lossy().as_bytes());
            let hash = hex::encode(h.finalize());
            let pk = format!("local:{machine_id}:{}:{}", base, &hash[..12]);
            return Some((pk, None));
        }
        cur = dir.parent();
    }
    let mut h = Sha256::new();
    h.update(cwd.to_string_lossy().as_bytes());
    let hash = hex::encode(h.finalize());
    let base = cwd
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    Some((format!("local:{machine_id}:{base}:{}", &hash[..12]), None))
}

/// Merge buckets across local and remote devices obeying SYNC_DESIGN §3.1:
/// - per-device sources: keep rows per device (aggregated at read time)
/// - cursor: max total_tokens -> latest updated_at -> lex device per (source, hour_start, model)
/// - trae-cn: LWW by (source, session_id) on account_session_state then aggregate by (hour, model)
pub fn merge_buckets_across_devices(
    local_rows: Vec<Value>,
    remote_devices: Vec<(String, Vec<Value>)>,
) -> Vec<Value> {
    let mut per_device_rows = Vec::new();
    let mut cursor_rows: BTreeMap<String, Value> = BTreeMap::new();
    let mut trae_states: BTreeMap<String, Value> = BTreeMap::new();
    let mut trae_stamps: HashMap<String, i64> = HashMap::new();
    let mut trae_legacy_rows: BTreeMap<String, Value> = BTreeMap::new();

    let mut all_sources = Vec::with_capacity(1 + remote_devices.len());
    all_sources.push(("local".to_string(), local_rows));
    all_sources.extend(remote_devices);

    for (dev_id, rows) in all_sources {
        for mut row in rows {
            let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let src = row
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            if kind == "account_session_state" {
                let sid = row
                    .get("session_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !src.is_empty() && !sid.is_empty() {
                    let key = format!("{src}|{sid}");
                    let stamp = row
                        .get("snapshot_verified_at")
                        .and_then(|v| v.as_str())
                        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                        .map(|d| d.timestamp_millis());
                    let prev = trae_stamps.get(&key).copied();
                    if !trae_states.contains_key(&key)
                        || stamp.is_some_and(|st| prev.is_none_or(|p| st > p))
                    {
                        trae_states.insert(key.clone(), row);
                        if let Some(st) = stamp {
                            trae_stamps.insert(key, st);
                        }
                    }
                }
                continue;
            }
            if kind == "account_sync_watermark" {
                continue;
            }
            if !is_account_level_source(&src) {
                per_device_rows.push(row);
                continue;
            }
            let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("unknown");
            let hs = row.get("hour_start").and_then(|v| v.as_str()).unwrap_or("");
            let key = format!("{src}|{hs}|{model}");
            if src == "trae-cn" {
                let tot = row.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                let prev_tot = trae_legacy_rows
                    .get(&key)
                    .and_then(|r| r.get("total_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if !trae_legacy_rows.contains_key(&key) || tot > prev_tot {
                    trae_legacy_rows.insert(key, row);
                }
                continue;
            }
            // Cursor: MAX(total_tokens) -> updated_at -> device
            if let Some(o) = row.as_object_mut() {
                if !o.contains_key("device") {
                    o.insert("device".to_string(), json!(dev_id));
                }
            }
            let replace = match cursor_rows.get(&key) {
                None => true,
                Some(prev) => {
                    let t_new = row.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                    let t_old = prev.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                    if t_new != t_old {
                        t_new > t_old
                    } else {
                        let u_new = row.get("updated_at").and_then(|v| v.as_str()).unwrap_or("");
                        let u_old = prev.get("updated_at").and_then(|v| v.as_str()).unwrap_or("");
                        if u_new != u_old {
                            u_new > u_old
                        } else {
                            let d_new = row.get("device").and_then(|v| v.as_str()).unwrap_or("");
                            let d_old = prev.get("device").and_then(|v| v.as_str()).unwrap_or("");
                            d_new < d_old
                        }
                    }
                }
            };
            if replace {
                cursor_rows.insert(key, row);
            }
        }
    }

    per_device_rows.extend(cursor_rows.into_values());
    if !trae_states.is_empty() {
        let mut agg: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
        let mut seen_sessions: HashSet<String> = HashSet::new();
        for st in trae_states.into_values() {
            let src = st.get("source").and_then(|v| v.as_str()).unwrap_or("trae-cn");
            let model = st.get("model").and_then(|v| v.as_str()).unwrap_or("unknown");
            let hs = st
                .get("bucket_start")
                .or_else(|| st.get("hour_start"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if hs.is_empty() {
                continue;
            }
            let key = format!("{src}|{model}|{hs}");
            let entry = agg.entry(key).or_insert_with(|| {
                let mut m = Map::new();
                m.insert("source".to_string(), json!(src));
                m.insert("model".to_string(), json!(model));
                m.insert("hour_start".to_string(), json!(hs));
                for c in [
                    "input_tokens",
                    "cached_input_tokens",
                    "cache_creation_input_tokens",
                    "output_tokens",
                    "reasoning_output_tokens",
                    "total_tokens",
                    "billable_total_tokens",
                    "conversation_count",
                ] {
                    m.insert(c.to_string(), json!(0));
                }
                m
            });
            for c in [
                "input_tokens",
                "cached_input_tokens",
                "cache_creation_input_tokens",
                "output_tokens",
                "reasoning_output_tokens",
                "total_tokens",
            ] {
                let add = st.get(c).and_then(|v| v.as_u64()).unwrap_or(0);
                let cur = entry.get(c).and_then(|v| v.as_u64()).unwrap_or(0);
                entry.insert(c.to_string(), json!(cur + add));
            }
            let tot = entry.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            entry.insert("billable_total_tokens".to_string(), json!(tot));
            let sid = st.get("session_id").and_then(|v| v.as_str()).unwrap_or("");
            if seen_sessions.insert(format!("{src}|{sid}|{hs}")) {
                let cur_c = entry.get("conversation_count").and_then(|v| v.as_u64()).unwrap_or(0);
                entry.insert("conversation_count".to_string(), json!(cur_c + 1));
            }
        }
        for m in agg.into_values() {
            per_device_rows.push(Value::Object(m));
        }
    } else {
        per_device_rows.extend(trae_legacy_rows.into_values());
    }

    per_device_rows
}
