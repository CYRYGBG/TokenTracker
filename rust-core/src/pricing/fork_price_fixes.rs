use crate::pricing::global_pricing;
use serde_json::Value;

pub struct PriceCorrection {
    pub id: &'static str,
    pub prefix_a: &'static str,
    pub prefix_b: &'static str,
}

pub const CORRECTIONS: &[PriceCorrection] = &[PriceCorrection {
    id: "2026-12-21-official-glm-rates",
    prefix_a: "glm-5.4",
    prefix_b: "glm-5.3-flashx",
}];

fn model_key(model: &str) -> String {
    model
        .trim()
        .to_lowercase()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

pub fn correction_ids(model: &str) -> Vec<&'static str> {
    let key = model_key(model);
    CORRECTIONS
        .iter()
        .filter(|c| {
            key == c.prefix_a
                || key.starts_with(&format!("{}-", c.prefix_a))
                || key == c.prefix_b
                || key.starts_with(&format!("{}-", c.prefix_b))
        })
        .map(|c| c.id)
        .collect()
}

pub fn has_rate(row: &Value) -> bool {
    let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let source = row.get("source").and_then(|v| v.as_str());
    let at = row
        .get("hour_start")
        .or_else(|| row.get("timestamp"))
        .and_then(|v| v.as_str());
    let info = global_pricing()
        .write()
        .unwrap()
        .get_model_pricing_info(model, source, at);
    info.status == "priced"
}

pub fn ledger_pending(saved: &Value, row: &Value) -> bool {
    let Some(obj) = saved.as_object() else {
        return false;
    };
    let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let applied: Vec<&str> = obj
        .get("fixes")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    if correction_ids(model)
        .iter()
        .any(|id| !applied.contains(id))
    {
        return true;
    }
    let lacked_rate = match obj.get("priced").and_then(|v| v.as_bool()) {
        None => obj.get("cost").and_then(|v| v.as_f64()).unwrap_or(-1.0) == 0.0,
        Some(false) => true,
        Some(true) => false,
    };
    lacked_rate && has_rate(row)
}

pub fn ledger_mark(saved: Option<&Value>, row: &Value) -> (bool, Vec<String>) {
    let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
    let mut fixes: Vec<String> = saved
        .and_then(|s| s.get("fixes"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    for id in correction_ids(model) {
        if !fixes.iter().any(|x| x == id) {
            fixes.push(id.to_string());
        }
    }
    (has_rate(row), fixes)
}
