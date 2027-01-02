pub mod keychain_refusal;

use crate::proxy::build_http_client;
use crate::proxy::build_loopback_client;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, RwLock};

pub const FORK_ANTIGRAVITY_QUOTA_SCOPE: &str = "gemini";
pub const FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE: &str =
    "Antigravity did not report Gemini quota. If the IDE is closed, launch it and refresh.";

const CACHE_TTL: Duration = Duration::from_secs(120);

struct CacheEntry {
    data: Value,
    fetched_at: Instant,
}

static CACHE: OnceLock<RwLock<HashMap<String, CacheEntry>>> = OnceLock::new();
static IN_FLIGHT: OnceLock<RwLock<HashMap<String, Arc<Notify>>>> = OnceLock::new();

fn cache_map() -> &'static RwLock<HashMap<String, CacheEntry>> {
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn inflight_map() -> &'static RwLock<HashMap<String, Arc<Notify>>> {
    IN_FLIGHT.get_or_init(|| RwLock::new(HashMap::new()))
}

pub async fn invalidate_cache() {
    cache_map().write().await.clear();
}

pub fn build_window(used_percent: f64, reset_at: Option<String>, limit_window_seconds: Option<u64>) -> Value {
    let clamped = used_percent.clamp(0.0, 100.0).round() as i64;
    let mut m = Map::new();
    m.insert("used_percent".to_string(), json!(clamped));
    if let Some(r) = reset_at {
        m.insert("reset_at".to_string(), json!(r));
    }
    if let Some(s) = limit_window_seconds {
        m.insert("limit_window_seconds".to_string(), json!(s));
    }
    Value::Object(m)
}

/// Apply Fork Gemini-only quota policy to Antigravity limits payload:
/// - Keeps 4-slot layout internally in `fetch_antigravity_limits`
/// - Publishes `quota_scope: "gemini"` with `primary_window = tertiary_window` (weekly)
///   and `secondary_window = quaternary_window` (5h), omitting 3p Claude/GPT completely.
pub fn present_antigravity_quota(limits: Value) -> Value {
    let Some(obj) = limits.as_object() else {
        return limits;
    };
    if obj.get("configured").and_then(|v| v.as_bool()) != Some(true)
        || obj.get("quota_scope").and_then(|v| v.as_str()) == Some(FORK_ANTIGRAVITY_QUOTA_SCOPE)
    {
        return limits;
    }

    let mut base = Map::new();
    base.insert("configured".to_string(), json!(true));
    for (k, v) in obj {
        if k != "configured"
            && k != "error"
            && !matches!(
                k.as_str(),
                "primary_window" | "secondary_window" | "tertiary_window" | "quaternary_window"
            )
        {
            base.insert(k.clone(), v.clone());
        }
    }
    base.insert(
        "quota_scope".to_string(),
        json!(FORK_ANTIGRAVITY_QUOTA_SCOPE),
    );

    if let Some(err) = obj.get("error").filter(|v| !v.is_null()) {
        base.insert("error".to_string(), err.clone());
        return Value::Object(base);
    }

    let tert = obj.get("tertiary_window").filter(|v| !v.is_null());
    let quat = obj.get("quaternary_window").filter(|v| !v.is_null());
    if tert.is_none() && quat.is_none() {
        base.insert(
            "error".to_string(),
            json!(FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE),
        );
        return Value::Object(base);
    }

    base.insert("error".to_string(), Value::Null);
    if let Some(w) = tert {
        base.insert("primary_window".to_string(), w.clone());
    }
    if let Some(w) = quat {
        base.insert("secondary_window".to_string(), w.clone());
    }
    Value::Object(base)
}

fn epoch_to_iso(sec_or_ms: f64) -> Option<String> {
    if !sec_or_ms.is_finite() || sec_or_ms <= 0.0 {
        return None;
    }
    let ms = if sec_or_ms < 10_000_000_000.0 {
        (sec_or_ms * 1000.0) as i64
    } else {
        sec_or_ms as i64
    };
    DateTime::<Utc>::from_timestamp_millis(ms).map(|dt| dt.to_rfc3339())
}

fn codex_window_to_json(w: &Value) -> Option<Value> {
    let obj = w.as_object()?;
    let pct = obj.get("used_percent").and_then(|v| v.as_f64())?;
    let reset = obj
        .get("reset_at")
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_f64().and_then(epoch_to_iso))
        })
        .or_else(|| {
            obj.get("reset_after_seconds").and_then(|v| v.as_f64()).map(|s| {
                let ts = Utc::now().timestamp() + s as i64;
                DateTime::<Utc>::from_timestamp(ts, 0)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_default()
            })
        });
    let lws = obj.get("limit_window_seconds").and_then(|v| v.as_u64());
    let mut out = build_window(pct, reset, lws);
    if let Some(reset_ts) = obj.get("reset_at").and_then(|v| v.as_i64()) {
        out.as_object_mut()
            .unwrap()
            .insert("reset_at_unix".to_string(), json!(reset_ts));
    }
    Some(out)
}

pub fn normalize_codex_rate_limit(rate_limit: &Value, now_ms: i64) -> Value {
    let primary = rate_limit.get("primary_window").and_then(codex_window_to_json);
    let secondary = rate_limit
        .get("secondary_window")
        .and_then(codex_window_to_json);
    let mut session = None;
    let mut weekly = None;
    for w in [&primary, &secondary].into_iter().flatten() {
        let sec = w.get("limit_window_seconds").and_then(|v| v.as_u64());
        if sec == Some(18000) && session.is_none() {
            session = Some(w.clone());
        } else if sec == Some(604800) && weekly.is_none() {
            weekly = Some(w.clone());
        }
    }
    let (p_win, s_win) = if session.is_none() && weekly.is_none() {
        (primary, secondary)
    } else {
        (session, weekly)
    };

    let mut expired = Vec::new();
    for (name, win) in [("primary_window", &p_win), ("secondary_window", &s_win)] {
        if let Some(w) = win {
            if let Some(rs) = w.get("reset_at").and_then(|v| v.as_str()) {
                if let Ok(dt) = DateTime::parse_from_rfc3339(rs) {
                    if dt.timestamp_millis() <= now_ms {
                        expired.push(json!(name));
                    }
                }
            }
        }
    }

    json!({
        "primary_window": p_win,
        "secondary_window": s_win,
        "expired_windows": expired,
    })
}

fn read_codex_auth(home: &Path) -> Option<(String, Option<String>)> {
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let bytes = fs::read(codex_home.join("auth.json")).ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    let token = val
        .get("tokens")
        .and_then(|t| t.get("access_token"))
        .or_else(|| val.get("access_token"))
        .or_else(|| val.get("OPENAI_API_KEY"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let acct = val
        .get("tokens")
        .and_then(|t| t.get("account_id"))
        .or_else(|| val.get("account_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some((token, acct))
}

async fn fetch_codex_limits(home: &Path, tracker_dir: &Path) -> Value {
    let Some((token, acct)) = read_codex_auth(home) else {
        return json!({ "configured": false });
    };
    let Ok(client) = build_http_client(tracker_dir, Duration::from_secs(12), false) else {
        return json!({ "configured": true, "error": "http client init failed" });
    };
    let mut req = client
        .get("https://chatgpt.com/backend-api/wham/usage")
        .bearer_auth(&token)
        .header("Accept", "application/json");
    if let Some(ref aid) = acct {
        req = req.header("ChatGPT-Account-Id", aid);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return json!({ "configured": true, "error": e.to_string() }),
    };
    let status = resp.status().as_u16();
    if matches!(status, 401 | 403 | 404) {
        return json!({
            "configured": true,
            "error": null,
            "upstream_status": status,
            "primary_window": Value::Null,
            "secondary_window": Value::Null,
            "credit_window": Value::Null,
        });
    }
    if !resp.status().is_success() {
        return json!({ "configured": true, "error": format!("Codex API returned {status}") });
    }
    let Ok(body) = resp.json::<Value>().await else {
        return json!({ "configured": true, "error": "Invalid Codex usage JSON" });
    };
    let norm = normalize_codex_rate_limit(
        body.get("rate_limit").unwrap_or(&Value::Null),
        Utc::now().timestamp_millis(),
    );
    let mut out = json!({
        "configured": true,
        "error": Value::Null,
        "upstream_status": status,
        "plan_type": body.get("plan_type").cloned().unwrap_or(Value::Null),
        "primary_window": norm["primary_window"].clone(),
        "secondary_window": norm["secondary_window"].clone(),
        "expired_windows": norm["expired_windows"].clone(),
        "credit_window": Value::Null,
    });
    if let Some(credits) = body.get("rate_limit_reset_credits") {
        if let Some(m) = out.as_object_mut() {
            m.insert("reset_credits".to_string(), credits.clone());
        }
    }
    out
}

/// Upstream #1393: read `body.usages` object first (`limit_7d`, `limit_5h`, `limit_month_total`)
/// so monthly plans don't get a false 0% weekly window from legacy `body.usage`.
pub fn normalize_kimi_usage_response(body: &Value) -> Value {
    let win_from_ratio = |entry: Option<&Value>| -> Option<Value> {
        let obj = entry?.as_object()?;
        let ratio = obj.get("used_ratio").and_then(|v| v.as_f64())?;
        let reset = obj
            .get("reset_time")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        Some(build_window(ratio * 100.0, reset, None))
    };

    let win_from_usage = |entry: Option<&Value>| -> Option<Value> {
        let obj = entry?.as_object()?;
        let limit = obj.get("limit").and_then(|v| v.as_f64())?;
        if limit <= 0.0 {
            return None;
        }
        let used = obj.get("used").and_then(|v| v.as_f64()).or_else(|| {
            obj.get("remaining")
                .and_then(|v| v.as_f64())
                .map(|r| limit - r)
        })?;
        let reset = obj
            .get("resetTime")
            .or_else(|| obj.get("reset_at"))
            .or_else(|| obj.get("resetAt"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        Some(build_window((used / limit) * 100.0, reset, None))
    };

    let (primary, secondary, tertiary) =
        if let Some(usages) = body.get("usages").and_then(|v| v.as_object()) {
            (
                win_from_ratio(usages.get("limit_7d")),
                win_from_ratio(usages.get("limit_5h")),
                win_from_ratio(usages.get("limit_month_total")),
            )
        } else {
            let first_lim = body
                .get("limits")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first());
            let detail = first_lim
                .and_then(|f| f.get("detail"))
                .filter(|v| v.is_object())
                .or(first_lim);
            (
                win_from_usage(body.get("usage")),
                win_from_usage(detail),
                win_from_usage(body.get("totalQuota")),
            )
        };

    json!({
        "membership_level": body.pointer("/user/membership/level").cloned().unwrap_or(Value::Null),
        "subscription_type": body.get("subType").cloned().unwrap_or(Value::Null),
        "parallel_limit": body.pointer("/parallel/limit").cloned().unwrap_or(Value::Null),
        "primary_window": primary,
        "secondary_window": secondary,
        "tertiary_window": tertiary,
    })
}

async fn fetch_kimi_limits(home: &Path, tracker_dir: &Path) -> Value {
    let cred_path = home.join(".kimi/credentials/kimi-code.json");
    let Ok(bytes) = fs::read(cred_path) else {
        return json!({ "configured": false });
    };
    let Ok(cred) = serde_json::from_slice::<Value>(&bytes) else {
        return json!({ "configured": false });
    };
    let Some(tok) = cred
        .get("access_token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json!({ "configured": false });
    };
    let Ok(client) = build_http_client(tracker_dir, Duration::from_secs(10), false) else {
        return json!({ "configured": true, "error": "http client init failed" });
    };
    let base_url = std::env::var("KIMI_CODE_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://api.kimi.com/coding/v1".to_string());
    let resp = match client
        .get(format!("{}/usages", base_url.trim_end_matches('/')))
        .bearer_auth(tok)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return json!({ "configured": true, "error": e.to_string() }),
    };
    if resp.status().as_u16() == 401 {
        return json!({ "configured": true, "error": "token_expired" });
    }
    if !resp.status().is_success() {
        return json!({ "configured": true, "error": format!("Kimi API returned {}", resp.status().as_u16()) });
    }
    let Ok(body) = resp.json::<Value>().await else {
        return json!({ "configured": true, "error": "Invalid Kimi JSON" });
    };
    let mut norm = normalize_kimi_usage_response(&body);
    if let Some(m) = norm.as_object_mut() {
        m.insert("configured".to_string(), json!(true));
        m.insert("error".to_string(), Value::Null);
    }
    norm
}

pub fn normalize_antigravity_response(body: &Value) -> Result<Value, String> {
    let user_status = body.get("userStatus");
    let configs = body
        .get("clientModelConfigs")
        .or_else(|| {
            user_status
                .and_then(|u| u.get("cascadeModelConfigData"))
                .and_then(|d| d.get("clientModelConfigs"))
        })
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Could not parse Antigravity quota: no quota models available.".to_string())?;

    struct AgModel {
        label: String,
        model_id: String,
        remaining: f64,
        reset_at: Option<String>,
    }

    let mut all = Vec::new();
    for c in configs {
        let Some(q) = c.get("quotaInfo") else {
            continue;
        };
        let Some(rem) = q.get("remainingFraction").and_then(|v| v.as_f64()) else {
            continue;
        };
        all.push(AgModel {
            label: c
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            model_id: c
                .pointer("/modelOrAlias/model")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            remaining: rem,
            reset_at: q
                .get("resetTime")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        });
    }
    if all.is_empty() {
        return Err("Could not parse Antigravity quota: no quota models available.".to_string());
    }

    let is_chat = |m: &AgModel| {
        let t = format!("{} {}", m.label, m.model_id).to_lowercase();
        !(t.contains("lite") || t.contains("autocomplete") || t.contains("tab_"))
    };
    let models: Vec<&AgModel> = {
        let c: Vec<&AgModel> = all.iter().filter(|m| is_chat(m)).collect();
        if c.is_empty() {
            all.iter().collect()
        } else {
            c
        }
    };

    let family = |m: &AgModel| {
        let t = format!("{} {}", m.label, m.model_id).to_lowercase();
        if t.contains("claude") {
            "claude"
        } else if t.contains("gemini") {
            "gemini"
        } else {
            "unknown"
        }
    };

    let claude: Vec<&&AgModel> = models.iter().filter(|m| family(m) == "claude").collect();
    let gemini: Vec<&&AgModel> = models.iter().filter(|m| family(m) == "gemini").collect();

    let pick_min = |list: &[&&AgModel]| {
        list.iter()
            .min_by(|a, b| a.remaining.total_cmp(&b.remaining))
            .map(|m| build_window(100.0 - m.remaining * 100.0, m.reset_at.clone(), None))
    };
    let pick_max = |list: &[&&AgModel]| {
        list.iter()
            .max_by(|a, b| a.remaining.total_cmp(&b.remaining))
            .map(|m| build_window(100.0 - m.remaining * 100.0, m.reset_at.clone(), None))
    };

    let email = user_status
        .and_then(|u| u.get("email"))
        .cloned()
        .unwrap_or(Value::Null);
    let plan = user_status
        .and_then(|u| u.pointer("/planStatus/planInfo"))
        .and_then(|pi| {
            pi.get("planDisplayName")
                .or_else(|| pi.get("displayName"))
                .or_else(|| pi.get("productName"))
                .or_else(|| pi.get("planName"))
                .or_else(|| pi.get("planShortName"))
        })
        .cloned()
        .unwrap_or(Value::Null);

    Ok(json!({
        "configured": true,
        "error": Value::Null,
        "account_email": email,
        "account_plan": plan,
        "primary_window": if !claude.is_empty() { pick_min(&claude) } else { pick_min(&models.iter().collect::<Vec<_>>()) },
        "secondary_window": if !claude.is_empty() { pick_max(&claude) } else { None },
        "tertiary_window": pick_min(&gemini),
        "quaternary_window": pick_max(&gemini),
    }))
}

async fn fetch_antigravity_limits(home: &Path) -> Value {
    let daemon_dir = home.join(".gemini/antigravity/daemon");
    let mut hub_records: Vec<(Option<u16>, Option<u16>, String)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&daemon_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("hub_") && name.ends_with(".json") {
                if let Ok(v) = fs::read(e.path())
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .ok_or(())
                {
                    let csrf = v
                        .get("csrfToken")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if csrf.is_empty() {
                        continue;
                    }
                    let hp = v.get("httpPort").and_then(|x| x.as_u64()).map(|p| p as u16);
                    let hsp = v.get("httpsPort").and_then(|x| x.as_u64()).map(|p| p as u16);
                    hub_records.push((hp, hsp, csrf));
                }
            }
        }
    }

    if let Ok(loopback) = build_loopback_client(Duration::from_secs(4)) {
        for (hp, hsp, csrf) in hub_records {
            let mut candidates = Vec::new();
            if let Some(p) = hsp {
                candidates.push(format!("https://127.0.0.1:{p}"));
            }
            if let Some(p) = hp {
                candidates.push(format!("http://127.0.0.1:{p}"));
            }
            for base in candidates {
                let url = format!("{base}/exa.language_server_pb.LanguageServerService/GetUserStatus");
                if let Ok(resp) = loopback
                    .post(&url)
                    .header("X-Codeium-Csrf-Token", &csrf)
                    .header("Connect-Protocol-Version", "1")
                    .json(&json!({ "metadata": { "ideName": "antigravity" } }))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.json::<Value>().await {
                            if let Ok(raw) = normalize_antigravity_response(&body) {
                                return present_antigravity_quota(raw);
                            }
                        }
                    }
                }
            }
        }
    }

    let agy_dir = home.join(".gemini/antigravity");
    if !agy_dir.is_dir() {
        return json!({ "configured": false });
    }
    present_antigravity_quota(json!({
        "configured": true,
        "error": FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE,
    }))
}

async fn fetch_zcode_limits(home: &Path, tracker_dir: &Path) -> Value {
    let manual_key = std::env::var("ZCODE_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            fs::read(tracker_dir.join("zcode-api-key.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|v| {
                    v.get("api_key")
                        .or_else(|| v.get("apiKey"))
                        .and_then(|s| s.as_str())
                        .map(str::to_string)
                })
        });
    let zcode_dir = home.join(".zcode");
    if manual_key.is_none() && !zcode_dir.is_dir() {
        return json!({ "configured": false });
    }

    if let Some(key) = manual_key {
        if let Ok(client) = build_http_client(tracker_dir, Duration::from_secs(10), false) {
            if let Ok(resp) = client
                .get("https://api.z.ai/api/coding-plan/quota")
                .bearer_auth(key.trim())
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<Value>().await {
                        return json!({
                            "configured": true,
                            "error": Value::Null,
                            "raw": body,
                        });
                    }
                }
            }
        }
    }

    let creds = fs::read_to_string(zcode_dir.join("credentials.json")).unwrap_or_default();
    if creds.contains("enc:v2:os") {
        return json!({
            "configured": true,
            "error": "ZCode 4.x encrypts credentials in the OS keychain and cannot be read automatically. Paste a Coding Plan API key below to track quota.",
            "auth_error": true,
        });
    }
    json!({ "configured": false })
}

async fn fetch_claude_limits(home: &Path, tracker_dir: &Path) -> Value {
    let cred_path = home.join(".claude/.credentials.json");
    let token_opt = fs::read(&cred_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            v.pointer("/claudeAiOauth/accessToken")
                .or_else(|| v.get("accessToken"))
                .and_then(|s| s.as_str())
                .map(str::to_string)
        });
    let Some(token) = token_opt else {
        return json!({ "configured": false });
    };
    let Ok(client) = build_http_client(tracker_dir, Duration::from_secs(10), false) else {
        return json!({ "configured": true, "error": "http client init failed" });
    };
    match client
        .get("https://api.anthropic.com/api/oauth/usage")
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => match r.json::<Value>().await {
            Ok(body) => {
                let five_h = body.get("five_hour").and_then(|w| {
                    let u = w.get("utilization").and_then(|v| v.as_f64())?;
                    let res = w.get("resets_at").and_then(|v| v.as_str()).map(str::to_string);
                    Some(build_window(u, res, Some(18000)))
                });
                let seven_d = body.get("seven_day").and_then(|w| {
                    let u = w.get("utilization").and_then(|v| v.as_f64())?;
                    let res = w.get("resets_at").and_then(|v| v.as_str()).map(str::to_string);
                    Some(build_window(u, res, Some(604800)))
                });
                json!({
                    "configured": true,
                    "error": Value::Null,
                    "primary_window": seven_d,
                    "secondary_window": five_h,
                })
            }
            Err(e) => json!({ "configured": true, "error": e.to_string() }),
        },
        Ok(r) => json!({ "configured": true, "error": format!("Claude API returned {}", r.status().as_u16()) }),
        Err(e) => json!({ "configured": true, "error": e.to_string() }),
    }
}

pub async fn get_usage_limits(
    home: &Path,
    tracker_dir: &Path,
    hidden_providers: &[String],
    refresh: bool,
) -> Result<Value> {
    let hidden: HashSet<&str> = hidden_providers.iter().map(String::as_str).collect();
    let sel_key = {
        let mut h = Sha256::new();
        for s in hidden_providers {
            h.update(s.as_bytes());
            h.update(b",");
        }
        hex::encode(h.finalize())[..16].to_string()
    };

    if !refresh {
        if let Some(hit) = cache_map().read().await.get(&sel_key) {
            if hit.fetched_at.elapsed() < CACHE_TTL {
                return Ok(hit.data.clone());
            }
        }
    }

    // Single-flight join
    loop {
        let existing = inflight_map().read().await.get(&sel_key).cloned();
        if let Some(notify) = existing {
            notify.notified().await;
            if let Some(hit) = cache_map().read().await.get(&sel_key) {
                return Ok(hit.data.clone());
            }
        } else {
            break;
        }
    }

    let notify = Arc::new(Notify::new());
    inflight_map()
        .write()
        .await
        .insert(sel_key.clone(), notify.clone());

    let res = async {
        let hidden_sentinel = json!({ "configured": false, "hidden": true });
        let (codex, claude, antigravity, zcode, kimi) = tokio::join!(
            async {
                if hidden.contains("codex") {
                    hidden_sentinel.clone()
                } else {
                    fetch_codex_limits(home, tracker_dir).await
                }
            },
            async {
                if hidden.contains("claude") {
                    hidden_sentinel.clone()
                } else {
                    fetch_claude_limits(home, tracker_dir).await
                }
            },
            async {
                if hidden.contains("antigravity") {
                    hidden_sentinel.clone()
                } else {
                    fetch_antigravity_limits(home).await
                }
            },
            async {
                if hidden.contains("zcode") {
                    hidden_sentinel.clone()
                } else {
                    fetch_zcode_limits(home, tracker_dir).await
                }
            },
            async {
                if hidden.contains("kimi") {
                    hidden_sentinel.clone()
                } else {
                    fetch_kimi_limits(home, tracker_dir).await
                }
            }
        );

        let unconfigured = json!({ "configured": false });
        let payload = json!({
            "fetched_at": Utc::now().to_rfc3339(),
            "codex": codex,
            "claude": claude,
            "antigravity": antigravity,
            "zcode": zcode,
            "kimi": kimi,
            "cursor": unconfigured,
            "gemini": unconfigured,
            "copilot": unconfigured,
            "kiro": unconfigured,
            "qoder": unconfigured,
            "qoderCn": unconfigured,
            "deepseek": unconfigured,
            "trae": unconfigured,
            "workbuddy": unconfigured,
            "customCredits": unconfigured,
        });

        cache_map().write().await.insert(
            sel_key.clone(),
            CacheEntry {
                data: payload.clone(),
                fetched_at: Instant::now(),
            },
        );
        Ok::<Value, anyhow::Error>(payload)
    }
    .await;

    inflight_map().write().await.remove(&sel_key);
    notify.notify_waiters();
    res
}
