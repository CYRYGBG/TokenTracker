use crate::fork_prefs;
use crate::journal;
use crate::pricing::{
    compute_row_cost, compute_row_tier_costs, fork_costs, global_pricing, CustomPrice,
};
use crate::queue::{
    self, is_account_level_source, merge_buckets_across_devices, row_day_key, source_scope,
    TimeZoneContext,
};
use anyhow::{bail, Result};
use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct HighWater {
    pub buckets: u64,
    pub projects: u64,
    pub sessions: u64,
    pub prefs: u64,
}

#[derive(Debug, Clone)]
pub struct RemoteDeviceData {
    pub machine_id: String,
    pub info: Value,
    pub buckets: Vec<Value>,
    pub projects: Vec<Value>,
    pub sessions: Vec<Value>,
    pub prefs: Vec<Value>,
    pub high_water: HighWater,
    pub source_hashes: Value,
}

pub struct BucketSnapshot {
    pub device: String,
    pub machine_id: String,
    pub local_rows: Vec<Value>,
    pub remote_devices: Vec<RemoteDeviceData>,
    pub revision: String,
}

fn sha1_prefix20(text: &str) -> String {
    // Use first 20 hex chars of SHA-256 as fast deterministic revision fingerprint
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex::encode(h.finalize())[..20].to_string()
}

fn stable_rows_hash(rows: &[Value]) -> String {
    let mut h = Sha256::new();
    for r in rows {
        if let Ok(s) = serde_json::to_string(r) {
            h.update(s.as_bytes());
            h.update(b"\n");
        }
    }
    hex::encode(h.finalize())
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

fn extract_import_doc(val: Value) -> (Vec<Value>, u64, Option<String>) {
    if let Some(arr) = val.as_array() {
        return (arr.clone(), 0, None);
    }
    if let Some(obj) = val.as_object() {
        let rows = obj
            .get("rows")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let seq = obj.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
        let hash = obj
            .get("hash")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        return (rows, seq, hash);
    }
    (Vec::new(), 0, None)
}

pub fn remote(tracker_dir: &Path, _local_machine_id: &str) -> Result<Vec<RemoteDeviceData>> {
    let imports_dir = tracker_dir.join("webdav").join("imports");
    let mut devices = Vec::new();
    if let Ok(entries) = fs::read_dir(&imports_dir) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for mid in names {
            let dev_dir = imports_dir.join(&mid);
            let info = journal::read_store(&dev_dir.join("device.json"), json!({ "id": mid }))?;
            let (buckets, b_seq, b_hash) = extract_import_doc(
                journal::read_store(&dev_dir.join("buckets.json"), json!([]))?,
            );
            let (projects, p_seq, p_hash) = extract_import_doc(
                journal::read_store(&dev_dir.join("projects.json"), json!([]))?,
            );
            let (sessions, s_seq, s_hash) = extract_import_doc(
                journal::read_store(&dev_dir.join("sessions.json"), json!([]))?,
            );
            let (prefs, pr_seq, pr_hash) = extract_import_doc(
                journal::read_store(&dev_dir.join("prefs.json"), json!([]))?,
            );
            let hw = journal::read_store(&dev_dir.join("high-water.json"), json!({}))?;
            let sh = journal::read_store(&dev_dir.join("source-hashes.json"), json!({}))?;
            let mut sh_map = sh.as_object().cloned().unwrap_or_default();
            for (k, h_opt) in [
                ("buckets", b_hash),
                ("projects", p_hash),
                ("sessions", s_hash),
                ("prefs", pr_hash),
            ] {
                if let Some(h) = h_opt {
                    sh_map.entry(k.to_string()).or_insert(json!(h));
                }
            }
            devices.push(RemoteDeviceData {
                machine_id: mid,
                info,
                buckets,
                projects,
                sessions,
                prefs,
                high_water: HighWater {
                    buckets: hw
                        .get("buckets")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(b_seq),
                    projects: hw
                        .get("projects")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(p_seq),
                    sessions: hw
                        .get("sessions")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(s_seq),
                    prefs: hw
                        .get("prefs")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(pr_seq),
                },
                source_hashes: Value::Object(sh_map),
            });
        }
    }
    Ok(devices)
}

pub fn preferences(tracker_dir: &Path, machine_id: &str) -> Result<Value> {
    let mut events = fork_prefs::local(tracker_dir)?;
    for d in remote(tracker_dir, machine_id)? {
        events.extend(d.prefs);
    }
    let resolved = fork_prefs::resolve(&events)?;
    if let Some(arr) = resolved.get("prices").and_then(|v| v.as_array()) {
        let custom: Vec<CustomPrice> = arr
            .iter()
            .filter_map(|p| {
                Some(CustomPrice {
                    source: p.get("source")?.as_str()?.to_string(),
                    model: p.get("model")?.as_str()?.to_string(),
                    input: p.get("input")?.as_f64()?,
                    output: p.get("output")?.as_f64()?,
                    cache_read: p.get("cache_read").and_then(|v| v.as_f64()).unwrap_or(0.0),
                    cache_write: p.get("cache_write").and_then(|v| v.as_f64()).unwrap_or(0.0),
                })
            })
            .collect();
        global_pricing().write().unwrap().set_custom_prices(custom);
    }
    Ok(resolved)
}

pub fn own_snapshot(
    tracker_dir: &Path,
    kind: &str,
    current: &[Value],
    key_fn: fn(&Value) -> String,
) -> Result<Vec<Value>> {
    let wire_path = tracker_dir
        .join("fork-history")
        .join(format!("wire-{kind}.json"));
    let wire = journal::read_store(&wire_path, json!([]))?
        .as_array()
        .cloned()
        .unwrap_or_default();
    let state = journal::read_store(&tracker_dir.join("webdav").join("state.json"), json!({}))?;
    let unchanged = state
        .get("input_hashes")
        .and_then(|h| h.get(kind))
        .and_then(|v| v.as_str())
        == Some(stable_rows_hash(current).as_str());

    let mut map: HashMap<String, Value> = HashMap::new();
    let order: Vec<&Value> = if unchanged {
        current.iter().chain(wire.iter()).collect()
    } else {
        wire.iter().chain(current.iter()).collect()
    };
    for r in order {
        map.insert(key_fn(r), r.clone());
    }
    Ok(map.into_values().collect())
}

pub fn scope(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
) -> Result<String> {
    if let Some(req) = requested_device.filter(|s| !s.is_empty()) {
        if matches!(req, "all" | "local") || req == machine_id {
            return Ok(req.to_string());
        }
        let known = remote(tracker_dir, machine_id)?;
        if known.iter().any(|d| d.machine_id == req) {
            return Ok(req.to_string());
        }
    }
    let saved = journal::read_store(&tracker_dir.join("fork-view.json"), json!({ "device": "all" }))?;
    Ok(saved
        .get("device")
        .and_then(|v| v.as_str())
        .unwrap_or("all")
        .to_string())
}

pub fn revision(tracker_dir: &Path) -> String {
    let mut files = vec![
        tracker_dir.join("queue.jsonl"),
        tracker_dir.join("local-usage.json"),
        tracker_dir.join("fork-history").join("wire-buckets.json"),
        tracker_dir
            .join("fork-history")
            .join("wire-buckets.json.journal"),
    ];
    let imports_dir = tracker_dir.join("webdav").join("imports");
    if let Ok(entries) = fs::read_dir(&imports_dir) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().map(|ft| ft.is_dir()).unwrap_or(false))
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for dev in names {
            for f in ["buckets.json", "buckets.jsonl", "buckets.json.journal"] {
                files.push(imports_dir.join(&dev).join(f));
            }
        }
    }
    let mut stamps = Vec::with_capacity(files.len());
    for f in files {
        match fs::metadata(&f) {
            Ok(m) => {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                stamps.push(format!("{}:{}:{}", f.display(), m.len(), mtime));
            }
            Err(_) => stamps.push(String::new()),
        }
    }
    sha1_prefix20(&stamps.join("\n"))
}

pub fn bucket_snapshot(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
) -> Result<BucketSnapshot> {
    let rev = revision(tracker_dir);
    let _ = preferences(tracker_dir, machine_id);
    let dev = scope(tracker_dir, machine_id, requested_device)?;
    let qp = tracker_dir.join("queue.jsonl");
    let (local_buckets, local_states) = queue::read_local_buckets_and_states(&qp);
    let mut sanitized_local: Vec<Value> = local_buckets
        .iter()
        .filter_map(|r| crate::sync_store::sanitize_bucket_for_wire(r, machine_id))
        .collect();
    for s in &local_states {
        if let Some(v) = crate::sync_store::sanitize_bucket_for_wire(s, machine_id) {
            sanitized_local.push(v);
        }
    }
    let captured = fork_costs::capture_frozen_costs(tracker_dir, sanitized_local, false)?;
    let local_rows = own_snapshot(tracker_dir, "buckets", &captured, bucket_row_key)?;
    let remote_devices = remote(tracker_dir, machine_id)?;
    Ok(BucketSnapshot {
        device: dev,
        machine_id: machine_id.to_string(),
        local_rows,
        remote_devices,
        revision: rev,
    })
}

pub fn merged_buckets_for(snap: &BucketSnapshot, device: &str) -> Result<Vec<Value>> {
    if device == "local" || device == snap.machine_id {
        return Ok(merge_buckets_across_devices(snap.local_rows.clone(), Vec::new()));
    }
    if device != "all"
        && !snap
            .remote_devices
            .iter()
            .any(|d| d.machine_id == device)
    {
        bail!("selected device unavailable");
    }
    let local = if device == "all" {
        snap.local_rows.clone()
    } else {
        Vec::new()
    };
    let rem: Vec<(String, Vec<Value>)> = snap
        .remote_devices
        .iter()
        .filter(|d| device == "all" || d.machine_id == device)
        .map(|d| (d.machine_id.clone(), d.buckets.clone()))
        .collect();
    Ok(merge_buckets_across_devices(local, rem))
}

pub fn buckets(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
) -> Result<(Vec<Value>, String, BucketSnapshot)> {
    let snap = bucket_snapshot(tracker_dir, machine_id, requested_device)?;
    let dev = snap.device.clone();
    let rev = snap.revision.clone();
    let rows = merged_buckets_for(&snap, &dev)?;
    Ok((rows, rev, snap))
}

pub fn filter_rows_by_usage_scope(rows: &[Value], scope_param: &str) -> (Vec<Value>, Vec<String>) {
    let requested = scope_param.trim().to_lowercase();
    let mut excluded_set: HashSet<String> = HashSet::new();
    let mut filtered = Vec::with_capacity(rows.len());
    for r in rows {
        let src = r
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .trim()
            .to_lowercase();
        let keep = match requested.as_str() {
            "cli" | "ai_cli" => source_scope(&src) == "ai_cli",
            "local" | "local_models" => source_scope(&src) == "local_model",
            "all" | "" => true,
            other => {
                let wanted: HashSet<&str> = other.split(',').map(str::trim).collect();
                wanted.contains(src.as_str())
            }
        };
        if keep {
            filtered.push(r.clone());
        } else {
            excluded_set.insert(src);
        }
    }
    let mut excluded: Vec<String> = excluded_set.into_iter().collect();
    excluded.sort();
    (filtered, excluded)
}

#[derive(Debug, Clone)]
pub struct DailyAgg {
    pub day: String,
    pub total_tokens: u64,
    pub billable_total_tokens: u64,
    pub total_cost_usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub conversation_count: u64,
    pub models: BTreeMap<String, u64>,
}

impl DailyAgg {
    pub fn to_json(&self) -> Value {
        let models_map: Map<String, Value> = self
            .models
            .iter()
            .map(|(k, v)| (k.clone(), json!(v)))
            .collect();
        json!({
            "day": self.day,
            "total_tokens": self.total_tokens,
            "billable_total_tokens": self.billable_total_tokens,
            "total_cost_usd": self.total_cost_usd,
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
            "cached_input_tokens": self.cached_input_tokens,
            "cache_creation_input_tokens": self.cache_creation_input_tokens,
            "reasoning_output_tokens": self.reasoning_output_tokens,
            "conversation_count": self.conversation_count,
            "models": Value::Object(models_map),
        })
    }
}

pub fn aggregate_by_day(rows: &[Value], tz_ctx: &TimeZoneContext) -> Vec<DailyAgg> {
    let mut by_day: BTreeMap<String, DailyAgg> = BTreeMap::new();
    let u = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    for row in rows {
        if row.get("hour_start").and_then(|v| v.as_str()).is_none() {
            continue;
        }
        let day = row_day_key(row, tz_ctx);
        if day.is_empty() {
            continue;
        }
        let entry = by_day.entry(day.clone()).or_insert_with(|| DailyAgg {
            day,
            total_tokens: 0,
            billable_total_tokens: 0,
            total_cost_usd: 0.0,
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_output_tokens: 0,
            conversation_count: 0,
            models: BTreeMap::new(),
        });
        let tot = u(row, "total_tokens");
        let bill = row
            .get("billable_total_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(tot);
        entry.total_tokens = entry.total_tokens.saturating_add(tot);
        entry.billable_total_tokens = entry.billable_total_tokens.saturating_add(bill);
        entry.total_cost_usd += compute_row_cost(row);
        entry.input_tokens = entry.input_tokens.saturating_add(u(row, "input_tokens"));
        entry.output_tokens = entry.output_tokens.saturating_add(u(row, "output_tokens"));
        entry.cached_input_tokens = entry
            .cached_input_tokens
            .saturating_add(u(row, "cached_input_tokens"));
        entry.cache_creation_input_tokens = entry
            .cache_creation_input_tokens
            .saturating_add(u(row, "cache_creation_input_tokens"));
        entry.reasoning_output_tokens = entry
            .reasoning_output_tokens
            .saturating_add(u(row, "reasoning_output_tokens"));
        entry.conversation_count = entry
            .conversation_count
            .saturating_add(u(row, "conversation_count"));
        let mdl = row
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        *entry.models.entry(mdl.to_string()).or_insert(0) += tot;
    }
    by_day.into_values().collect()
}

pub fn today_day_key(tz_ctx: &TimeZoneContext) -> String {
    queue::resolve_zoned_parts_dt(Utc::now(), tz_ctx)
        .map(|p| p.day_key)
        .unwrap_or_else(|| Utc::now().format("%Y-%m-%d").to_string())
}

fn shift_day(day_str: &str, delta_days: i64) -> String {
    NaiveDate::parse_from_str(day_str, "%Y-%m-%d")
        .map(|d| (d + ChronoDuration::days(delta_days)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| day_str.to_string())
}

pub fn build_usage_summary_payload(
    all_daily: &[DailyAgg],
    from: &str,
    to: &str,
    scope: &str,
    excluded_sources: &[String],
    tz_ctx: &TimeZoneContext,
    data_revision: Option<&str>,
) -> Value {
    let filtered: Vec<&DailyAgg> = all_daily
        .iter()
        .filter(|d| (from.is_empty() || d.day.as_str() >= from) && (to.is_empty() || d.day.as_str() <= to))
        .collect();

    let mut total_tokens = 0u64;
    let mut billable_total_tokens = 0u64;
    let mut total_cost_usd = 0.0f64;
    let mut input_tokens = 0u64;
    let mut output_tokens = 0u64;
    let mut cached_input_tokens = 0u64;
    let mut cache_creation_input_tokens = 0u64;
    let mut reasoning_output_tokens = 0u64;
    let mut conversation_count = 0u64;

    for d in &filtered {
        total_tokens += d.total_tokens;
        billable_total_tokens += d.billable_total_tokens;
        total_cost_usd += d.total_cost_usd;
        input_tokens += d.input_tokens;
        output_tokens += d.output_tokens;
        cached_input_tokens += d.cached_input_tokens;
        cache_creation_input_tokens += d.cache_creation_input_tokens;
        reasoning_output_tokens += d.reasoning_output_tokens;
        conversation_count += d.conversation_count;
    }

    let today_str = today_day_key(tz_ctx);
    let by_day: HashMap<&str, &DailyAgg> = all_daily.iter().map(|d| (d.day.as_str(), d)).collect();

    let collect_rolling = |n: i64| -> (usize, u64, u64) {
        let mut active = 0usize;
        let mut bill = 0u64;
        let mut conv = 0u64;
        for i in (0..n).rev() {
            let ds = shift_day(&today_str, -i);
            if let Some(d) = by_day.get(ds.as_str()) {
                active += 1;
                bill += d.billable_total_tokens;
                conv += d.conversation_count;
            }
        }
        (active, bill, conv)
    };

    let (l7_act, l7_bill, l7_conv) = collect_rolling(7);
    let (l30_act, l30_bill, l30_conv) = collect_rolling(30);
    let avg30 = if l30_act > 0 {
        ((l30_bill as f64) / (l30_act as f64)).round() as u64
    } else {
        0
    };

    let mut out = json!({
        "from": from,
        "to": to,
        "days": filtered.len(),
        "scope": scope,
        "excluded_sources": excluded_sources,
        "totals": {
            "total_tokens": total_tokens,
            "billable_total_tokens": billable_total_tokens,
            "total_cost_usd": format!("{total_cost_usd:.6}"),
            "input_tokens": input_tokens,
            "output_tokens": output_tokens,
            "cached_input_tokens": cached_input_tokens,
            "cache_creation_input_tokens": cache_creation_input_tokens,
            "reasoning_output_tokens": reasoning_output_tokens,
            "conversation_count": conversation_count,
        },
        "rolling": {
            "last_7d": {
                "from": shift_day(&today_str, -6),
                "to": today_str,
                "active_days": l7_act,
                "totals": { "billable_total_tokens": l7_bill, "conversation_count": l7_conv },
            },
            "last_30d": {
                "from": shift_day(&today_str, -29),
                "to": today_str,
                "active_days": l30_act,
                "totals": { "billable_total_tokens": l30_bill, "conversation_count": l30_conv },
                "avg_per_active_day": avg30,
            },
        },
    });
    if let Some(rev) = data_revision {
        out.as_object_mut()
            .unwrap()
            .insert("data_revision".to_string(), json!(rev));
    }
    out
}

const SPEED_TIER_PREFIXES: &[&str] = &[
    "long_context_",
    "priority_",
    "priority_long_context_",
    "ultrafast_",
    "ultrafast_long_context_",
];
const SPEED_TIER_FIELDS: &[&str] = &[
    "input_tokens",
    "cached_input_tokens",
    "cache_creation_input_tokens",
    "output_tokens",
    "reasoning_output_tokens",
];

pub fn build_model_breakdown_payload(
    rows: &[Value],
    from: &str,
    to: &str,
    tz_ctx: &TimeZoneContext,
    scope: &str,
    excluded_sources: &[String],
    data_revision: Option<&str>,
) -> Value {
    struct ModelAgg {
        model: String,
        pricing: Value,
        cost_source: String,
        total_tokens: u64,
        billable_total_tokens: u64,
        input_tokens: u64,
        output_tokens: u64,
        cached_input_tokens: u64,
        cache_creation_input_tokens: u64,
        reasoning_output_tokens: u64,
        conversation_count: u64,
        total_cost_usd: f64,
        priority_cost_usd: f64,
        ultrafast_cost_usd: f64,
        tier_tokens: BTreeMap<String, u64>,
    }
    struct SourceAgg {
        source: String,
        models: BTreeMap<String, ModelAgg>,
        total_tokens: u64,
        billable_total_tokens: u64,
        input_tokens: u64,
        output_tokens: u64,
        cached_input_tokens: u64,
        cache_creation_input_tokens: u64,
        reasoning_output_tokens: u64,
        conversation_count: u64,
    }

    let u = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let mut by_source: BTreeMap<String, SourceAgg> = BTreeMap::new();

    for row in rows {
        if row.get("hour_start").and_then(|v| v.as_str()).is_none() {
            continue;
        }
        let day = row_day_key(row, tz_ctx);
        if (!from.is_empty() && day.as_str() < from) || (!to.is_empty() && day.as_str() > to) {
            continue;
        }
        let src = row
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let mdl = row
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let sa = by_source.entry(src.clone()).or_insert_with(|| SourceAgg {
            source: src.clone(),
            models: BTreeMap::new(),
            total_tokens: 0,
            billable_total_tokens: 0,
            input_tokens: 0,
            output_tokens: 0,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            reasoning_output_tokens: 0,
            conversation_count: 0,
        });

        let tot = u(row, "total_tokens");
        let bill = row
            .get("billable_total_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(tot);
        let inp = u(row, "input_tokens");
        let out_t = u(row, "output_tokens");
        let cached = u(row, "cached_input_tokens");
        let cw = u(row, "cache_creation_input_tokens");
        let reas = u(row, "reasoning_output_tokens");
        let conv = u(row, "conversation_count");

        sa.total_tokens += tot;
        sa.billable_total_tokens += bill;
        sa.input_tokens += inp;
        sa.output_tokens += out_t;
        sa.cached_input_tokens += cached;
        sa.cache_creation_input_tokens += cw;
        sa.reasoning_output_tokens += reas;
        sa.conversation_count += conv;

        let ma = sa.models.entry(mdl.clone()).or_insert_with(|| {
            let pinfo = global_pricing()
                .write()
                .unwrap()
                .get_model_pricing_info(&mdl, Some(&src), None);
            ModelAgg {
                model: mdl.clone(),
                pricing: serde_json::to_value(pinfo).unwrap_or(Value::Null),
                cost_source: String::new(),
                total_tokens: 0,
                billable_total_tokens: 0,
                input_tokens: 0,
                output_tokens: 0,
                cached_input_tokens: 0,
                cache_creation_input_tokens: 0,
                reasoning_output_tokens: 0,
                conversation_count: 0,
                total_cost_usd: 0.0,
                priority_cost_usd: 0.0,
                ultrafast_cost_usd: 0.0,
                tier_tokens: BTreeMap::new(),
            }
        });

        let reported = matches!(src.as_str(), "grok" | "cline")
            && row
                .get("total_cost_usd")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                > 0.0;
        let cs = if reported {
            "provider_reported"
        } else {
            "model_pricing"
        };
        if ma.cost_source.is_empty() {
            ma.cost_source = cs.to_string();
        } else if ma.cost_source != cs {
            ma.cost_source = "mixed".to_string();
        }

        ma.total_tokens += tot;
        ma.billable_total_tokens += bill;
        ma.input_tokens += inp;
        ma.output_tokens += out_t;
        ma.cached_input_tokens += cached;
        ma.cache_creation_input_tokens += cw;
        ma.reasoning_output_tokens += reas;
        ma.conversation_count += conv;
        ma.total_cost_usd += compute_row_cost(row);
        let (_, prio_cost, uf_cost) = compute_row_tier_costs(row);
        ma.priority_cost_usd += prio_cost;
        ma.ultrafast_cost_usd += uf_cost;
        for pref in SPEED_TIER_PREFIXES {
            for tf in SPEED_TIER_FIELDS {
                let k = format!("{pref}{tf}");
                let val = u(row, &k);
                *ma.tier_tokens.entry(k).or_insert(0) += val;
            }
        }
    }

    let mut sources_vec = Vec::new();
    for sa in by_source.into_values() {
        let mut models_vec: Vec<(u64, Value)> = Vec::new();
        let mut source_cost = 0.0f64;
        for ma in sa.models.into_values() {
            source_cost += ma.total_cost_usd;
            let mut totals_map = Map::new();
            totals_map.insert("total_tokens".to_string(), json!(ma.total_tokens));
            totals_map.insert(
                "billable_total_tokens".to_string(),
                json!(ma.billable_total_tokens),
            );
            totals_map.insert("input_tokens".to_string(), json!(ma.input_tokens));
            totals_map.insert("output_tokens".to_string(), json!(ma.output_tokens));
            totals_map.insert(
                "cached_input_tokens".to_string(),
                json!(ma.cached_input_tokens),
            );
            totals_map.insert(
                "cache_creation_input_tokens".to_string(),
                json!(ma.cache_creation_input_tokens),
            );
            totals_map.insert(
                "reasoning_output_tokens".to_string(),
                json!(ma.reasoning_output_tokens),
            );
            totals_map.insert("conversation_count".to_string(), json!(ma.conversation_count));
            totals_map.insert(
                "total_cost_usd".to_string(),
                json!(format!("{:.6}", ma.total_cost_usd)),
            );
            totals_map.insert(
                "priority_cost_usd".to_string(),
                json!(format!("{:.6}", ma.priority_cost_usd)),
            );
            totals_map.insert(
                "ultrafast_cost_usd".to_string(),
                json!(format!("{:.6}", ma.ultrafast_cost_usd)),
            );
            for (k, v) in ma.tier_tokens {
                totals_map.insert(k, json!(v));
            }
            models_vec.push((
                ma.total_tokens,
                json!({
                    "model": ma.model,
                    "model_id": ma.model,
                    "pricing": ma.pricing,
                    "cost_source": ma.cost_source,
                    "totals": Value::Object(totals_map),
                }),
            ));
        }
        models_vec.sort_by(|a, b| b.0.cmp(&a.0));
        let sorted_models: Vec<Value> = models_vec.into_iter().map(|x| x.1).collect();
        sources_vec.push(json!({
            "source": sa.source,
            "source_scope": source_scope(&sa.source),
            "totals": {
                "total_tokens": sa.total_tokens,
                "billable_total_tokens": sa.billable_total_tokens,
                "input_tokens": sa.input_tokens,
                "output_tokens": sa.output_tokens,
                "cached_input_tokens": sa.cached_input_tokens,
                "cache_creation_input_tokens": sa.cache_creation_input_tokens,
                "reasoning_output_tokens": sa.reasoning_output_tokens,
                "conversation_count": sa.conversation_count,
                "total_cost_usd": format!("{source_cost:.6}"),
            },
            "models": sorted_models,
        }));
    }

    let mut out = json!({
        "from": from,
        "to": to,
        "days": 0,
        "scope": scope,
        "excluded_sources": excluded_sources,
        "sources": sources_vec,
        "pricing": {
            "model": "per-model",
            "pricing_mode": "per_token_type",
            "source": "litellm",
            "effective_from": Utc::now().format("%Y-%m-%d").to_string(),
        },
    });
    if let Some(rev) = data_revision {
        out.as_object_mut()
            .unwrap()
            .insert("data_revision".to_string(), json!(rev));
    }
    out
}

pub fn build_usage_heatmap_payload(
    all_daily: &[DailyAgg],
    weeks: usize,
    scope: &str,
    excluded_sources: &[String],
    tz_ctx: &TimeZoneContext,
) -> Value {
    let weeks = weeks.clamp(1, 200);
    let today_str = today_day_key(tz_ctx);
    let end_date = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    let start_date = end_date - ChronoDuration::days((weeks as i64) * 7 - 1);
    let from = start_date.format("%Y-%m-%d").to_string();
    let to = end_date.format("%Y-%m-%d").to_string();

    let by_day: HashMap<&str, &DailyAgg> = all_daily.iter().map(|d| (d.day.as_str(), d)).collect();
    let max_val = all_daily
        .iter()
        .map(|d| d.billable_total_tokens)
        .filter(|&v| v > 0)
        .max()
        .unwrap_or(0);

    let calc_level = |v: u64| -> u8 {
        if v == 0 {
            return 0;
        }
        if max_val == 0 {
            return 1;
        }
        let r = (v as f64) / (max_val as f64);
        if r <= 0.25 {
            1
        } else if r <= 0.5 {
            2
        } else if r <= 0.75 {
            3
        } else {
            4
        }
    };

    let mut cells = Vec::new();
    let mut active_days = 0usize;
    let mut cur = start_date;
    while cur <= end_date {
        let day = cur.format("%Y-%m-%d").to_string();
        let d_opt = by_day.get(day.as_str()).copied();
        let billable = d_opt.map(|d| d.billable_total_tokens).unwrap_or(0);
        if billable > 0 {
            active_days += 1;
        }
        let models_val = d_opt
            .map(|d| {
                let m: Map<String, Value> =
                    d.models.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                Value::Object(m)
            })
            .unwrap_or(Value::Null);
        cells.push(json!({
            "day": day,
            "total_tokens": d_opt.map(|d| d.total_tokens).unwrap_or(0),
            "billable_total_tokens": billable,
            "level": calc_level(billable),
            "models": models_val,
        }));
        cur += ChronoDuration::days(1);
    }

    let weeks_arr: Vec<Value> = cells.chunks(7).map(|c| Value::Array(c.to_vec())).collect();
    let total_cost: f64 = all_daily
        .iter()
        .filter(|d| d.day >= from && d.day <= to)
        .map(|d| d.total_cost_usd)
        .sum();

    json!({
        "from": from,
        "to": to,
        "scope": scope,
        "excluded_sources": excluded_sources,
        "week_starts_on": "sun",
        "active_days": active_days,
        "streak_days": 0,
        "weeks": weeks_arr,
        "total_cost_usd": total_cost,
    })
}

pub fn projects(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
) -> Result<Vec<Value>> {
    let dev = scope(tracker_dir, machine_id, requested_device)?;
    let mut all = Vec::new();
    if dev == "all" || dev == "local" || dev == machine_id {
        let raw: Vec<Value> = queue::read_project_queue_rows(&tracker_dir.join("project.queue.jsonl"))
            .iter()
            .filter_map(|r| crate::sync_store::sanitize_project_for_wire(r, machine_id))
            .collect();
        all.extend(own_snapshot(
            tracker_dir,
            "projects",
            &raw,
            project_row_key,
        )?);
    }
    for d in remote(tracker_dir, machine_id)? {
        if dev == "all" || dev == d.machine_id {
            all.extend(d.projects);
        }
    }
    let pref = preferences(tracker_dir, machine_id)?;
    let aliases = pref.get("aliases").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    Ok(all
        .into_iter()
        .map(|mut r| {
            let orig = r
                .get("project_key")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            let aliased = fork_prefs::alias(&orig, &aliases);
            if let Some(o) = r.as_object_mut() {
                o.insert("original_project_key".to_string(), json!(orig));
                o.insert("project_key".to_string(), json!(aliased));
            }
            r
        })
        .collect())
}

pub fn build_project_usage_summary_entries(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
    from: &str,
    to: &str,
    tz_ctx: &TimeZoneContext,
    limit: usize,
) -> Result<Vec<Value>> {
    let proj_rows = projects(tracker_dir, machine_id, requested_device)?;
    let has_range = !from.is_empty() || !to.is_empty();
    let u = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);

    #[derive(Default)]
    struct ProjAgg {
        project_key: String,
        project_ref: String,
        total_tokens: u64,
        billable_total_tokens: u64,
        input_tokens: u64,
        output_tokens: u64,
        cached_input_tokens: u64,
        cache_creation_input_tokens: u64,
        reasoning_output_tokens: u64,
        conversation_count: u64,
        sources: BTreeMap<String, u64>,
    }

    let aggregate = |rows: &[Value], use_source_key: bool| -> Vec<Value> {
        let mut by_key: HashMap<String, ProjAgg> = HashMap::new();
        for r in rows {
            if has_range {
                let d = row_day_key(r, tz_ctx);
                if (!from.is_empty() && d.as_str() < from) || (!to.is_empty() && d.as_str() > to) {
                    continue;
                }
            }
            let src = r
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            let key = if use_source_key {
                src.clone()
            } else {
                r.get("project_key")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string()
            };
            let pref = if use_source_key {
                String::new()
            } else {
                r.get("project_ref")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let agg = by_key.entry(key.clone()).or_insert_with(|| ProjAgg {
                project_key: key,
                project_ref: pref.clone(),
                ..Default::default()
            });
            let tot = u(r, "total_tokens");
            let bill = r
                .get("billable_total_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(tot);
            agg.total_tokens += tot;
            agg.billable_total_tokens += bill;
            agg.input_tokens += u(r, "input_tokens");
            agg.output_tokens += u(r, "output_tokens");
            agg.cached_input_tokens += u(r, "cached_input_tokens");
            agg.cache_creation_input_tokens += u(r, "cache_creation_input_tokens");
            agg.reasoning_output_tokens += u(r, "reasoning_output_tokens");
            agg.conversation_count += u(r, "conversation_count");
            if agg.project_ref.is_empty() && !pref.is_empty() {
                agg.project_ref = pref;
            }
            *agg.sources.entry(src).or_insert(0) += tot;
        }
        let mut items: Vec<ProjAgg> = by_key.into_values().collect();
        items.sort_by(|a, b| b.billable_total_tokens.cmp(&a.billable_total_tokens));
        items.truncate(limit);
        items
            .into_iter()
            .map(|e| {
                let mut src_list: Vec<(String, u64)> = e.sources.into_iter().collect();
                src_list.sort_by(|a, b| b.1.cmp(&a.1));
                json!({
                    "project_key": e.project_key,
                    "project_ref": e.project_ref,
                    "total_tokens": e.total_tokens.to_string(),
                    "billable_total_tokens": e.billable_total_tokens.to_string(),
                    "input_tokens": e.input_tokens,
                    "output_tokens": e.output_tokens,
                    "cached_input_tokens": e.cached_input_tokens,
                    "cache_creation_input_tokens": e.cache_creation_input_tokens,
                    "reasoning_output_tokens": e.reasoning_output_tokens,
                    "conversation_count": e.conversation_count,
                    "sources": src_list.into_iter().map(|(s, t)| json!({ "source": s, "total_tokens": t })).collect::<Vec<_>>(),
                })
            })
            .collect()
    };

    let mut entries = aggregate(&proj_rows, false);
    if entries.is_empty() && proj_rows.is_empty() {
        let q_rows = queue::read_queue_rows(&tracker_dir.join("queue.jsonl"));
        entries = aggregate(&q_rows, true);
    }
    Ok(entries)
}

pub fn sessions(
    home: &Path,
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
    scan: bool,
) -> Result<Vec<Value>> {
    let dev = scope(tracker_dir, machine_id, requested_device)?;
    let local_cfg =
        journal::read_store(&tracker_dir.join("webdav").join("config.json"), json!({}))?;
    let dev_name = local_cfg
        .get("device_name")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(crate::paths::get_system_device_name);
    let mut all = Vec::new();
    if dev == "all" || dev == "local" || dev == machine_id {
        let local = crate::sessions::collect_sessions(home, tracker_dir, machine_id, scan)?;
        let snap = own_snapshot(tracker_dir, "sessions", &local, session_row_key)?;
        let orig_map: HashMap<String, Value> = local
            .into_iter()
            .filter_map(|r| {
                r.get("session_hash")
                    .and_then(|v| v.as_str())
                    .map(|k| k.to_string())
                    .map(|k| (k, r))
            })
            .collect();
        for mut r in snap {
            if let Some(sh) = r.get("session_hash").and_then(|v| v.as_str()) {
                if let Some(orig) = orig_map.get(sh) {
                    r = orig.clone();
                } else if let Some(o) = r.as_object_mut() {
                    o.insert("restored".to_string(), json!(true));
                }
            }
            if let Some(o) = r.as_object_mut() {
                o.insert("device".to_string(), json!(machine_id));
                o.insert("device_name".to_string(), json!(&dev_name));
            }
            all.push(r);
        }
    }
    for d in remote(tracker_dir, machine_id)? {
        if dev == "all" || dev == d.machine_id {
            let rname = d
                .info
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(&d.machine_id)
                .to_string();
            for mut r in d.sessions {
                if let Some(o) = r.as_object_mut() {
                    o.insert("device".to_string(), json!(&d.machine_id));
                    o.insert("device_name".to_string(), json!(&rname));
                    o.insert("remote".to_string(), json!(true));
                    o.insert("project_ref".to_string(), Value::Null);
                }
                all.push(r);
            }
        }
    }
    let pref = preferences(tracker_dir, machine_id)?;
    let aliases = pref.get("aliases").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    for r in &mut all {
        if let Some(pk) = r.get("project_key").and_then(|v| v.as_str()).map(str::to_string) {
            let aliased = fork_prefs::alias(&pk, &aliases);
            if let Some(o) = r.as_object_mut() {
                o.insert("project_key".to_string(), json!(aliased));
            }
        }
    }
    Ok(all)
}

pub fn devices(tracker_dir: &Path, machine_id: &str) -> Result<Vec<Value>> {
    let config = journal::read_store(&tracker_dir.join("webdav").join("config.json"), json!({}))?;
    let name = config
        .get("deviceName")
        .or_else(|| config.get("device_name"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(crate::paths::get_system_device_name);
    let platform = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        "linux"
    };
    let mut out = vec![json!({
        "id": machine_id,
        "name": name,
        "platform": platform,
        "local": true,
    })];
    for d in remote(tracker_dir, machine_id)? {
        if d.machine_id == machine_id {
            continue;
        }
        let mut info = d.info.as_object().cloned().unwrap_or_default();
        info.insert("id".to_string(), json!(d.machine_id));
        info.insert("local".to_string(), json!(false));
        out.push(Value::Object(info));
    }
    Ok(out)
}

pub fn device_usage(
    tracker_dir: &Path,
    machine_id: &str,
    from: &str,
    to: &str,
    tz_ctx: &TimeZoneContext,
    existing_snap: Option<&BucketSnapshot>,
) -> Result<Value> {
    let known = devices(tracker_dir, machine_id)?;
    let state = journal::read_store(&tracker_dir.join("webdav").join("state.json"), json!({}))?;
    let owned_snap;
    let snap = match existing_snap {
        Some(s) => s,
        None => {
            owned_snap = bucket_snapshot(tracker_dir, machine_id, None)?;
            &owned_snap
        }
    };
    let in_range = |row: &Value| {
        let day = row_day_key(row, tz_ctx);
        !day.is_empty()
            && (from.is_empty() || day.as_str() >= from)
            && (to.is_empty() || day.as_str() <= to)
    };
    let sum_rows = |rows: &[Value]| -> (u64, u64) {
        let mut tot = 0u64;
        let mut bill = 0u64;
        for r in rows {
            if !in_range(r) {
                continue;
            }
            let t = r.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let b = r
                .get("billable_total_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or(t);
            tot += t;
            bill += b;
        }
        (tot, bill)
    };

    let mut device_rows = Vec::new();
    for dev in &known {
        let did = dev.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let is_cur = dev.get("local").and_then(|v| v.as_bool()).unwrap_or(false);
        let merged = if is_cur {
            merged_buckets_for(snap, "local")?
        } else {
            merged_buckets_for(snap, did).unwrap_or_default()
        };
        let non_acct: Vec<Value> = merged
            .into_iter()
            .filter(|r| {
                let s = r.get("source").and_then(|v| v.as_str()).unwrap_or("");
                !is_account_level_source(s)
            })
            .collect();
        let (tot, bill) = sum_rows(&non_acct);
        let last_synced = if is_cur {
            state.get("last_success_at").cloned().unwrap_or(Value::Null)
        } else {
            dev.get("updated_at").cloned().unwrap_or(Value::Null)
        };
        device_rows.push(json!({
            "id": did,
            "machine_id": did,
            "device_name": dev.get("name").and_then(|v| v.as_str()).unwrap_or(did),
            "platform": dev.get("platform"),
            "isCurrent": is_cur,
            "last_synced_at": last_synced,
            "total_tokens": tot,
            "billable_total_tokens": bill,
        }));
    }

    let all_merged = merged_buckets_for(snap, "all")?;
    let mut by_acct: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for r in all_merged {
        let s = r
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if is_account_level_source(&s) && in_range(&r) {
            by_acct.entry(s).or_default().push(r);
        }
    }
    let acct_sources: Vec<Value> = by_acct
        .into_iter()
        .map(|(src, vals)| {
            let (tot, bill) = sum_rows(&vals);
            json!({ "source": src, "total_tokens": tot, "billable_total_tokens": bill })
        })
        .collect();

    Ok(json!({
        "device": snap.device,
        "current_device_id": machine_id,
        "devices": device_rows,
        "account_sources": acct_sources,
        "partial": state.get("last_failure").map(|v| !v.is_null()).unwrap_or(false)
            || state.get("partial").and_then(|v| v.as_bool()).unwrap_or(false),
        "last_failure": state.get("last_failure").cloned().unwrap_or(Value::Null),
    }))
}

pub fn fork_meta(tracker_dir: &Path, machine_id: &str, device: &str) -> Value {
    let state = journal::read_store(&tracker_dir.join("webdav").join("state.json"), json!({}))
        .unwrap_or_else(|_| json!({}));
    let partial = state.get("last_failure").map(|v| !v.is_null()).unwrap_or(false)
        || state.get("partial").and_then(|v| v.as_bool()).unwrap_or(false);
    let failed_devices: Vec<String> = state
        .get("imported")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter(|(_, v)| !v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true))
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default();
    json!({
        "machine_id": machine_id,
        "device": device,
        "partial": partial,
        "failed_devices": failed_devices,
    })
}

pub fn build_trend_payload(
    rows: &[Value],
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    bucket_minutes: i64,
    scope: &str,
    excluded_sources: &[String],
) -> Value {
    let step_ms = bucket_minutes.max(30) * 60 * 1000;
    let mut by_slot: BTreeMap<i64, (u64, u64, f64, u64)> = BTreeMap::new();
    let u = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    for r in rows {
        let Some(hs) = r.get("hour_start").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(dt) = DateTime::parse_from_rfc3339(hs) else {
            continue;
        };
        let ms = dt.timestamp_millis();
        if let Some(f) = from_ms {
            if ms < f {
                continue;
            }
        }
        if let Some(t) = to_ms {
            if ms > t {
                continue;
            }
        }
        let slot = ms - ms.rem_euclid(step_ms);
        let e = by_slot.entry(slot).or_insert((0, 0, 0.0, 0));
        let tot = u(r, "total_tokens");
        let bill = r
            .get("billable_total_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(tot);
        e.0 += tot;
        e.1 += bill;
        e.2 += compute_row_cost(r);
        e.3 += u(r, "conversation_count");
    }
    let data: Vec<Value> = by_slot
        .into_iter()
        .map(|(ms, (tot, bill, cost, conv))| {
            let iso = DateTime::<Utc>::from_timestamp_millis(ms)
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                .unwrap_or_default();
            json!({
                "timestamp": iso,
                "hour_start": iso,
                "total_tokens": tot,
                "billable_total_tokens": bill,
                "total_cost_usd": cost,
                "conversation_count": conv,
            })
        })
        .collect();
    json!({
        "scope": scope,
        "excluded_sources": excluded_sources,
        "bucket_minutes": bucket_minutes.max(30),
        "data": data,
    })
}
