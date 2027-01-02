use crate::fork_view::{
    aggregate_by_day, bucket_snapshot, build_model_breakdown_payload,
    build_project_usage_summary_entries, build_usage_summary_payload, device_usage,
    filter_rows_by_usage_scope, fork_meta, merged_buckets_for,
};
use crate::queue::TimeZoneContext;
use anyhow::Result;
use chrono::Utc;
use serde_json::{json, Value};
use std::path::Path;

fn spread_meta(mut payload: Value, meta: &Value) -> Value {
    if let (Some(p), Some(m)) = (payload.as_object_mut(), meta.as_object()) {
        for (k, v) in m {
            p.insert(k.clone(), v.clone());
        }
    }
    payload
}

pub fn build_fork_report(
    tracker_dir: &Path,
    machine_id: &str,
    requested_device: Option<&str>,
    scope_param: &str,
    from: &str,
    to: &str,
    prev_from: &str,
    prev_to: &str,
    tz_ctx: &TimeZoneContext,
    limit: usize,
) -> Result<(Value, Value)> {
    let snap = bucket_snapshot(tracker_dir, machine_id, requested_device)?;
    let data_rev = snap.revision.clone();
    let current_device = snap.device.clone();
    let merged = merged_buckets_for(&snap, &current_device)?;
    let (scoped_rows, excluded_sources) = filter_rows_by_usage_scope(&merged, scope_param);
    let device_payload = device_usage(tracker_dir, machine_id, from, to, tz_ctx, Some(&snap))?;

    let all_daily = aggregate_by_day(&scoped_rows, tz_ctx);
    let summary = build_usage_summary_payload(
        &all_daily,
        from,
        to,
        scope_param,
        &excluded_sources,
        tz_ctx,
        Some(&data_rev),
    );
    let previous = build_usage_summary_payload(
        &all_daily,
        prev_from,
        prev_to,
        scope_param,
        &excluded_sources,
        tz_ctx,
        Some(&data_rev),
    );
    let breakdown = build_model_breakdown_payload(
        &scoped_rows,
        from,
        to,
        tz_ctx,
        scope_param,
        &excluded_sources,
        Some(&data_rev),
    );
    let daily_rows: Vec<Value> = all_daily
        .iter()
        .filter(|d| (from.is_empty() || d.day.as_str() >= from) && (to.is_empty() || d.day.as_str() <= to))
        .map(|d| d.to_json())
        .collect();
    let daily = json!({
        "from": from,
        "to": to,
        "scope": scope_param,
        "excluded_sources": excluded_sources,
        "data": daily_rows,
        "data_revision": data_rev,
    });
    let proj_entries = build_project_usage_summary_entries(
        tracker_dir,
        machine_id,
        requested_device,
        from,
        to,
        tz_ctx,
        limit,
    )?;
    let projects = json!({
        "generated_at": Utc::now().to_rfc3339(),
        "entries": proj_entries,
    });

    let meta = fork_meta(tracker_dir, machine_id, &current_device);
    let report = json!({
        "scope": scope_param,
        "excluded_sources": excluded_sources,
        "summary": spread_meta(summary, &meta),
        "previous": spread_meta(previous, &meta),
        "daily": spread_meta(daily, &meta),
        "breakdown": spread_meta(breakdown, &meta),
        "projects": spread_meta(projects, &meta),
        "devices": device_payload,
    });
    Ok((report, meta))
}
