use crate::journal;
use anyhow::{bail, Result};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use uuid::Uuid;

fn is_valid_action(action: &str) -> bool {
    matches!(
        action,
        "hide"
            | "unhide"
            | "project_alias_add"
            | "project_alias_remove"
            | "custom_price_set"
            | "custom_price_remove"
            | "expense_set"
            | "expense_remove"
    )
}

pub fn safe_text(value: Option<&str>, max_len: usize) -> Option<String> {
    let s = value?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("token=")
        || lower.contains("token:")
        || lower.contains("password=")
        || lower.contains("password:")
        || lower.contains("api_key=")
        || lower.contains("apikey=")
        || lower.contains("authorization:")
        || lower.contains("cookie:")
        || trimmed.contains("sk-")
        || trimmed.contains("ghp_")
        || trimmed.contains("github_pat_")
    {
        return None;
    }
    if lower.contains("://") && lower.contains('@') {
        if let Some(scheme_pos) = lower.find("://") {
            let after = &lower[scheme_pos + 3..];
            let slash = after.find('/').unwrap_or(after.len());
            if after[..slash].contains('@') {
                return None;
            }
        }
    }
    Some(trimmed.chars().take(max_len).collect())
}

fn is_word_dash(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn validate_and_sanitize_event(e: &Value) -> Result<Value> {
    let obj = e
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;
    let action = obj
        .get("action")
        .and_then(|v| v.as_str())
        .filter(|a| is_valid_action(a))
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;
    let target = safe_text(obj.get("target").and_then(|v| v.as_str()), 500)
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;
    let device = obj
        .get("device")
        .and_then(|v| v.as_str())
        .filter(|s| is_word_dash(s))
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .filter(|s| is_word_dash(s))
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;
    let seq = obj
        .get("seq")
        .and_then(|v| v.as_u64())
        .filter(|&n| n >= 1)
        .ok_or_else(|| anyhow::anyhow!("invalid preference event"))?;

    let p = obj.get("payload").and_then(|v| v.as_object());
    let mut clean_payload = Map::new();

    match action {
        "project_alias_add" => {
            let alias_to = safe_text(
                p.and_then(|m| m.get("alias_to")).and_then(|v| v.as_str()),
                500,
            )
            .ok_or_else(|| anyhow::anyhow!("invalid project alias"))?;
            clean_payload.insert("alias_to".to_string(), Value::String(alias_to));
        }
        "custom_price_set" => {
            let pmap = p.ok_or_else(|| anyhow::anyhow!("price requires source and model"))?;
            let source = safe_text(pmap.get("source").and_then(|v| v.as_str()), 120)
                .ok_or_else(|| anyhow::anyhow!("price requires source and model"))?;
            let model = safe_text(pmap.get("model").and_then(|v| v.as_str()), 150)
                .ok_or_else(|| anyhow::anyhow!("price requires source and model"))?;
            if target != format!("{source}:{model}") {
                bail!("price target mismatch");
            }
            clean_payload.insert("source".to_string(), Value::String(source));
            clean_payload.insert("model".to_string(), Value::String(model));
            for k in ["input", "output", "cache_read", "cache_write"] {
                let n = pmap
                    .get(k)
                    .and_then(|v| v.as_f64())
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .ok_or_else(|| anyhow::anyhow!("invalid price"))?;
                clean_payload.insert(k.to_string(), json!(n));
            }
        }
        "expense_set" => {
            let pmap = p.ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            let kind = pmap
                .get("kind")
                .and_then(|v| v.as_str())
                .filter(|k| matches!(*k, "subscription" | "api_consumption" | "topup"))
                .ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            let amount = pmap
                .get("amount")
                .and_then(|v| v.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 1e9)
                .ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            let currency = pmap
                .get("currency")
                .and_then(|v| v.as_str())
                .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
                .ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            let date = pmap
                .get("date")
                .and_then(|v| v.as_str())
                .filter(|d| {
                    let b = d.as_bytes();
                    b.len() == 10 && b[4] == b'-' && b[7] == b'-'
                })
                .ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            let provider = safe_text(pmap.get("provider").and_then(|v| v.as_str()), 120)
                .ok_or_else(|| anyhow::anyhow!("invalid expense"))?;
            clean_payload.insert("kind".to_string(), json!(kind));
            clean_payload.insert("amount".to_string(), json!(amount));
            clean_payload.insert("currency".to_string(), json!(currency));
            clean_payload.insert("date".to_string(), json!(date));
            clean_payload.insert("provider".to_string(), json!(provider));
            for k in ["note", "period_start", "period_end"] {
                if let Some(raw_v) = pmap.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    let cleaned = safe_text(Some(raw_v), 300)
                        .ok_or_else(|| anyhow::anyhow!("invalid expense metadata"))?;
                    clean_payload.insert(k.to_string(), json!(cleaned));
                }
            }
        }
        _ => {}
    }

    Ok(json!({
        "id": id,
        "device": device,
        "seq": seq,
        "action": action,
        "target": target,
        "payload": Value::Object(clean_payload),
    }))
}

fn format_micro_units(micros: i128) -> String {
    let whole = micros / 1_000_000;
    let frac = (micros % 1_000_000).abs();
    if frac == 0 {
        return whole.to_string();
    }
    let s = format!("{whole}.{frac:06}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn resolve(events: &[Value]) -> Result<Value> {
    let mut map: HashMap<String, Value> = HashMap::new();
    for e in events {
        let Ok(clean) = validate_and_sanitize_event(e) else {
            continue;
        };
        let action = clean["action"].as_str().unwrap_or("");
        let target = clean["target"].as_str().unwrap_or("");
        let family = if action.starts_with("project_alias") {
            "alias"
        } else if action.starts_with("custom_price") {
            "price"
        } else if action.starts_with("expense") {
            "expense"
        } else {
            "hidden"
        };
        let key = format!("{family}:{target}");
        let seq = clean["seq"].as_u64().unwrap_or(0);
        let tie = format!(
            "{}:{}",
            clean["device"].as_str().unwrap_or(""),
            clean["id"].as_str().unwrap_or("")
        );
        let replace = match map.get(&key) {
            None => true,
            Some(prior) => {
                let pseq = prior["seq"].as_u64().unwrap_or(0);
                let ptie = format!(
                    "{}:{}",
                    prior["device"].as_str().unwrap_or(""),
                    prior["id"].as_str().unwrap_or("")
                );
                seq > pseq || (seq == pseq && tie > ptie)
            }
        };
        if replace {
            map.insert(key, clean);
        }
    }

    let values: Vec<Value> = map.into_values().collect();
    let mut spending: BTreeMap<String, i128> = BTreeMap::new();
    let mut topups: BTreeMap<String, i128> = BTreeMap::new();

    for e in values
        .iter()
        .filter(|e| e.get("action").and_then(|v| v.as_str()) == Some("expense_set"))
    {
        let p = &e["payload"];
        let kind = p.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let cur = p.get("currency").and_then(|v| v.as_str()).unwrap_or("USD");
        let amt = p.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let micro = (amt * 1_000_000.0).round() as i128;
        let target_map = if kind == "topup" {
            &mut topups
        } else {
            &mut spending
        };
        *target_map.entry(cur.to_string()).or_insert(0) += micro;
    }

    let spending_obj: Map<String, Value> = spending
        .into_iter()
        .map(|(k, v)| (k, Value::String(format_micro_units(v))))
        .collect();
    let topups_obj: Map<String, Value> = topups
        .into_iter()
        .map(|(k, v)| (k, Value::String(format_micro_units(v))))
        .collect();

    let hidden: Vec<Value> = values
        .iter()
        .filter(|e| e.get("action").and_then(|v| v.as_str()) == Some("hide"))
        .filter_map(|e| e.get("target").cloned())
        .collect();

    let mut aliases = Map::new();
    for e in &values {
        if e.get("action").and_then(|v| v.as_str()) == Some("project_alias_add") {
            if let (Some(t), Some(a)) = (
                e.get("target").and_then(|v| v.as_str()),
                e.get("payload")
                    .and_then(|p| p.get("alias_to"))
                    .and_then(|v| v.as_str()),
            ) {
                aliases.insert(t.to_string(), Value::String(a.to_string()));
            }
        }
    }

    let prices: Vec<Value> = values
        .iter()
        .filter(|e| e.get("action").and_then(|v| v.as_str()) == Some("custom_price_set"))
        .filter_map(|e| e.get("payload").cloned())
        .collect();

    let expenses: Vec<Value> = values
        .iter()
        .filter(|e| e.get("action").and_then(|v| v.as_str()) == Some("expense_set"))
        .filter_map(|e| {
            let mut m = Map::new();
            m.insert("id".to_string(), e.get("target")?.clone());
            if let Some(p) = e.get("payload").and_then(|v| v.as_object()) {
                for (k, v) in p {
                    m.insert(k.clone(), v.clone());
                }
            }
            Some(Value::Object(m))
        })
        .collect();

    Ok(json!({
        "spending_by_currency": Value::Object(spending_obj),
        "topups_by_currency": Value::Object(topups_obj),
        "events": values,
        "hidden": hidden,
        "aliases": Value::Object(aliases),
        "prices": prices,
        "expenses": expenses,
    }))
}

pub fn local(tracker_dir: &Path) -> Result<Vec<Value>> {
    let saved = journal::read_store(&tracker_dir.join("fork-prefs.json"), json!([]))?;
    let recovered = journal::read_store(
        &tracker_dir.join("fork-history").join("wire-prefs.json"),
        json!([]),
    )?;
    let mut by_id: HashMap<String, Value> = HashMap::new();
    for arr in [recovered, saved] {
        if let Some(items) = arr.as_array() {
            for item in items {
                if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                    by_id.insert(id.to_string(), item.clone());
                }
            }
        }
    }
    Ok(by_id.into_values().collect())
}

pub fn append(
    tracker_dir: &Path,
    device: &str,
    input: &Value,
    remote_events: &[Value],
) -> Result<Value> {
    let file = tracker_dir.join("fork-prefs.json");
    let mut own = local(tracker_dir)?;
    let max_seq = own
        .iter()
        .chain(remote_events.iter())
        .filter_map(|e| e.get("seq").and_then(|v| v.as_u64()))
        .max()
        .unwrap_or(0);
    let mut obj = input
        .as_object()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("invalid preference input"))?;
    obj.insert("id".to_string(), json!(Uuid::new_v4().to_string()));
    obj.insert("device".to_string(), json!(device));
    obj.insert("seq".to_string(), json!(max_seq + 1));
    let event = validate_and_sanitize_event(&Value::Object(obj))?;
    own.push(event.clone());
    journal::write_store(&file, &Value::Array(own))?;
    Ok(event)
}

pub fn alias(key: &str, aliases: &Map<String, Value>) -> String {
    let mut cur = key.to_string();
    let mut seen = HashSet::new();
    while seen.insert(cur.clone()) {
        if let Some(next) = aliases.get(&cur).and_then(|v| v.as_str()) {
            if !next.is_empty() {
                cur = next.to_string();
                continue;
            }
        }
        break;
    }
    cur
}

pub fn project_identity(row: &Value, device: &str) -> String {
    if let Some(r) = safe_text(row.get("project_ref").and_then(|v| v.as_str()), 1000) {
        let is_abs_unix = r.starts_with('/');
        let has_win_slash = r.contains('\\');
        let is_drive = r.len() >= 2 && r.as_bytes()[1] == b':';
        if !is_abs_unix && !has_win_slash && !is_drive {
            let trimmed = r
                .trim_end_matches('/')
                .trim_end_matches(".git")
                .trim_end_matches('/');
            let norm = if let Some(rest) = trimmed.strip_prefix("git@") {
                if let Some((host, path)) = rest.split_once(':') {
                    format!("{host}/{path}")
                } else {
                    rest.to_string()
                }
            } else {
                trimmed
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .to_string()
            };
            if norm.contains('/') {
                let lower = norm.to_lowercase();
                return lower
                    .strip_prefix("github.com/")
                    .unwrap_or(&lower)
                    .to_string();
            }
        }
    }
    if let Some(pk) = row.get("project_key").and_then(|v| v.as_str()) {
        if pk.starts_with("git:") || pk.starts_with("local:") {
            return pk.to_string();
        }
    }
    let raw = row
        .get("project_ref")
        .or_else(|| row.get("project_key"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    let hex = hex::encode(&h.finalize()[..12]);
    format!("local:{device}:{hex}")
}
