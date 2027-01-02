use crate::collectors::{run_sync_pass, SyncOptions};
use crate::fork_backup;
use crate::fork_health;
use crate::fork_prefs;
use crate::fork_reports;
use crate::fork_view;
use crate::fs_util::atomic_write_bytes;
use crate::journal;
use crate::limits;
use crate::paths::{get_or_create_machine_id, get_system_device_name, resolve_dashboard_dir};
use crate::pricing::{compute_row_cost, fork_costs, global_pricing, reload_pricing};
use crate::proxy::{
    invalidate_system_proxy_cache, normalize_proxy_config, read_persisted_proxy_raw,
    resolve_effective_proxy,
};
use crate::queue::{row_day_key, TimeZoneContext};
use crate::session_sync;
use crate::sync_store;
use crate::webdav;
use anyhow::Result;
use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::Router;
use chrono::Utc;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    pub home: PathBuf,
    pub tracker_dir: PathBuf,
    pub machine_id: String,
    pub auth_token: String,
    pub dashboard_dir: Option<PathBuf>,
    pub webdav_lock: Arc<Mutex<()>>,
}

fn json_with_meta(status: StatusCode, mut body: Value, fork_meta: Option<&Value>) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    headers.insert(
        header::HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );

    if let Some(meta) = fork_meta {
        let dev = meta.get("device").and_then(|v| v.as_str()).unwrap_or("");
        let mid = meta
            .get("machine_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let is_local = dev == "local" || dev == mid;
        let partial = meta
            .get("partial")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        headers.insert(
            header::HeaderName::from_static("x-tokentracker-account-view"),
            HeaderValue::from_static(if is_local { "0" } else { "1" }),
        );
        headers.insert(
            header::HeaderName::from_static("x-tokentracker-account-fallback"),
            HeaderValue::from_static(if is_local {
                "fork-local"
            } else {
                "fork-webdav"
            }),
        );
        headers.insert(
            header::HeaderName::from_static("x-tokentracker-sync-partial"),
            HeaderValue::from_static(if partial { "1" } else { "0" }),
        );

        if let (Some(b), Some(m)) = (body.as_object_mut(), meta.as_object()) {
            for (k, v) in m {
                b.insert(k.clone(), v.clone());
            }
        }
    }

    (status, headers, serde_json::to_string(&body).unwrap_or_default()).into_response()
}

fn tz_from_params(params: &HashMap<String, String>) -> TimeZoneContext {
    let time_zone = params
        .get("tz")
        .or_else(|| params.get("timezone"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let offset_minutes = params
        .get("tz_offset_minutes")
        .and_then(|s| s.parse::<i32>().ok());
    TimeZoneContext {
        time_zone,
        offset_minutes,
    }
}

fn req_device(params: &HashMap<String, String>) -> Option<&str> {
    params
        .get("device")
        .or_else(|| params.get("device_id"))
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}

fn is_authorized(headers: &HeaderMap, state: &AppState) -> bool {
    let header_tok = headers
        .get("x-tokentracker-local-auth")
        .or_else(|| headers.get("x-tokentracker-token"))
        .or_else(|| headers.get("x-local-auth"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if let Some(t) = header_tok {
        if t == state.auth_token {
            return true;
        }
    }
    if let Some(auth) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(bearer) = auth.strip_prefix("Bearer ") {
            if bearer.trim() == state.auth_token {
                return true;
            }
        }
    }
    // Loopback native/CLI calls without Origin header remain permitted when Host is loopback
    headers.get(header::ORIGIN).is_none()
}

async fn host_guard(req: Request<Body>, next: Next) -> Response {
    if let Some(host) = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()) {
        let host_only = host
            .trim_start_matches('[')
            .split(']')
            .next()
            .unwrap_or(host)
            .split(':')
            .next()
            .unwrap_or("")
            .to_lowercase();
        let allowed = host_only == "localhost"
            || host_only == "127.0.0.1"
            || host_only == "::1"
            || host_only.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !allowed {
            return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
        }
    }
    next.run(req).await
}

async fn handle_health() -> Response {
    json_with_meta(
        StatusCode::OK,
        json!({ "ok": true, "engine": "rust", "version": env!("CARGO_PKG_VERSION") }),
        None,
    )
}

async fn handle_local_auth(State(st): State<Arc<AppState>>) -> Response {
    json_with_meta(
        StatusCode::OK,
        json!({
            "token": st.auth_token,
            "serverVersion": env!("CARGO_PKG_VERSION"),
        }),
        None,
    )
}

async fn handle_runtime_config() -> Response {
    let descriptor = json!({
        "baseUrl": Value::Null,
        "anonKey": Value::Null,
        "dashboardUrl": Value::Null,
        "configurationError": Value::Null,
    });
    let body = format!("window.__TOKENTRACKER_RUNTIME_CONFIG__={descriptor};");
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::HeaderName::from_static("x-content-type-options"), "nosniff"),
        ],
        body,
    )
        .into_response()
}

async fn handle_usage_revision(State(st): State<Arc<AppState>>) -> Response {
    let rev = fork_view::revision(&st.tracker_dir);
    json_with_meta(StatusCode::OK, json!({ "revision": rev }), None)
}

async fn handle_machine_id(State(st): State<Arc<AppState>>) -> Response {
    json_with_meta(
        StatusCode::OK,
        json!({
            "machineId": st.machine_id,
            "deviceName": get_system_device_name(),
        }),
        None,
    )
}

async fn handle_usage_summary(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let daily = fork_view::aggregate_by_day(&scoped, &tz);
            let payload = fork_view::build_usage_summary_payload(
                &daily,
                from,
                to,
                scope_param,
                &excluded,
                &tz,
                Some(&rev),
            );
            json_with_meta(StatusCode::OK, payload, Some(&meta))
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_daily(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let daily: Vec<Value> = fork_view::aggregate_by_day(&scoped, &tz)
                .into_iter()
                .filter(|d| (from.is_empty() || d.day.as_str() >= from) && (to.is_empty() || d.day.as_str() <= to))
                .map(|d| d.to_json())
                .collect();
            json_with_meta(
                StatusCode::OK,
                json!({
                    "from": from,
                    "to": to,
                    "scope": scope_param,
                    "excluded_sources": excluded,
                    "data": daily,
                    "data_revision": rev,
                }),
                Some(&meta),
            )
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_model_breakdown(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let payload = fork_view::build_model_breakdown_payload(
                &scoped,
                from,
                to,
                &tz,
                scope_param,
                &excluded,
                Some(&rev),
            );
            json_with_meta(StatusCode::OK, payload, Some(&meta))
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_heatmap(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let weeks = params
        .get("weeks")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(52);
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, _rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let daily = fork_view::aggregate_by_day(&scoped, &tz);
            let payload =
                fork_view::build_usage_heatmap_payload(&daily, weeks, scope_param, &excluded, &tz);
            json_with_meta(StatusCode::OK, payload, Some(&meta))
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_trend(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let bucket_min = params
        .get("bucket_minutes")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(30);
    let from_ms = params
        .get("from")
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp_millis());
    let to_ms = params
        .get("to")
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp_millis());
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, _rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let payload = fork_view::build_trend_payload(
                &scoped,
                from_ms,
                to_ms,
                bucket_min,
                scope_param,
                &excluded,
            );
            json_with_meta(StatusCode::OK, payload, Some(&meta))
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_hourly(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let tz = tz_from_params(&params);
    let day = params
        .get("day")
        .cloned()
        .unwrap_or_else(|| fork_view::today_day_key(&tz));
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, _rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let mut hours: BTreeMap<String, (u64, u64, f64)> = BTreeMap::new();
            for r in &scoped {
                if row_day_key(r, &tz) != day {
                    continue;
                }
                let hk = r
                    .get("hour_start")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let tot = r.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                let bill = r
                    .get("billable_total_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(tot);
                let cost = compute_row_cost(r);
                let e = hours.entry(hk).or_insert((0, 0, 0.0));
                e.0 += tot;
                e.1 += bill;
                e.2 += cost;
            }
            let data: Vec<Value> = hours
                .into_iter()
                .map(|(h, (tot, bill, cost))| {
                    json!({
                        "hour_start": h,
                        "total_tokens": tot,
                        "billable_total_tokens": bill,
                        "total_cost_usd": cost,
                    })
                })
                .collect();
            json_with_meta(
                StatusCode::OK,
                json!({
                    "day": day,
                    "scope": scope_param,
                    "excluded_sources": excluded,
                    "data": data,
                }),
                Some(&meta),
            )
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_usage_monthly(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req) {
        Ok((rows, _rev, snap)) => {
            let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
            let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
            let mut by_month: BTreeMap<String, (u64, u64, u64, u64, u64, u64, u64, u64, BTreeMap<String, u64>)> =
                BTreeMap::new();
            let u = |r: &Value, k: &str| r.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
            for r in &scoped {
                let d = row_day_key(r, &tz);
                if d.len() < 7
                    || (!from.is_empty() && d.as_str() < from)
                    || (!to.is_empty() && d.as_str() > to)
                {
                    continue;
                }
                let month = d[..7].to_string();
                let e = by_month.entry(month).or_default();
                let tot = u(r, "total_tokens");
                e.0 += tot;
                e.1 += r
                    .get("billable_total_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(tot);
                e.2 += u(r, "input_tokens");
                e.3 += u(r, "output_tokens");
                e.4 += u(r, "cached_input_tokens");
                e.5 += u(r, "cache_creation_input_tokens");
                e.6 += u(r, "reasoning_output_tokens");
                e.7 += u(r, "conversation_count");
                let mdl = r.get("model").and_then(|v| v.as_str()).unwrap_or("unknown");
                *e.8.entry(mdl.to_string()).or_insert(0) += tot;
            }
            let data: Vec<Value> = by_month
                .into_iter()
                .map(|(m, e)| {
                    let mdls: Map<String, Value> =
                        e.8.into_iter().map(|(k, v)| (k, json!(v))).collect();
                    json!({
                        "month": m,
                        "total_tokens": e.0,
                        "billable_total_tokens": e.1,
                        "input_tokens": e.2,
                        "output_tokens": e.3,
                        "cached_input_tokens": e.4,
                        "cache_creation_input_tokens": e.5,
                        "reasoning_output_tokens": e.6,
                        "conversation_count": e.7,
                        "models": Value::Object(mdls),
                    })
                })
                .collect();
            json_with_meta(
                StatusCode::OK,
                json!({
                    "from": from,
                    "to": to,
                    "scope": scope_param,
                    "excluded_sources": excluded,
                    "data": data,
                }),
                Some(&meta),
            )
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_project_summary(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let limit = params
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(10)
        .min(10);
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);
    let dev = fork_view::scope(&st.tracker_dir, &st.machine_id, dev_req)
        .unwrap_or_else(|_| "all".to_string());
    let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &dev);
    match fork_view::build_project_usage_summary_entries(
        &st.tracker_dir,
        &st.machine_id,
        dev_req,
        from,
        to,
        &tz,
        limit,
    ) {
        Ok(entries) => json_with_meta(
            StatusCode::OK,
            json!({ "generated_at": Utc::now().to_rfc3339(), "entries": entries }),
            Some(&meta),
        ),
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_project_detail(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let pk = params.get("project_key").map(String::as_str).unwrap_or("");
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);
    let rows = fork_view::projects(&st.tracker_dir, &st.machine_id, dev_req).unwrap_or_default();
    let matching: Vec<Value> = rows
        .into_iter()
        .filter(|r| {
            let k = r.get("project_key").and_then(|v| v.as_str()).unwrap_or("");
            if k != pk {
                return false;
            }
            let d = row_day_key(r, &tz);
            (from.is_empty() || d.as_str() >= from) && (to.is_empty() || d.as_str() <= to)
        })
        .collect();
    json_with_meta(
        StatusCode::OK,
        json!({ "project_key": pk, "rows": matching }),
        None,
    )
}

async fn handle_sessions(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let include_hidden = matches!(
        params.get("include_hidden").map(String::as_str),
        Some("1") | Some("true")
    );
    let include_buckets = !matches!(
        params.get("include_buckets").map(String::as_str),
        Some("0") | Some("false")
    );
    let limit = params
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .map(|n| n.min(2000));
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    let dev = fork_view::scope(&st.tracker_dir, &st.machine_id, dev_req)
        .unwrap_or_else(|_| "all".to_string());
    let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &dev);
    let prefs = fork_view::preferences(&st.tracker_dir, &st.machine_id)
        .unwrap_or_else(|_| json!({ "hidden": [] }));
    let hidden: std::collections::HashSet<String> = prefs
        .get("hidden")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let rows =
        fork_view::sessions(&st.home, &st.tracker_dir, &st.machine_id, dev_req, false)
            .unwrap_or_default();
    let mut filtered: Vec<Value> = rows
        .into_iter()
        .filter_map(|mut r| {
            let sh = r.get("session_hash").and_then(|v| v.as_str()).unwrap_or("");
            let is_hidden = hidden.contains(sh);
            if !include_hidden && is_hidden {
                return None;
            }
            if !from.is_empty() || !to.is_empty() {
                if let Some(sa) = r.get("started_at").and_then(|v| v.as_str()) {
                    let fake = json!({ "hour_start": sa });
                    let dk = row_day_key(&fake, &tz);
                    if (!from.is_empty() && dk.as_str() < from)
                        || (!to.is_empty() && dk.as_str() > to)
                    {
                        return None;
                    }
                }
            }
            if let Some(o) = r.as_object_mut() {
                o.insert("hidden".to_string(), json!(is_hidden));
                if !include_buckets {
                    o.remove("usage_buckets");
                }
            }
            Some(r)
        })
        .collect();

    filtered.sort_by(|a, b| {
        let eb = b.get("ended_at").and_then(|v| v.as_str()).unwrap_or("");
        let ea = a.get("ended_at").and_then(|v| v.as_str()).unwrap_or("");
        eb.cmp(ea)
    });
    let total = filtered.len();
    if let Some(lim) = limit {
        filtered.truncate(lim);
    }
    json_with_meta(
        StatusCode::OK,
        json!({
            "from": from,
            "to": to,
            "total": total,
            "sessions": filtered,
        }),
        Some(&meta),
    )
}

async fn handle_usage_limits(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let refresh = matches!(
        params.get("refresh").map(String::as_str),
        Some("1") | Some("true")
    );
    let hidden: Vec<String> = params
        .get("hidden")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    match limits::get_usage_limits(&st.home, &st.tracker_dir, &hidden, refresh).await {
        Ok(val) => json_with_meta(StatusCode::OK, val, None),
        Err(e) => json_with_meta(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_local_sync(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    body_bytes: axum::body::Bytes,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "error": "Unauthorized" }), None);
    }
    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
    let auto = body.get("auto").and_then(|v| v.as_bool()) == Some(true);
    let background = auto
        && (body.get("background").and_then(|v| v.as_bool()) == Some(true)
            || body.get("lightweight").and_then(|v| v.as_bool()) == Some(true));
    let all_local = background
        && body.get("allLocalSources").and_then(|v| v.as_bool()) == Some(true);

    let (codes_before, marker_before) = fork_health::read_local_sync_health(&st.tracker_dir);
    let home = st.home.clone();
    let tdir = st.tracker_dir.clone();
    let mid = st.machine_id.clone();
    let opts = SyncOptions {
        auto: true,
        background,
        all_local_sources: all_local,
        wait_for_lock: false,
    };
    tokio::task::spawn_blocking(move || match run_sync_pass(&home, &tdir, &mid, &opts) {
        Ok(res) => {
            if res.skipped {
                if res.lock_debris {
                    fork_health::record_lock_debris(&tdir, "sync.lock held");
                }
            } else {
                fork_health::record_worker_ok(&tdir);
            }
        }
        Err(e) => {
            fork_health::record_worker_failed(&tdir, &e.to_string(), None);
        }
    });

    let codes = if !codes_before.is_empty() {
        fork_health::wait_for_local_sync_health_change(
            &st.tracker_dir,
            marker_before.as_ref(),
            1200,
        )
    } else {
        codes_before
    };
    let mut resp = json!({ "ok": true, "local_only": true });
    if !codes.is_empty() {
        resp.as_object_mut()
            .unwrap()
            .insert("sync_warnings".to_string(), json!(codes));
        resp.as_object_mut()
            .unwrap()
            .insert("warnings".to_string(), json!(codes));
    }
    json_with_meta(StatusCode::OK, resp, None)
}

async fn handle_fork_view(
    State(st): State<Arc<AppState>>,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    if method == Method::PUT {
        let Ok(body) = serde_json::from_slice::<Value>(&body_bytes) else {
            return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": "invalid json" }), None);
        };
        let Some(dev) = body.get("device").and_then(|v| v.as_str()) else {
            return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": "unknown device" }), None);
        };
        let known = fork_view::devices(&st.tracker_dir, &st.machine_id).unwrap_or_default();
        let valid = dev == "all"
            || dev == "local"
            || known.iter().any(|d| d.get("id").and_then(|v| v.as_str()) == Some(dev));
        if !valid {
            return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": "unknown device" }), None);
        }
        let _ = journal::write_store(
            &st.tracker_dir.join("fork-view.json"),
            &json!({ "device": dev }),
        );
    } else if method != Method::GET {
        return json_with_meta(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "code": "method_not_allowed" }),
            None,
        );
    }

    let state = journal::read_store(&webdav::state_path(&st.tracker_dir), json!({}))
        .unwrap_or_else(|_| json!({}));
    let dev = fork_view::scope(&st.tracker_dir, &st.machine_id, None)
        .unwrap_or_else(|_| "all".to_string());
    let devs = fork_view::devices(&st.tracker_dir, &st.machine_id).unwrap_or_default();
    let partial = state.get("last_failure").map(|v| !v.is_null()).unwrap_or(false)
        || state.get("partial").and_then(|v| v.as_bool()).unwrap_or(false);
    json_with_meta(
        StatusCode::OK,
        json!({
            "device": dev,
            "devices": devs,
            "partial": partial,
            "last_failure": state.get("last_failure").cloned().unwrap_or(Value::Null),
        }),
        None,
    )
}

async fn handle_fork_report(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let prev_from = params.get("previous_from").map(String::as_str).unwrap_or("");
    let prev_to = params.get("previous_to").map(String::as_str).unwrap_or("");
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let limit = params
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(10)
        .min(10);
    let tz = tz_from_params(&params);
    let dev_req = req_device(&params);

    match fork_reports::build_fork_report(
        &st.tracker_dir,
        &st.machine_id,
        dev_req,
        scope_param,
        from,
        to,
        prev_from,
        prev_to,
        &tz,
        limit,
    ) {
        Ok((report, _meta)) => json_with_meta(StatusCode::OK, report, None),
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "fork_request_failed", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_fork_device_usage(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let from = params.get("from").map(String::as_str).unwrap_or("");
    let to = params.get("to").map(String::as_str).unwrap_or("");
    let tz = tz_from_params(&params);
    match fork_view::device_usage(&st.tracker_dir, &st.machine_id, from, to, &tz, None) {
        Ok(val) => json_with_meta(StatusCode::OK, val, None),
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "fork_request_failed", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_fork_prefs(
    State(st): State<Arc<AppState>>,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    if method == Method::POST {
        let Ok(body) = serde_json::from_slice::<Value>(&body_bytes) else {
            return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": "invalid json" }), None);
        };
        let before = fork_view::preferences(&st.tracker_dir, &st.machine_id)
            .unwrap_or_else(|_| json!({ "events": [] }));
        let rem = before
            .get("events")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if let Err(e) = fork_prefs::append(&st.tracker_dir, &st.machine_id, &body, &rem) {
            return json_with_meta(
                StatusCode::BAD_REQUEST,
                json!({ "code": "fork_request_failed", "error": e.to_string() }),
                None,
            );
        }
    } else if method != Method::GET {
        return json_with_meta(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "code": "method_not_allowed" }),
            None,
        );
    }

    match fork_view::preferences(&st.tracker_dir, &st.machine_id) {
        Ok(pref) => json_with_meta(StatusCode::OK, pref, None),
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "fork_request_failed", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_fork_reestimate(State(st): State<Arc<AppState>>) -> Response {
    let _ = fork_view::preferences(&st.tracker_dir, &st.machine_id);
    match fork_view::buckets(&st.tracker_dir, &st.machine_id, None) {
        Ok((rows, _, _)) => {
            let count = rows.len();
            let _ = fork_costs::capture_frozen_costs(&st.tracker_dir, rows, true);
            json_with_meta(StatusCode::OK, json!({ "ok": true, "rows": count }), None)
        }
        Err(e) => json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "fork_request_failed", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_fork_backup(
    State(st): State<Arc<AppState>>,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    match method {
        Method::GET => match fork_backup::export_backup(&st.home, &st.tracker_dir, &st.machine_id) {
            Ok(val) => json_with_meta(StatusCode::OK, val, None),
            Err(e) => json_with_meta(
                StatusCode::BAD_REQUEST,
                json!({ "code": "fork_request_failed", "error": e.to_string() }),
                None,
            ),
        },
        Method::POST => match serde_json::from_slice::<Value>(&body_bytes) {
            Ok(body) => match fork_backup::restore_backup(&st.tracker_dir, &st.machine_id, &body) {
                Ok(val) => json_with_meta(StatusCode::OK, val, None),
                Err(e) => json_with_meta(
                    StatusCode::BAD_REQUEST,
                    json!({ "code": "fork_request_failed", "error": e.to_string() }),
                    None,
                ),
            },
            Err(e) => json_with_meta(
                StatusCode::BAD_REQUEST,
                json!({ "code": "fork_request_failed", "error": e.to_string() }),
                None,
            ),
        },
        _ => json_with_meta(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "code": "method_not_allowed" }),
            None,
        ),
    }
}

async fn handle_fork_pricing(
    State(st): State<Arc<AppState>>,
    method: Method,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let _ = fork_view::preferences(&st.tracker_dir, &st.machine_id);
    if method == Method::POST {
        let _ = reload_pricing(&st.tracker_dir, &st.tracker_dir.join("pricing-cache.json"), true).await;
    } else if method != Method::GET {
        return json_with_meta(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "code": "method_not_allowed" }),
            None,
        );
    }
    let mut out = global_pricing().write().unwrap().status();
    if let Some(model) = params.get("model") {
        let src = params.get("source").map(String::as_str);
        let info = global_pricing()
            .write()
            .unwrap()
            .get_model_pricing_info(model, src, None);
        if let Some(m) = out.as_object_mut() {
            m.insert("model".to_string(), json!(info));
        }
    }
    json_with_meta(StatusCode::OK, out, None)
}

async fn handle_webdav_config(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    if method == Method::GET {
        return json_with_meta(
            StatusCode::OK,
            webdav::status_summary(&st.tracker_dir, &st.machine_id),
            None,
        );
    }
    if method != Method::PUT {
        return json_with_meta(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "code": "method_not_allowed" }),
            None,
        );
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body_bytes) else {
        return json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "webdav_config_failed", "error": "invalid json" }),
            None,
        );
    };
    let mut next = webdav::read_config(&st.tracker_dir)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    for k in ["url", "username", "directory", "device_name"] {
        if let Some(v) = body.get(k).and_then(|x| x.as_str()) {
            next.insert(k.to_string(), json!(v.trim().trim_end_matches('/')));
        }
    }
    for k in ["sync_titles", "enabled"] {
        if let Some(v) = body.get(k).and_then(|x| x.as_bool()) {
            next.insert(k.to_string(), json!(v));
        }
    }
    if let Some(v) = body.get("interval_minutes").and_then(|x| x.as_u64()) {
        if v > 0 {
            next.insert("interval_minutes".to_string(), json!(v));
        }
    }
    let next_val = Value::Object(next);
    let Some(cfg) = webdav::normalize_config(&next_val) else {
        return json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "webdav_config_failed", "error": "Invalid WebDAV configuration (HTTPS required)" }),
            None,
        );
    };
    if let Some(pw) = body.get("password").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
        if pw == "__clear__" {
            webdav::clear_password(&st.tracker_dir, &cfg.username);
        } else if let Err(e) = webdav::save_password(&st.tracker_dir, &cfg.username, pw) {
            return json_with_meta(
                StatusCode::BAD_REQUEST,
                json!({ "code": "webdav_config_failed", "error": e.to_string() }),
                None,
            );
        }
    }
    if let Err(e) = webdav::write_config(&st.tracker_dir, &next_val) {
        return json_with_meta(
            StatusCode::BAD_REQUEST,
            json!({ "code": "webdav_config_failed", "error": e.to_string() }),
            None,
        );
    }
    json_with_meta(
        StatusCode::OK,
        webdav::status_summary(&st.tracker_dir, &st.machine_id),
        None,
    )
}

async fn handle_webdav_test(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    let Some(raw) = webdav::read_config(&st.tracker_dir) else {
        return json_with_meta(StatusCode::BAD_REQUEST, json!({ "ok": false, "code": "not_configured" }), None);
    };
    let Some(cfg) = webdav::normalize_config(&raw) else {
        return json_with_meta(StatusCode::BAD_REQUEST, json!({ "ok": false, "code": "not_configured" }), None);
    };
    let Some(pass) = webdav::load_password(&st.tracker_dir, &cfg.username) else {
        return json_with_meta(StatusCode::BAD_REQUEST, json!({ "ok": false, "code": "missing_credential" }), None);
    };
    let Ok(client) = webdav::WebdavClient::new(&st.tracker_dir, &cfg.url, &cfg.username, &pass) else {
        return json_with_meta(StatusCode::BAD_GATEWAY, json!({ "ok": false, "code": "webdav_error" }), None);
    };
    if let Err(e) = client.ensure_collection(&format!("/{}/devices", cfg.directory)).await {
        return json_with_meta(
            StatusCode::BAD_GATEWAY,
            json!({ "ok": false, "code": "webdav_error", "error": e.to_string() }),
            None,
        );
    }
    match client.probe_capabilities("/").await {
        Ok((dav, allowed)) => json_with_meta(
            StatusCode::OK,
            json!({ "ok": true, "dav_class": dav, "allowed": allowed }),
            None,
        ),
        Err(e) => json_with_meta(
            StatusCode::BAD_GATEWAY,
            json!({ "ok": false, "code": "webdav_error", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_webdav_sync_now(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    let _g = st.webdav_lock.lock().await;
    match webdav::sync_now(&st.home, &st.tracker_dir, &st.machine_id).await {
        Ok(res) => json_with_meta(StatusCode::OK, res, None),
        Err(e) => json_with_meta(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "ok": false, "code": "webdav_error", "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_webdav_status(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    let mut sum = webdav::status_summary(&st.tracker_dir, &st.machine_id);
    let known = fork_view::devices(&st.tracker_dir, &st.machine_id).unwrap_or_default();
    let dev_names: Map<String, Value> = known
        .into_iter()
        .filter_map(|d| {
            let id = d.get("id")?.as_str()?.to_string();
            let nm = d.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string();
            Some((id, json!(nm)))
        })
        .collect();
    let state = journal::read_store(&webdav::state_path(&st.tracker_dir), json!({}))
        .unwrap_or_else(|_| json!({}));
    if let Some(m) = sum.as_object_mut() {
        m.insert("device_names".to_string(), Value::Object(dev_names));
        m.insert(
            "sync".to_string(),
            json!({
                "last_success_at": state.get("last_success_at").cloned().unwrap_or(Value::Null),
                "last_failure": state.get("last_failure").cloned().unwrap_or(Value::Null),
                "partial": state.get("partial").and_then(|v| v.as_bool()).unwrap_or(false),
                "docs": state.get("docs").cloned().unwrap_or(json!({})),
                "imported": state.get("imported").cloned().unwrap_or(json!({})),
            }),
        );
    }
    json_with_meta(StatusCode::OK, sum, None)
}

async fn handle_session_sync(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(action): AxumPath<String>,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
    match (action.as_str(), method) {
        ("local", Method::GET) => {
            json_with_meta(StatusCode::OK, session_sync::list_local_json(&st.home, &st.tracker_dir), None)
        }
        ("upload", Method::POST) => {
            let items = body.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            match session_sync::start_upload(&st.home, &st.tracker_dir, &st.machine_id, &items).await {
                Ok(v) => json_with_meta(StatusCode::OK, v, None),
                Err(e) => json_with_meta(StatusCode::INTERNAL_SERVER_ERROR, json!({ "ok": false, "error": e.to_string() }), None),
            }
        }
        ("remote-refresh", Method::POST) => {
            match session_sync::refresh_remote(&st.tracker_dir).await {
                Ok(v) => json_with_meta(StatusCode::OK, v, None),
                Err(e) => json_with_meta(StatusCode::INTERNAL_SERVER_ERROR, json!({ "ok": false, "error": e.to_string() }), None),
            }
        }
        ("remote", Method::GET) => {
            json_with_meta(StatusCode::OK, session_sync::list_remote_cached(&st.tracker_dir), None)
        }
        ("import", Method::POST) => {
            let items = body.get("items").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            match session_sync::start_import(&st.home, &st.tracker_dir, &items).await {
                Ok(v) => json_with_meta(StatusCode::OK, v, None),
                Err(e) => json_with_meta(StatusCode::INTERNAL_SERVER_ERROR, json!({ "ok": false, "error": e.to_string() }), None),
            }
        }
        ("delete-remote", Method::POST) => {
            let agent = body.get("agent").and_then(|v| v.as_str()).unwrap_or("");
            let sid = body.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
            match session_sync::delete_remote(&st.tracker_dir, agent, sid).await {
                Ok(v) => json_with_meta(StatusCode::OK, v, None),
                Err(e) => json_with_meta(StatusCode::INTERNAL_SERVER_ERROR, json!({ "ok": false, "error": e.to_string() }), None),
            }
        }
        ("status", Method::GET) => {
            json_with_meta(StatusCode::OK, session_sync::status_json(&st.tracker_dir), None)
        }
        _ => json_with_meta(StatusCode::METHOD_NOT_ALLOWED, json!({ "code": "method_not_allowed" }), None),
    }
}

async fn handle_local_usage(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    method: Method,
    Query(params): Query<HashMap<String, String>>,
    body_bytes: axum::body::Bytes,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "code": "unauthorized" }), None);
    }
    if method == Method::GET {
        let from = params.get("from").map(String::as_str).unwrap_or("");
        let to = params.get("to").map(String::as_str).unwrap_or("");
        let tz = tz_from_params(&params);
        let res = fork_view::device_usage(&st.tracker_dir, &st.machine_id, from, to, &tz, None)
            .unwrap_or_else(|_| json!({ "devices": [] }));
        return json_with_meta(StatusCode::OK, res, None);
    }
    if method == Method::POST {
        let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
        match body.get("action").and_then(|v| v.as_str()) {
            Some("export") => {
                match sync_store::export_local_usage_snapshot(&st.tracker_dir, &st.machine_id) {
                    Ok(snap) => return json_with_meta(StatusCode::OK, json!({ "snapshot": snap }), None),
                    Err(e) => return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() }), None),
                }
            }
            Some("import") => {
                match sync_store::import_local_usage_snapshot(&st.tracker_dir, &body["snapshot"]) {
                    Ok(added) => return json_with_meta(StatusCode::OK, json!({ "ok": true, "added": added }), None),
                    Err(e) => return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() }), None),
                }
            }
            Some("remove") => {
                if let Some(mid) = body.get("machine_id").and_then(|v| v.as_str()) {
                    let _ = fs::remove_dir_all(st.tracker_dir.join("webdav").join("imports").join(mid));
                }
                return json_with_meta(StatusCode::OK, json!({ "ok": true }), None);
            }
            _ => {}
        }
    }
    json_with_meta(StatusCode::BAD_REQUEST, json!({ "code": "invalid_snapshot" }), None)
}

async fn handle_proxy_config(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    method: Method,
    body_bytes: axum::body::Bytes,
) -> Response {
    let cfg_path = st.tracker_dir.join("config.json");
    let raw_proxy = read_persisted_proxy_raw(&st.tracker_dir);
    if method == Method::GET {
        let p = normalize_proxy_config(raw_proxy.as_ref());
        let eff = resolve_effective_proxy(raw_proxy.as_ref());
        return json_with_meta(
            StatusCode::OK,
            json!({
                "mode": p.mode,
                "protocol": p.protocol,
                "host": p.host,
                "port": p.port,
                "effective": eff.source,
                "applyError": Value::Null,
            }),
            None,
        );
    }
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "error": "Unauthorized" }), None);
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body_bytes) else {
        return json_with_meta(StatusCode::BAD_REQUEST, json!({ "error": "invalid JSON" }), None);
    };
    let mut cfg = fs::read(&cfg_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mode = body.get("mode").and_then(|v| v.as_str()).unwrap_or("system");
    let protocol = body.get("protocol").and_then(|v| v.as_str()).unwrap_or("http");
    let host = body.get("host").and_then(|v| v.as_str()).unwrap_or("");
    let port = body.get("port").and_then(|v| v.as_u64()).map(|p| p as u16);
    let proxy_val = json!({ "mode": mode, "protocol": protocol, "host": host, "port": port });
    cfg.insert("proxy".to_string(), proxy_val.clone());
    let _ = atomic_write_bytes(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap().as_bytes());
    invalidate_system_proxy_cache();
    let pc = normalize_proxy_config(Some(&proxy_val));
    let eff = resolve_effective_proxy(Some(&proxy_val));
    json_with_meta(
        StatusCode::OK,
        json!({
            "ok": true,
            "mode": pc.mode,
            "protocol": pc.protocol,
            "host": pc.host,
            "port": pc.port,
            "effective": eff.source,
            "applyError": Value::Null,
        }),
        None,
    )
}

async fn handle_removed_404() -> Response {
    json_with_meta(StatusCode::NOT_FOUND, json!({ "error": "Not Found" }), None)
}

async fn handle_fork_sync_health(State(st): State<Arc<AppState>>) -> Response {
    let (codes, marker) = fork_health::read_local_sync_health(&st.tracker_dir);
    json_with_meta(
        StatusCode::OK,
        json!({
            "ok": codes.is_empty(),
            "codes": codes,
            "marker": marker,
        }),
        None,
    )
}

async fn handle_proxy_test(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "error": "Unauthorized" }), None);
    }
    let started = std::time::Instant::now();
    match crate::proxy::build_http_client(&st.tracker_dir, std::time::Duration::from_secs(6), false)
    {
        Ok(client) => match client.head("https://chatgpt.com").send().await {
            Ok(r) => json_with_meta(
                StatusCode::OK,
                json!({
                    "ok": true,
                    "status": r.status().as_u16(),
                    "latency_ms": started.elapsed().as_millis() as u64,
                }),
                None,
            ),
            Err(e) => json_with_meta(
                StatusCode::OK,
                json!({
                    "ok": false,
                    "error": e.to_string(),
                    "latency_ms": started.elapsed().as_millis() as u64,
                }),
                None,
            ),
        },
        Err(e) => json_with_meta(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "ok": false, "error": e.to_string() }),
            None,
        ),
    }
}

async fn handle_provider_key(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    method: Method,
    Query(params): Query<HashMap<String, String>>,
    body_bytes: axum::body::Bytes,
) -> Response {
    let key_file = st.tracker_dir.join("zcode-api-key.json");
    if method == Method::GET {
        let configured = fs::read(&key_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.get("api_key").and_then(|x| x.as_str()).map(|s| !s.is_empty()))
            .unwrap_or(false);
        return json_with_meta(
            StatusCode::OK,
            json!({ "provider": params.get("provider").map(String::as_str).unwrap_or("zcode"), "configured": configured }),
            None,
        );
    }
    if !is_authorized(&headers, &st) {
        return json_with_meta(StatusCode::UNAUTHORIZED, json!({ "error": "Unauthorized" }), None);
    }
    if method == Method::DELETE {
        let _ = crate::fs_util::remove_file_retry(&key_file);
        limits::invalidate_cache().await;
        return json_with_meta(StatusCode::OK, json!({ "ok": true, "configured": false }), None);
    }
    if method == Method::POST || method == Method::PUT {
        let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
        let api_key = body
            .get("api_key")
            .or_else(|| body.get("apiKey"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("");
        if api_key.is_empty() {
            let _ = crate::fs_util::remove_file_retry(&key_file);
        } else {
            let _ = atomic_write_bytes(
                &key_file,
                serde_json::to_string_pretty(&json!({ "api_key": api_key })).unwrap().as_bytes(),
            );
        }
        limits::invalidate_cache().await;
        return json_with_meta(
            StatusCode::OK,
            json!({ "ok": true, "configured": !api_key.is_empty() }),
            None,
        );
    }
    json_with_meta(StatusCode::METHOD_NOT_ALLOWED, json!({ "error": "Method Not Allowed" }), None)
}

async fn handle_limit_profiles() -> Response {
    json_with_meta(StatusCode::OK, json!({ "profiles": [] }), None)
}

async fn handle_outcomes() -> Response {
    json_with_meta(
        StatusCode::OK,
        json!({ "available": false, "entries": [], "summary": {} }),
        None,
    )
}

async fn handle_unsupported_detail() -> Response {
    json_with_meta(
        StatusCode::OK,
        json!({ "supported": false, "categories": [], "sessions": [] }),
        None,
    )
}

async fn handle_wrapped(
    State(st): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let year = params
        .get("year")
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or_else(|| chrono::Utc::now().format("%Y").to_string().parse().unwrap_or(2026));
    let scope_param = params.get("scope").map(String::as_str).unwrap_or("all");
    let dev_req = req_device(&params);
    let prefix = format!("{year}-");
    let (rows, _, snap) = fork_view::buckets(&st.tracker_dir, &st.machine_id, dev_req)
        .unwrap_or_else(|_| (Vec::new(), String::new(), fork_view::BucketSnapshot {
            device: "all".into(),
            machine_id: st.machine_id.clone(),
            local_rows: Vec::new(),
            remote_devices: Vec::new(),
            revision: String::new(),
        }));
    let meta = fork_view::fork_meta(&st.tracker_dir, &st.machine_id, &snap.device);
    let (scoped, excluded) = fork_view::filter_rows_by_usage_scope(&rows, scope_param);
    let year_rows: Vec<Value> = scoped
        .into_iter()
        .filter(|r| {
            r.get("hour_start")
                .and_then(|v| v.as_str())
                .is_some_and(|hs| hs.starts_with(&prefix))
        })
        .collect();
    let tz = tz_from_params(&params);
    let daily = fork_view::aggregate_by_day(&year_rows, &tz);
    let summary = fork_view::build_usage_summary_payload(
        &daily,
        &format!("{year}-01-01"),
        &format!("{year}-12-31"),
        scope_param,
        &excluded,
        &tz,
        None,
    );
    json_with_meta(
        StatusCode::OK,
        json!({
            "year": year,
            "scope": scope_param,
            "excluded_sources": excluded,
            "summary": summary,
            "active_days": daily.len(),
        }),
        Some(&meta),
    )
}

async fn handle_spa_or_static(
    State(st): State<Arc<AppState>>,
    req: Request<Body>,
) -> Response {
    let raw_path = req.uri().path();
    let Some(ref root) = st.dashboard_dir else {
        return (StatusCode::NOT_FOUND, "Dashboard assets not found").into_response();
    };
    let trimmed = raw_path.trim_start_matches('/');
    let mut candidate = if trimmed.is_empty() {
        root.join("index.html")
    } else {
        root.join(trimmed)
    };
    if candidate.to_string_lossy().contains("..") {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }
    if !candidate.is_file() {
        candidate = root.join("index.html");
    }
    let Ok(bytes) = fs::read(&candidate) else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    let mime = match candidate.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "json" => "application/json; charset=utf-8",
        "woff2" => "font/woff2",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    };
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, mime)],
        bytes,
    )
        .into_response()
}

pub async fn run_server(
    home: PathBuf,
    tracker_dir: PathBuf,
    port: u16,
    no_sync: bool,
) -> Result<()> {
    let machine_id = get_or_create_machine_id(&tracker_dir, &home);
    let auth_token = Uuid::new_v4().to_string();
    let dashboard_dir = resolve_dashboard_dir();
    let pricing_cache = tracker_dir.join("pricing-cache.json");
    crate::pricing::load_cached_pricing(&pricing_cache);

    let state = Arc::new(AppState {
        home: home.clone(),
        tracker_dir: tracker_dir.clone(),
        machine_id: machine_id.clone(),
        auth_token,
        dashboard_dir,
        webdav_lock: Arc::new(Mutex::new(())),
    });

    // Background WebDAV periodic scheduler
    let st_wd = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        let mut last_run = std::time::Instant::now() - std::time::Duration::from_secs(3600);
        loop {
            interval.tick().await;
            let Some(raw) = webdav::read_config(&st_wd.tracker_dir) else {
                continue;
            };
            let Some(cfg) = webdav::normalize_config(&raw) else {
                continue;
            };
            if !cfg.enabled {
                continue;
            }
            if last_run.elapsed().as_secs() < cfg.interval_minutes * 60 {
                continue;
            }
            last_run = std::time::Instant::now();
            let _g = st_wd.webdav_lock.lock().await;
            let _ = webdav::sync_now(&st_wd.home, &st_wd.tracker_dir, &st_wd.machine_id).await;
        }
    });

    // Background local sync worker when not disabled or owned by native shell
    let native_owned = std::env::var("TOKENTRACKER_NATIVE_SYNC_OWNER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .is_some();
    if !no_sync && !native_owned {
        let st_sync = state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                let h = st_sync.home.clone();
                let t = st_sync.tracker_dir.clone();
                let m = st_sync.machine_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = run_sync_pass(
                        &h,
                        &t,
                        &m,
                        &SyncOptions {
                            auto: true,
                            background: true,
                            all_local_sources: false,
                            wait_for_lock: false,
                        },
                    );
                })
                .await;
            }
        });
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/local-auth", get(handle_local_auth))
        .route("/api/runtime-config.js", get(handle_runtime_config))
        .route("/functions/tokentracker-usage-revision", get(handle_usage_revision))
        .route("/functions/tokentracker-machine-id", get(handle_machine_id))
        .route("/functions/tokentracker-usage-summary", get(handle_usage_summary))
        .route("/functions/tokentracker-usage-daily", get(handle_usage_daily))
        .route("/functions/tokentracker-usage-model-breakdown", get(handle_usage_model_breakdown))
        .route("/functions/tokentracker-usage-heatmap", get(handle_usage_heatmap))
        .route("/functions/tokentracker-usage-trend", get(handle_usage_trend))
        .route("/functions/tokentracker-usage-hourly", get(handle_usage_hourly))
        .route("/functions/tokentracker-usage-monthly", get(handle_usage_monthly))
        .route("/functions/tokentracker-project-usage-summary", get(handle_project_summary))
        .route("/functions/tokentracker-project-usage-detail", get(handle_project_detail))
        .route("/functions/tokentracker-sessions", get(handle_sessions))
        .route("/functions/tokentracker-usage-limits", get(handle_usage_limits))
        .route("/functions/tokentracker-local-sync", post(handle_local_sync))
        .route("/functions/tokentracker-proxy-config", any(handle_proxy_config))
        .route("/functions/tokentracker-proxy-test", post(handle_proxy_test))
        .route("/functions/tokentracker-provider-key", any(handle_provider_key))
        .route("/functions/tokentracker-limit-profiles", get(handle_limit_profiles))
        .route("/functions/tokentracker-outcomes", get(handle_outcomes))
        .route("/functions/tokentracker-session-insights", get(handle_unsupported_detail))
        .route("/functions/tokentracker-usage-category-breakdown", get(handle_unsupported_detail))
        .route("/functions/tokentracker-context-health", get(handle_unsupported_detail))
        .route("/functions/tokentracker-wrapped", get(handle_wrapped))
        .route("/functions/tokentracker-subscription-manager", any(handle_removed_404))
        .route("/functions/tokentracker-pets", any(handle_removed_404))
        .route("/functions/tokentracker-skills", any(handle_removed_404))
        .route("/functions/tokentracker-achievements", any(handle_removed_404))
        .route("/functions/tokentracker-quality-per-dollar", any(handle_removed_404))
        .route("/api/fork/view", any(handle_fork_view))
        .route("/api/fork/sync-health", get(handle_fork_sync_health))
        .route("/api/fork/report", get(handle_fork_report))
        .route("/api/fork/device-usage", get(handle_fork_device_usage))
        .route("/api/fork/prefs", any(handle_fork_prefs))
        .route("/api/fork/reestimate", post(handle_fork_reestimate))
        .route("/api/fork/backup", any(handle_fork_backup))
        .route("/api/fork/pricing", any(handle_fork_pricing))
        .route("/api/webdav/config", any(handle_webdav_config))
        .route("/api/webdav/test", post(handle_webdav_test))
        .route("/api/webdav/sync-now", post(handle_webdav_sync_now))
        .route("/api/webdav/sync", post(handle_webdav_sync_now))
        .route("/api/webdav/status", get(handle_webdav_status))
        .route("/api/session-sync/:action", any(handle_session_sync))
        .route("/api/local-usage", any(handle_local_usage))
        .fallback(any(handle_spa_or_static))
        .layer(middleware::from_fn(host_guard))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await?;
    eprintln!(
        "[tokentracker-server] v{} listening on http://127.0.0.1:{}",
        env!("CARGO_PKG_VERSION"),
        port
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
