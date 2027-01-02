use crate::journal;
use crate::pricing::{compute_row_cost, fork_price_fixes, global_pricing};
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

fn sha256_hex(s: &str) -> String {
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    hex::encode(h.finalize())
}

pub fn capture_frozen_costs(
    tracker_dir: &Path,
    rows: Vec<Value>,
    reestimate: bool,
) -> Result<Vec<Value>> {
    let file = tracker_dir.join("fork-cost-basis.json");
    let mut out_rows = Vec::with_capacity(rows.len());

    journal::update_store(&file, Value::Object(Map::new()), |mut basis| {
        let basis_map = basis
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("fork-cost-basis is not an object"))?;
        let pricing_version = global_pricing()
            .write()
            .unwrap()
            .status()
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("bundled-seed")
            .to_string();

        for row in &rows {
            if row.get("kind").is_some_and(|v| !v.is_null()) {
                out_rows.push(row.clone());
                continue;
            }
            if !reestimate
                && row
                    .get("fork_estimated_cost_usd")
                    .and_then(|v| v.as_f64())
                    .is_some_and(f64::is_finite)
            {
                out_rows.push(row.clone());
                continue;
            }

            let device = row.get("device").and_then(|v| v.as_str()).unwrap_or("local");
            let source = row.get("source").and_then(|v| v.as_str()).unwrap_or("");
            let model = row.get("model").and_then(|v| v.as_str()).unwrap_or("");
            let hour_start = row.get("hour_start").and_then(|v| v.as_str()).unwrap_or("");
            let key = format!("{device}|{source}|{model}|{hour_start}");

            let mut raw = row.clone();
            if let Some(o) = raw.as_object_mut() {
                o.remove("fork_estimated_cost_usd");
                o.remove("fork_price_version");
                o.remove("fork_price_observed_at");
            }
            let signature = sha256_hex(&serde_json::to_string(&raw)?);
            let saved_opt = basis_map.get(&key).cloned();
            let needs_update = reestimate
                || saved_opt.as_ref().is_none_or(|s| {
                    s.get("signature").and_then(|v| v.as_str()) != Some(signature.as_str())
                        || fork_price_fixes::ledger_pending(s, &raw)
                });

            if needs_update {
                let cost = compute_row_cost(&raw);
                let (priced, fixes) = fork_price_fixes::ledger_mark(saved_opt.as_ref(), &raw);
                basis_map.insert(
                    key.clone(),
                    json!({
                        "signature": signature,
                        "cost": cost,
                        "version": pricing_version,
                        "at": Utc::now().to_rfc3339(),
                        "priced": priced,
                        "fixes": fixes,
                    }),
                );
            }

            let entry = &basis_map[&key];
            let mut enriched = row.clone();
            if let Some(o) = enriched.as_object_mut() {
                o.insert(
                    "fork_estimated_cost_usd".to_string(),
                    entry.get("cost").cloned().unwrap_or(json!(0.0)),
                );
                o.insert(
                    "fork_price_version".to_string(),
                    entry.get("version").cloned().unwrap_or(json!("bundled-seed")),
                );
                o.insert(
                    "fork_price_observed_at".to_string(),
                    entry.get("at").cloned().unwrap_or(Value::Null),
                );
            }
            out_rows.push(enriched);
        }
        Ok(basis)
    })?;

    Ok(out_rows)
}

pub fn invalidate(tracker_dir: &Path) {
    let base = tracker_dir.join("fork-cost-basis.json");
    let _ = crate::fs_util::remove_file_retry(&base);
    let _ = crate::fs_util::remove_file_retry(&crate::journal::journal_path_for(&base));
}
