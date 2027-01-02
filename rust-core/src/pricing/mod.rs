pub mod fork_costs;
pub mod fork_price_fixes;
pub mod matcher;

use crate::fs_util::atomic_write_bytes;
use crate::proxy::build_http_client;
use chrono::{Datelike, Timelike, Utc};
use matcher::{build_litellm_table, lookup_pricing, CuratedTable, LitellmTable, PriceRate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CURATED_JSON: &str = include_str!("../../../src/lib/pricing/curated-overrides.json");
const SEED_JSON: &str = include_str!("../../../src/lib/pricing/seed-snapshot.json");
const LITELLM_UPSTREAM_URL: &str =
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
const DEFAULT_CACHE_TTL_MS: u128 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CustomPrice {
    pub model: String,
    pub source: String,
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PricingInfo {
    pub status: String,
    pub source: Option<String>,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority_multiplier: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ultrafast_multiplier: Option<f64>,
}

pub struct PricingEngine {
    curated: CuratedTable,
    litellm: LitellmTable,
    source: String,
    version: String,
    updated_at: Option<String>,
    fetched_at: Option<String>,
    revision: u64,
    price_period: usize,
    custom_prices: Vec<CustomPrice>,
    negative_cache: HashSet<String>,
    positive_cache: HashMap<String, (String, PriceRate)>,
}

fn sha16(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())[..16].to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl PricingEngine {
    fn new() -> Self {
        let curated_val: Value = serde_json::from_str(CURATED_JSON).unwrap_or(Value::Null);
        let curated = CuratedTable::from_json(&curated_val);
        let seed_val: Map<String, Value> = serde_json::from_str(SEED_JSON).unwrap_or_default();
        let litellm = build_litellm_table(&seed_val);
        let version = sha16(SEED_JSON.as_bytes());
        let price_period = curated.price_change_times.iter().filter(|&&t| now_ms() >= t).count();
        Self {
            curated,
            litellm,
            source: "seed-snapshot:sync".to_string(),
            version,
            updated_at: None,
            fetched_at: None,
            revision: 1,
            price_period,
            custom_prices: Vec::new(),
            negative_cache: HashSet::new(),
            positive_cache: HashMap::new(),
        }
    }

    pub fn revision(&mut self) -> u64 {
        let now = now_ms();
        let p = self
            .curated
            .price_change_times
            .iter()
            .filter(|&&t| now >= t)
            .count();
        if p != self.price_period {
            self.price_period = p;
            self.revision += 1;
        }
        self.revision
    }

    pub fn set_custom_prices(&mut self, prices: Vec<CustomPrice>) {
        if self.custom_prices != prices {
            self.custom_prices = prices;
            self.revision += 1;
            self.negative_cache.clear();
            self.positive_cache.clear();
        }
    }

    pub fn apply_litellm_map(&mut self, raw: &Map<String, Value>, source: &str, fetched_at: Option<String>) {
        let table = build_litellm_table(raw);
        if table.rates.is_empty() {
            return;
        }
        let serialized = serde_json::to_vec(raw).unwrap_or_default();
        self.litellm = table;
        self.source = source.to_string();
        self.version = sha16(&serialized);
        self.updated_at = fetched_at.clone();
        if source == "upstream" {
            self.fetched_at = Some(chrono::Utc::now().to_rfc3339());
        }
        self.revision += 1;
        self.negative_cache.clear();
        self.positive_cache.clear();
    }

    pub fn status(&mut self) -> Value {
        let rev = self.revision();
        json!({
            "source": self.source,
            "version": self.version,
            "updated_at": self.updated_at,
            "revision": rev,
            "history_policy": "Saved ledger estimates retain their first observed price basis. Explicit re-estimation is available. Session analysis uses current rates. Provider-reported amounts and expenses are preserved.",
            "custom_prices": self.custom_prices,
        })
    }

    pub fn health(&mut self) -> Value {
        let rev = self.revision();
        let stale = self
            .fetched_at
            .as_deref()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| (Utc::now() - dt.with_timezone(&Utc)).num_hours() >= 24)
            .unwrap_or(false);
        let status = if stale {
            "stale"
        } else if self.fetched_at.is_some() {
            "fresh"
        } else {
            "cached"
        };
        json!({
            "source": self.source,
            "revision": rev,
            "fetched_at": self.fetched_at,
            "refreshing": false,
            "status": status,
            "known_models": self.litellm.rates.len(),
        })
    }

    pub fn get_model_pricing(&mut self, model: &str, source: Option<&str>, at_iso: Option<&str>) -> PriceRate {
        if model.is_empty() {
            return PriceRate::zero();
        }
        let source_l = source.map(|s| s.to_lowercase());
        if let Some(src) = &source_l {
            if let Some(cp) = self.custom_prices.iter().find(|p| p.model == model && p.source.eq_ignore_ascii_case(src)) {
                return PriceRate {
                    input: cp.input,
                    output: cp.output,
                    cache_read: cp.cache_read,
                    cache_write: cp.cache_write,
                    ..PriceRate::default()
                };
            }
        }

        let cache_key = match &source_l {
            Some(s) => format!("{s}\0{model}"),
            None => model.to_string(),
        };
        if self.negative_cache.contains(&cache_key) {
            return PriceRate::zero();
        }
        let mut rate = if let Some((_, cached)) = self.positive_cache.get(&cache_key) {
            cached.clone()
        } else {
            let res = lookup_pricing(model, &self.curated, Some(&self.litellm), source_l.as_deref());
            let Some(val) = res.value else {
                self.negative_cache.insert(cache_key);
                return PriceRate::zero();
            };
            let adjusted = with_catalog_price_schedule(&cache_key, &res.source, val, &self.curated);
            if self.positive_cache.len() >= 4096 {
                self.positive_cache.clear();
            }
            self.positive_cache.insert(cache_key, (res.source, adjusted.clone()));
            adjusted
        };

        let ts_ms = at_iso
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp_millis())
            .unwrap_or_else(now_ms);

        if let Some(pc) = &rate.price_change {
            if ts_ms >= pc.at_ms {
                if let Some(v) = pc.input {
                    rate.input = v;
                }
                if let Some(v) = pc.output {
                    rate.output = v;
                }
                if let Some(v) = pc.cache_read {
                    rate.cache_read = v;
                }
                if let Some(v) = pc.cache_write {
                    rate.cache_write = v;
                }
            }
        }
        if let Some(promo_end) = &rate.ultrafast_promotion_ends_at {
            if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(promo_end) {
                if ts_ms >= dt.timestamp_millis() {
                    rate.ultrafast_multiplier = rate.ultrafast_regular_multiplier;
                }
            }
        }
        rate
    }

    pub fn get_model_pricing_info(&mut self, model: &str, source: Option<&str>, at_iso: Option<&str>) -> PricingInfo {
        let source_l = source.map(|s| s.to_lowercase());
        if source_l.as_deref() == Some("cursor") {
            let trimmed = model.trim().to_lowercase();
            if trimmed == "grok-bot-default" || trimmed == "grok-bot-automation" || trimmed == "grok-bot-cua" {
                return PricingInfo {
                    status: "unpriced".to_string(),
                    source: Some("cursor_subscription".to_string()),
                    input: 0.0,
                    output: 0.0,
                    cache_read: 0.0,
                    cache_write: 0.0,
                    priority_multiplier: None,
                    ultrafast_multiplier: None,
                };
            }
        }
        if matches!(source_l.as_deref(), Some("lmstudio")) {
            return PricingInfo {
                status: "free".to_string(),
                source: Some("local_inference".to_string()),
                input: 0.0,
                output: 0.0,
                cache_read: 0.0,
                cache_write: 0.0,
                priority_multiplier: None,
                ultrafast_multiplier: None,
            };
        }
        if matches!(
            source_l.as_deref(),
            Some("pi-github-copilot" | "pi-copilot" | "prime-agent-github-copilot" | "prime-agent-copilot")
        ) {
            return PricingInfo {
                status: "free".to_string(),
                source: Some("subscription".to_string()),
                input: 0.0,
                output: 0.0,
                cache_read: 0.0,
                cache_write: 0.0,
                priority_multiplier: None,
                ultrafast_multiplier: None,
            };
        }
        if let Some(src) = &source_l {
            if let Some(cp) = self.custom_prices.iter().find(|p| p.model == model && p.source.eq_ignore_ascii_case(src)) {
                let positive = cp.input > 0.0 || cp.output > 0.0 || cp.cache_read > 0.0 || cp.cache_write > 0.0;
                return PricingInfo {
                    status: if positive { "priced" } else { "free" }.to_string(),
                    source: Some("custom".to_string()),
                    input: cp.input,
                    output: cp.output,
                    cache_read: cp.cache_read,
                    cache_write: cp.cache_write,
                    priority_multiplier: None,
                    ultrafast_multiplier: None,
                };
            }
        }

        let res = lookup_pricing(model, &self.curated, Some(&self.litellm), source_l.as_deref());
        let rate = self.get_model_pricing(model, source, at_iso);
        let status = if !res.hit {
            "unpriced"
        } else if rate.has_positive_rate() {
            "priced"
        } else {
            "free"
        };
        let src_out = if res.hit || res.source == "ambiguous" {
            Some(res.source)
        } else {
            None
        };
        PricingInfo {
            status: status.to_string(),
            source: src_out,
            input: rate.input,
            output: rate.output,
            cache_read: rate.cache_read,
            cache_write: rate.cache_write,
            priority_multiplier: rate.priority_multiplier,
            ultrafast_multiplier: rate.ultrafast_multiplier,
        }
    }
}

/// #1402 & #1418: LiteLLM catalog entries mirroring Gemini 3.6/3.7/3.8 Flash
/// or Hy4/Hy4-agent list rates inherit the curated schedule.
fn with_catalog_price_schedule(
    cache_key: &str,
    hit_source: &str,
    mut rate: PriceRate,
    curated: &CuratedTable,
) -> PriceRate {
    if !hit_source.starts_with("litellm:") {
        return rate;
    }
    let model = cache_key
        .split_once('\0')
        .map(|(_, m)| m)
        .unwrap_or(cache_key)
        .to_lowercase()
        .trim()
        .to_string();

    if (model == "hy4" || model == "hy4-agent" || model.ends_with("/hy4") || model.ends_with("/hy4-agent"))
        && !model.starts_with("local/")
        && !model.starts_with("unpriced/")
        && !model.starts_with("custom/")
        && !model.contains("cline-free/")
        && !model.contains("cline-pass/")
        && !model.contains("batch")
        && !model.contains("flex")
    {
        if let Some(base) = curated.exact.get("hy4") {
            let round10 = |x: f64| (x * 1e10).round() / 1e10;
            let mirrors_list = (rate.input - 0.833).abs() < 1e-6
                || (rate.input - round10(6.0 / 7.2)).abs() < 1e-6
                || (rate.input - 0.4167).abs() < 1e-6
                || (rate.input - round10(3.0 / 7.2)).abs() < 1e-6;
            if mirrors_list {
                rate.input = base.input;
                rate.output = base.output;
                rate.cache_read = base.cache_read;
                rate.cache_write = base.cache_write;
                rate.price_change = base.price_change.clone();
                return rate;
            }
        }
    }

    static RE_GEM3: OnceLock<regex::Regex> = OnceLock::new();
    if let Some(caps) = RE_GEM3
        .get_or_init(|| regex::Regex::new(r"(?:^|[^a-z0-9])(gemini-3[.-]([678])-flash)(.*)$").unwrap())
        .captures(&model)
    {
        let dot_key = format!("gemini-3.{}-flash", &caps[2]);
        if !model.starts_with("local/") && !model.starts_with("unpriced/") {
            if let Some(base) = curated.exact.get(&dot_key) {
                if (rate.input - base.input).abs() < 1e-9 && (rate.output - base.output).abs() < 1e-9 {
                    rate.price_change = base.price_change.clone();
                }
            }
        }
    }
    rate
}

static GLOBAL_PRICING: OnceLock<RwLock<PricingEngine>> = OnceLock::new();

pub fn global_pricing() -> &'static RwLock<PricingEngine> {
    GLOBAL_PRICING.get_or_init(|| RwLock::new(PricingEngine::new()))
}

pub fn load_cached_pricing(cache_path: &Path) {
    let Ok(raw_bytes) = fs::read(cache_path) else {
        return;
    };
    let Ok(parsed) = serde_json::from_slice::<Value>(&raw_bytes) else {
        return;
    };
    let fetched_at = parsed
        .get("_meta")
        .and_then(|m| m.get("fetchedAt"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    if let Some(map) = parsed.as_object() {
        let mut guard = global_pricing().write().unwrap();
        guard.apply_litellm_map(map, "disk-cache", fetched_at);
    }
}

pub async fn reload_pricing(tracker_dir: &Path, cache_path: &Path, force: bool) -> bool {
    if !force {
        if let Ok(meta) = fs::metadata(cache_path) {
            if let Ok(modified) = meta.modified() {
                if let Ok(age) = SystemTime::now().duration_since(modified) {
                    if age.as_millis() < DEFAULT_CACHE_TTL_MS {
                        load_cached_pricing(cache_path);
                        return true;
                    }
                }
            }
        }
    }
    let Ok(client) = build_http_client(tracker_dir, Duration::from_secs(15), true) else {
        load_cached_pricing(cache_path);
        return false;
    };
    let resp = match client.get(LITELLM_UPSTREAM_URL).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => {
            load_cached_pricing(cache_path);
            return false;
        }
    };
    let Ok(mut obj) = resp.json::<Map<String, Value>>().await else {
        load_cached_pricing(cache_path);
        return false;
    };
    let fetched_at = Utc::now().to_rfc3339();
    obj.insert("_meta".to_string(), json!({ "fetchedAt": fetched_at }));
    if let Ok(bytes) = serde_json::to_vec(&obj) {
        let _ = atomic_write_bytes(cache_path, &bytes);
    }
    let mut guard = global_pricing().write().unwrap();
    guard.apply_litellm_map(&obj, "upstream", Some(fetched_at));
    true
}

fn num_field(row: &Value, k: &str) -> f64 {
    row.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn is_deepseek_time_priced(model: &str) -> bool {
    let l = model.to_lowercase();
    ["deepseek-v4-flash", "deepseek-v4.1-flash", "deepseek-flash", "deepseek-v4-pro"]
        .iter()
        .any(|p| l.contains(p))
}

fn is_deepseek_off_peak(row: &Value) -> bool {
    if let Some(tier) = row.get("pricing_tier").and_then(|v| v.as_str()) {
        if tier == "off_peak" {
            return true;
        }
        if tier == "peak" {
            return false;
        }
    }
    let Some(hs) = row.get("hour_start").and_then(|v| v.as_str()) else {
        return false;
    };
    let Ok(dt) = chrono::DateTime::parse_from_rfc3339(hs) else {
        return false;
    };
    let utc = dt.with_timezone(&Utc);
    let ts_ms = utc.timestamp_millis();
    // 2026-08-22T16:00:00Z = 2026-08-23 00:00 Beijing time
    if ts_ms >= 1787414400000 {
        let bj = utc + chrono::Duration::hours(8);
        let wd = bj.weekday();
        if wd == chrono::Weekday::Sat || wd == chrono::Weekday::Sun {
            return true;
        }
    }
    let h = utc.hour();
    !((1..4).contains(&h) || (6..10).contains(&h))
}

pub fn reasoning_folds_into_output(source: &str) -> bool {
    matches!(
        source,
        "codex" | "acode" | "every-code" | "omo" | "cline" | "muse" | "free-pi"
    )
}

fn uses_openai_long_context(model: &str) -> bool {
    let m = model.to_lowercase();
    if m.contains("batch") || m.contains("flex") {
        return false;
    }
    m == "gpt-5.6"
        || m.contains("gpt-5.6-sol")
        || m.contains("gpt-6-astra")
        || m.contains("gpt-6-sol")
        || m.contains("gpt-6.1-sol")
        || m.contains("gpt-6.1-terra")
        || m.contains("gpt-6.2-astra")
        || m.contains("gpt-6-2-astra")
        || m.contains("gpt-6.2-sol")
        || m.contains("gpt-6-2-sol")
        || m.contains("gpt-6.3-astra")
        || m.contains("gpt-6-3-astra")
        || m.contains("gpt-6-luna-healthcare")
        || m.contains("gpt-6.2-cyber")
        || m.contains("gpt-6-2-cyber")
        || m.contains("gpt-6-cyber")
}

/// Strict `AGENTS.md §5` cost computation: NEVER uses `total_tokens`.
pub fn compute_row_cost(row: &Value) -> f64 {
    if let Some(frozen) = row.get("fork_estimated_cost_usd").and_then(|v| v.as_f64()) {
        if frozen.is_finite() && frozen >= 0.0 {
            return frozen;
        }
    }
    let source = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    if source == "grok" {
        let gm = model.to_lowercase();
        if gm.contains("build-free") || gm.contains("free-tier") || gm.ends_with("-free") {
            return 0.0;
        }
    }

    // Cost coverage for grok / cursor partial reported USD
    if matches!(source, "cursor" | "grok") {
        if let Some(cov) = row.get("cost_coverage").and_then(|v| v.as_object()) {
            if cov.get("version").and_then(|v| v.as_i64()) == Some(1) {
                let reported_usd = cov.get("reported_usd").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let missing_events = cov.get("missing_events").and_then(|v| v.as_i64()).unwrap_or(0);
                if missing_events <= 0 {
                    return reported_usd;
                }
                if let Some(unrep) = cov.get("unreported_tokens").and_then(|v| v.as_object()) {
                    let mut sub = json!({
                        "source": source,
                        "model": model,
                        "hour_start": row.get("hour_start").cloned().unwrap_or(Value::Null),
                        "timestamp": row.get("timestamp").cloned().unwrap_or(Value::Null),
                    });
                    for k in ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "reasoning_output_tokens"] {
                        let avail = num_field(row, k).max(0.0);
                        let req = unrep.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
                        sub.as_object_mut().unwrap().insert(k.to_string(), json!(avail.min(req)));
                    }
                    return reported_usd + compute_row_cost(&sub);
                }
            }
        }
    }

    // Custom Claude backend exclusion + Pi routed backends
    if let Some(parts) = row.get("backend_usage").and_then(|v| v.as_array()) {
        let base_src = source.split('@').next().unwrap_or(source);
        if base_src == "claude"
            && parts.iter().any(|p| {
                p.get("backend").and_then(|v| v.as_str()) == Some("custom")
                    && p.get("total_tokens").and_then(|v| v.as_f64()).unwrap_or(0.0) > 0.0
            })
        {
            let mut stripped = row.clone();
            if let Some(obj) = stripped.as_object_mut() {
                obj.remove("backend_usage");
                for p in parts {
                    if p.get("backend").and_then(|v| v.as_str()) == Some("custom") {
                        for k in ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "reasoning_output_tokens", "total_tokens"] {
                            let cur = obj.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                            let sub = p.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                            obj.insert(k.to_string(), json!((cur - sub).max(0.0)));
                        }
                    }
                }
            }
            return compute_row_cost(&stripped);
        }

        let routed: Vec<&Value> = parts
            .iter()
            .filter(|p| p.get("source").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()))
            .collect();
        if !routed.is_empty() {
            let mut rest = row.clone();
            if let Some(obj) = rest.as_object_mut() {
                obj.remove("backend_usage");
            }
            let mut routed_cost = 0.0;
            for part in routed {
                let mut part_row = rest.clone();
                if let Some(po) = part_row.as_object_mut() {
                    if let Some(ps) = part.get("source") {
                        po.insert("source".to_string(), ps.clone());
                    }
                    for k in ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "reasoning_output_tokens", "total_tokens"] {
                        let pv = part.get(k).cloned().unwrap_or(json!(0));
                        po.insert(k.to_string(), pv);
                        let cur = rest.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let sub = part.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                        rest.as_object_mut().unwrap().insert(k.to_string(), json!((cur - sub).max(0.0)));
                    }
                }
                routed_cost += compute_row_cost(&part_row);
            }
            let any_left = ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "reasoning_output_tokens"]
                .iter()
                .any(|k| num_field(&rest, k) > 0.0);
            return routed_cost + if any_left { compute_row_cost(&rest) } else { 0.0 };
        }
    }

    let source_l = source.to_lowercase();
    if matches!(
        source_l.as_str(),
        "lmstudio" | "pi-github-copilot" | "pi-copilot" | "prime-agent-github-copilot" | "prime-agent-copilot"
    ) {
        return 0.0;
    }

    if matches!(source, "grok" | "cline") {
        let rep = num_field(row, "total_cost_usd");
        if rep.is_finite() && rep > 0.0 {
            return rep;
        }
    }

    let at_iso = row
        .get("hour_start")
        .or_else(|| row.get("timestamp"))
        .and_then(|v| v.as_str());
    let mut pricing = global_pricing()
        .write()
        .unwrap()
        .get_model_pricing(model, Some(source), at_iso);
    if source_l != "acode" && is_deepseek_time_priced(model) && is_deepseek_off_peak(row) {
        pricing.input *= 0.5;
        pricing.output *= 0.5;
        pricing.cache_read *= 0.5;
        pricing.cache_write *= 0.5;
    }

    let folded = reasoning_folds_into_output(source);
    let inp = num_field(row, "input_tokens");
    let out = num_field(row, "output_tokens");
    let cached = num_field(row, "cached_input_tokens");
    let cw = num_field(row, "cache_creation_input_tokens");
    let reas = if folded { 0.0 } else { num_field(row, "reasoning_output_tokens") };

    let base_cost = (inp * pricing.input
        + out * pricing.output
        + cached * pricing.cache_read
        + cw * pricing.cache_write
        + reas * pricing.output)
        / 1_000_000.0;

    let long_ctx = uses_openai_long_context(model);
    let pri_mult = pricing.priority_multiplier.filter(|&m| m > 1.0);
    let ult_mult = pricing.ultrafast_multiplier.filter(|&m| m > 1.0);
    if !long_ctx && pri_mult.is_none() && ult_mult.is_none() {
        return base_cost;
    }

    let bounded = |field: &str, max_v: f64| num_field(row, field).clamp(0.0, max_v.max(0.0));
    let long_inp = bounded("long_context_input_tokens", inp);
    let long_cached = bounded("long_context_cached_input_tokens", cached);
    let long_cw = bounded("long_context_cache_creation_input_tokens", cw);
    let long_out = bounded("long_context_output_tokens", out);
    let long_reas = if folded {
        0.0
    } else {
        bounded("long_context_reasoning_output_tokens", reas)
    };
    let long_premium = if long_ctx {
        (long_inp * pricing.input
            + long_cached * pricing.cache_read
            + long_cw * pricing.cache_write
            + 0.5 * long_out * pricing.output
            + 0.5 * long_reas * pricing.output)
            / 1_000_000.0
    } else {
        0.0
    };

    let speed_cost = |prefix: &str, mult: Option<f64>| -> f64 {
        let Some(m) = mult else { return 0.0 };
        let ti = bounded(&format!("{prefix}input_tokens"), inp);
        let tc = bounded(&format!("{prefix}cached_input_tokens"), cached);
        let tcw = bounded(&format!("{prefix}cache_creation_input_tokens"), cw);
        let to = bounded(&format!("{prefix}output_tokens"), out);
        let tr = if folded { 0.0 } else { bounded(&format!("{prefix}reasoning_output_tokens"), reas) };
        let tb = (ti * pricing.input + tc * pricing.cache_read + tcw * pricing.cache_write + to * pricing.output + tr * pricing.output) / 1_000_000.0;
        let tl = if long_ctx {
            (bounded(&format!("{prefix}long_context_input_tokens"), ti.min(long_inp)) * pricing.input
                + bounded(&format!("{prefix}long_context_cached_input_tokens"), tc.min(long_cached)) * pricing.cache_read
                + bounded(&format!("{prefix}long_context_cache_creation_input_tokens"), tcw.min(long_cw)) * pricing.cache_write
                + 0.5 * bounded(&format!("{prefix}long_context_output_tokens"), to.min(long_out)) * pricing.output
                + 0.5 * bounded(&format!("{prefix}long_context_reasoning_output_tokens"), tr.min(long_reas)) * pricing.output)
                / 1_000_000.0
        } else {
            0.0
        };
        (m - 1.0) * (tb + tl)
    };

    base_cost + long_premium + speed_cost("priority_", pri_mult) + speed_cost("ultrafast_", ult_mult)
}

pub fn compute_row_tier_costs(row: &Value) -> (f64, f64, f64) {
    let total = compute_row_cost(row);
    let mut raw = row.clone();
    let had_frozen = raw
        .as_object_mut()
        .and_then(|o| o.remove("fork_estimated_cost_usd"))
        .is_some();
    if row.get("cost_coverage").is_some() {
        return (total, 0.0, 0.0);
    }
    let source = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
    let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let at_iso = row
        .get("hour_start")
        .or_else(|| row.get("timestamp"))
        .and_then(|v| v.as_str());
    let mut pricing = global_pricing()
        .write()
        .unwrap()
        .get_model_pricing(model, Some(source), at_iso);
    if source.to_lowercase() != "acode" && is_deepseek_time_priced(model) && is_deepseek_off_peak(row) {
        pricing.input *= 0.5;
        pricing.output *= 0.5;
        pricing.cache_read *= 0.5;
        pricing.cache_write *= 0.5;
    }
    let folded = reasoning_folds_into_output(source);
    let tier_abs = |prefix: &str, mult: Option<f64>| -> f64 {
        let has_cols = ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "reasoning_output_tokens"]
            .iter()
            .any(|s| num_field(row, &format!("{prefix}{s}")) > 0.0);
        if !has_cols {
            return 0.0;
        }
        let ti = num_field(row, &format!("{prefix}input_tokens")).clamp(0.0, num_field(row, "input_tokens"));
        let tc = num_field(row, &format!("{prefix}cached_input_tokens")).clamp(0.0, num_field(row, "cached_input_tokens"));
        let tcw = num_field(row, &format!("{prefix}cache_creation_input_tokens")).clamp(0.0, num_field(row, "cache_creation_input_tokens"));
        let to = num_field(row, &format!("{prefix}output_tokens")).clamp(0.0, num_field(row, "output_tokens"));
        let tr = if folded { 0.0 } else { num_field(row, &format!("{prefix}reasoning_output_tokens")).clamp(0.0, num_field(row, "reasoning_output_tokens")) };
        let base = (ti * pricing.input + tc * pricing.cache_read + tcw * pricing.cache_write + to * pricing.output + tr * pricing.output) / 1_000_000.0;
        base * mult.filter(|&m| m > 1.0).unwrap_or(1.0)
    };
    let mut pri = tier_abs("priority_", pricing.priority_multiplier);
    let mut ult = tier_abs("ultrafast_", pricing.ultrafast_multiplier);
    if had_frozen {
        let cur = compute_row_cost(&raw);
        let factor = if cur > 0.0 { total / cur } else { 0.0 };
        pri = (pri * factor).clamp(0.0, total);
        ult = (ult * factor).clamp(0.0, (total - pri).max(0.0));
    }
    ((total - pri - ult).max(0.0), pri, ult)
}
