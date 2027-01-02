mod collectors;
mod cursors;
mod fork_backup;
mod fork_health;
mod fork_prefs;
mod fork_reports;
mod fork_view;
mod fs_util;
mod journal;
mod limits;
mod paths;
mod pricing;
mod proxy;
mod queue;
mod server;
mod session_sync;
mod sessions;
mod sync_store;
mod webdav;

use crate::collectors::{run_sync_pass, SyncOptions};
use crate::fs_util::ensure_private_dir;
use crate::paths::{
    get_or_create_machine_id, is_personal_edition, resolve_dashboard_dir, resolve_tracker_paths,
    tracker_root_dir_name,
};

fn default_port() -> u16 {
    if let Ok(p) = std::env::var("TOKENTRACKER_PERSONAL_PORT")
        .or_else(|_| std::env::var("TOKENTRACKER_PORT"))
    {
        if let Ok(v) = p.trim().parse::<u16>() {
            if v > 0 {
                return v;
            }
        }
    }
    if is_personal_edition() {
        17680
    } else {
        7680
    }
}
use clap::{Parser, Subcommand};
use serde_json::json;
use std::process;

#[derive(Parser, Debug)]
#[command(
    name = "tokentracker-server",
    version = env!("CARGO_PKG_VERSION"),
    about = "TokenTracker Personal Rust backend engine and local dashboard server"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Start the local loopback HTTP server and dashboard
    Serve {
        #[arg(long)]
        port: Option<u16>,
        #[arg(long, default_value_t = false)]
        no_sync: bool,
        #[arg(long, default_value_t = false)]
        no_open: bool,
    },
    /// Collect incremental usage across installed AI CLIs and IDEs
    Sync {
        #[arg(long, default_value_t = false)]
        auto: bool,
        #[arg(long, default_value_t = false)]
        background: bool,
        #[arg(long, default_value_t = false)]
        all_local_sources: bool,
        #[arg(long, default_value_t = false)]
        wait: bool,
    },
    /// Print local tracker status and queue summary
    Status {
        #[arg(long, default_value_t = false)]
        json_out: bool,
    },
    /// Print diagnostics about local paths, cursors, and WebDAV state
    Diagnostics,
    /// Check installation health and filesystem permissions
    Doctor,
    /// Initialize tracker data directory and machine identity
    Init,
    /// Uninstall/remove hook integration metadata cleanly
    Uninstall,
    /// List or refresh session analytics sidecar
    Sessions {
        #[arg(long, default_value_t = false)]
        scan: bool,
    },
    /// Output year-in-review summary
    Wrapped {
        #[arg(long)]
        year: Option<i32>,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let paths = resolve_tracker_paths(None);
    let _ = ensure_private_dir(&paths.tracker_dir);
    let machine_id = get_or_create_machine_id(&paths.tracker_dir, &paths.home_dir);

    match cli.command {
        Some(Commands::Serve {
            port,
            no_sync,
            no_open: _,
        }) => {
            let bind_port = port.unwrap_or_else(default_port);
            if let Err(e) =
                server::run_server(paths.home_dir, paths.tracker_dir, bind_port, no_sync).await
            {
                eprintln!("[tokentracker-server] fatal: {e}");
                process::exit(1);
            }
        }
        Some(Commands::Sync {
            auto,
            background,
            all_local_sources,
            wait,
        }) => {
            let opts = SyncOptions {
                auto,
                background,
                all_local_sources,
                wait_for_lock: wait,
            };
            match run_sync_pass(&paths.home_dir, &paths.tracker_dir, &machine_id, &opts) {
                Ok(summary) => {
                    if !summary.skipped {
                        fork_health::record_worker_ok(&paths.tracker_dir);
                    } else if summary.lock_debris {
                        fork_health::record_lock_debris(&paths.tracker_dir, "sync.lock debris");
                    }
                    println!("{}", serde_json::to_string_pretty(&json!({
                        "ok": !summary.skipped,
                        "skipped": summary.skipped,
                        "files_processed": summary.files_processed,
                        "buckets_written": summary.buckets_written,
                        "project_buckets_written": summary.project_buckets_written,
                        "skipped_files": summary.skipped_files,
                    }))?);
                }
                Err(e) => {
                    fork_health::record_worker_failed(&paths.tracker_dir, &e.to_string(), Some(1));
                    eprintln!("sync failed: {e}");
                    process::exit(1);
                }
            }
        }
        Some(Commands::Status { json_out }) => {
            let rows = queue::read_queue_rows(&paths.queue_path);
            let out = json!({
                "version": env!("CARGO_PKG_VERSION"),
                "personal": is_personal_edition(),
                "tracker_dir": paths.tracker_dir,
                "machine_id": machine_id,
                "queue_buckets": rows.len(),
                "webdav": webdav::status_summary(&paths.tracker_dir, &machine_id),
            });
            if json_out {
                println!("{}", serde_json::to_string(&out)?);
            } else {
                println!("{}", serde_json::to_string_pretty(&out)?);
            }
        }
        Some(Commands::Diagnostics) | Some(Commands::Doctor) => {
            let (codes, _) = fork_health::read_local_sync_health(&paths.tracker_dir);
            let out = json!({
                "version": env!("CARGO_PKG_VERSION"),
                "personal": is_personal_edition(),
                "root_dir_name": tracker_root_dir_name(),
                "tracker_dir": paths.tracker_dir,
                "queue_exists": paths.queue_path.is_file(),
                "project_queue_exists": paths.tracker_dir.join("project.queue.jsonl").is_file(),
                "dashboard_dir": resolve_dashboard_dir(),
                "health": { "codes": codes },
                "pricing": pricing::global_pricing().write().unwrap().status(),
            });
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Some(Commands::Init) => {
            ensure_private_dir(&paths.tracker_dir)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "tracker_dir": paths.tracker_dir,
                    "machine_id": machine_id,
                }))?
            );
        }
        Some(Commands::Uninstall) => {
            println!(
                "{}",
                json!({ "ok": true, "note": "Local data preserved under ~/.tokentracker-personal" })
            );
        }
        Some(Commands::Sessions { scan }) => {
            let list = sessions::collect_sessions(
                &paths.home_dir,
                &paths.tracker_dir,
                &machine_id,
                scan,
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "count": list.len() }))?
            );
        }
        Some(Commands::Wrapped { year }) => {
            let target_year = year.unwrap_or_else(|| {
                chrono::Utc::now()
                    .format("%Y")
                    .to_string()
                    .parse()
                    .unwrap_or(2026)
            });
            let (rows, _, _) = fork_view::buckets(&paths.tracker_dir, &machine_id, Some("all"))?;
            let prefix = format!("{target_year}-");
            let yrows: Vec<_> = rows
                .into_iter()
                .filter(|r| {
                    r.get("hour_start")
                        .and_then(|v| v.as_str())
                        .is_some_and(|hs| hs.starts_with(&prefix))
                })
                .collect();
            let tz = queue::TimeZoneContext::default();
            let daily = fork_view::aggregate_by_day(&yrows, &tz);
            let sum = fork_view::build_usage_summary_payload(
                &daily,
                &format!("{target_year}-01-01"),
                &format!("{target_year}-12-31"),
                "all",
                &[],
                &tz,
                None,
            );
            println!("{}", serde_json::to_string_pretty(&sum)?);
        }
        None => {
            println!(
                "tokentracker-server v{} (personal={})",
                env!("CARGO_PKG_VERSION"),
                is_personal_edition()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Path as AxPath;
    use axum::http::Method;
    use axum::routing::any;
    use axum::{body::Bytes, Router};
    use serde_json::json;
    use std::collections::HashMap;
    use std::io::Write;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tt-rust-test-{}-{}",
            label,
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn pricing_handles_all_five_upstream_updates() {
        let mut engine = pricing::global_pricing().write().unwrap();
        // #1400 LongCat-2.5 & Hy4.1 flash
        let lc = engine.get_model_pricing("longcat-2.5", Some("zcode"), None);
        assert!((lc.input - 0.3).abs() < 1e-6);
        let hf = engine.get_model_pricing("hy4-flash", Some("workbuddy"), None);
        assert!((hf.input - 0.069).abs() < 1e-6);

        // #1402 Gemini 3.8 Flash time-based rate
        let g_old = engine.get_model_pricing(
            "gemini-3.8-flash",
            Some("antigravity"),
            Some("2026-12-31T23:59:59Z"),
        );
        assert!((g_old.input - 0.75).abs() < 1e-6);
        let g_new = engine.get_model_pricing(
            "gemini-3.8-flash",
            Some("antigravity"),
            Some("2027-01-01T00:00:00Z"),
        );
        assert!((g_new.input - 1.5).abs() < 1e-6);

        // #1418 Hy4 extended discount through 2027-03-31 23:59:59 Beijing
        let hy_disc = engine.get_model_pricing("hy4", Some("workbuddy"), Some("2027-03-31T15:59:59Z"));
        assert!((hy_disc.input - 0.4167).abs() < 1e-6);
        let hy_list = engine.get_model_pricing("hy4", Some("workbuddy"), Some("2027-03-31T16:00:00Z"));
        assert!((hy_list.input - 0.833).abs() < 1e-6);

        // #1419 Grok 5 Beta & 576k
        let g5 = engine.get_model_pricing("grok-5-beta", Some("grok"), None);
        assert!((g5.input - 1.0).abs() < 1e-6);
        let g5l = engine.get_model_pricing("grok-5-beta-576k", Some("grok"), None);
        assert!((g5l.input - 2.0).abs() < 1e-6);

        // #1420 BuildItOmi Arka
        let arka = engine.get_model_pricing("arka-1.3-max", Some("claude"), None);
        assert!((arka.input - 0.1).abs() < 1e-6);
        assert!((arka.output - 0.4).abs() < 1e-6);
    }

    #[test]
    fn total_tokens_never_produces_cost() {
        let row = json!({
            "source": "codex",
            "model": "gpt-5",
            "hour_start": "2027-01-01T00:00:00.000Z",
            "input_tokens": 0,
            "cached_input_tokens": 0,
            "cache_creation_input_tokens": 0,
            "output_tokens": 0,
            "reasoning_output_tokens": 0,
            "total_tokens": 1_000_000,
        });
        assert_eq!(pricing::compute_row_cost(&row), 0.0);
    }

    #[test]
    fn journal_roundtrip_and_torn_tail_recovery() {
        let dir = temp_dir("journal");
        let file = dir.join("store.json");
        journal::write_store(&file, &json!({ "alpha": 1 })).unwrap();
        let jpath = journal::journal_path_for(&file);
        // Append corrupt/torn tail line to journal
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&jpath)
            .unwrap();
        f.write_all(b"{\"corrupt_torn_tail\":").unwrap();
        drop(f);

        let read_back = journal::read_store(&file, json!({})).unwrap();
        assert_eq!(read_back["alpha"], 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_zstd_streaming_exceeds_256mb() {
        let dir = temp_dir("zstd-260m");
        let codex_day = dir.join(".codex/sessions/2027/01/01");
        std::fs::create_dir_all(&codex_day).unwrap();
        let zst_path = codex_day.join("rollout-2027-01-01T00-00-00-00000000-0000-0000-0000-000000000001.jsonl.zst");

        // Write >260 MiB of repetitive valid JSONL compressed with zstd
        {
            let f = std::fs::File::create(&zst_path).unwrap();
            let mut enc = zstd::stream::write::Encoder::new(f, 1).unwrap();
            let meta = "{\"type\":\"session_meta\",\"timestamp\":\"2027-01-01T00:00:00Z\",\"payload\":{\"id\":\"sess-260m\",\"cwd\":\"/tmp\"}}\n";
            enc.write_all(meta.as_bytes()).unwrap();
            let pad = "x".repeat(60000);
            let filler = format!("{{\"type\":\"response_item\",\"timestamp\":\"2027-01-01T00:01:00Z\",\"payload\":{{\"pad\":\"{pad}\"}}}}\n");
            // 4600 * 60KB ~= 276 MB decompressed (comfortably > 256 MiB!)
            for _ in 0..4600 {
                enc.write_all(filler.as_bytes()).unwrap();
            }
            let usage = "{\"type\":\"event_msg\",\"timestamp\":\"2027-01-01T00:05:00Z\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":500,\"cached_input_tokens\":100,\"output_tokens\":200,\"reasoning_output_tokens\":50,\"total_tokens\":700}}}}\n";
            enc.write_all(usage.as_bytes()).unwrap();
            enc.finish().unwrap();
        }

        let tdir = dir.join(".tokentracker-personal/tracker");
        std::fs::create_dir_all(&tdir).unwrap();
        let res1 = run_sync_pass(&dir, &tdir, "test-m1", &SyncOptions::default()).unwrap();
        assert_eq!(res1.skipped_files, 0);
        assert!(res1.buckets_written > 0);
        let rows = queue::read_queue_rows(&tdir.join("queue.jsonl"));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["input_tokens"], 400);
        assert_eq!(rows[0]["cached_input_tokens"], 100);
        assert_eq!(rows[0]["output_tokens"], 200);
        assert_eq!(rows[0]["reasoning_output_tokens"], 50);

        // Second consecutive sync writes 0 new buckets
        let res2 = run_sync_pass(&dir, &tdir, "test-m1", &SyncOptions::default()).unwrap();
        assert_eq!(res2.buckets_written, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pi_1384_compaction_branch_summary_and_usage_entries() {
        let dir = temp_dir("pi-1384");
        let sess_dir = dir.join(".pi/agent/sessions/proj");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let file = sess_dir.join("2027-01-01_s1.jsonl");
        let lines = [
            json!({"type":"model_change","provider":"anthropic","modelId":"claude-sonnet-4-5"}),
            json!({"id":"m1","type":"message","timestamp":"2027-01-01T01:00:00Z","message":{"role":"assistant","provider":"anthropic","model":"claude-sonnet-4-5","usage":{"input":100,"output":40,"cacheRead":20,"cacheWrite":10}}}),
            json!({"id":"c1","type":"compaction","timestamp":"2027-01-01T01:05:00Z","usage":{"input":50,"output":15,"cacheRead":0,"cacheWrite":0}}),
            json!({"id":"b1","type":"branch_summary","timestamp":"2027-01-01T01:10:00Z","usage":{"input":30,"output":10,"cacheRead":0,"cacheWrite":0}}),
            json!({"id":"u1","type":"usage","timestamp":"2027-01-01T01:15:00Z","provider":"anthropic","model":"claude-haiku-4-5","usage":{"input":20,"output":5,"cacheRead":0,"cacheWrite":0}}),
            json!({"id":"sub1","type":"usage","kind":"subagent","timestamp":"2027-01-01T01:20:00Z","provider":"anthropic","model":"claude-haiku-4-5","usage":{"input":999,"output":999}}),
        ];
        let content = lines.iter().map(|v| serde_json::to_string(v).unwrap()).collect::<Vec<_>>().join("\n") + "\n";
        std::fs::write(&file, content).unwrap();

        let tdir = dir.join(".tokentracker-personal/tracker");
        std::fs::create_dir_all(&tdir).unwrap();
        run_sync_pass(&dir, &tdir, "m1", &SyncOptions::default()).unwrap();
        let rows = queue::read_queue_rows(&tdir.join("queue.jsonl"));
        let sonnet = rows.iter().find(|r| r["model"] == "claude-sonnet-4-5").unwrap();
        assert_eq!(sonnet["input_tokens"], 180); // 100 + 50 + 30
        assert_eq!(sonnet["output_tokens"], 65); // 40 + 15 + 10
        assert_eq!(sonnet["conversation_count"], 1); // compaction & branch_summary do not add conversation_count
        let haiku = rows.iter().find(|r| r["model"] == "claude-haiku-4-5").unwrap();
        assert_eq!(haiku["input_tokens"], 20); // subagent u_sub1 excluded!
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kimi_1393_monthly_quota_usages_object() {
        let body = json!({
            "usage": { "limit": 100, "remaining": 100 },
            "usages": {
                "limit_5h": { "used_ratio": 0.25, "reset_time": "2027-01-01T05:00:00Z" },
                "limit_month_total": { "used_ratio": 0.60, "reset_time": "2027-02-01T00:00:00Z" }
            }
        });
        let norm = limits::normalize_kimi_usage_response(&body);
        // Monthly plan without limit_7d must keep primary_window null, NOT false 0% from legacy usage!
        assert!(norm["primary_window"].is_null());
        assert_eq!(norm["secondary_window"]["used_percent"], 25);
        assert_eq!(norm["tertiary_window"]["used_percent"], 60);
    }

    #[test]
    fn antigravity_gemini_only_presentation() {
        let raw = json!({
            "userStatus": {
                "email": "user@example.com",
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        { "label": "Claude Sonnet 4.5", "modelOrAlias": { "model": "claude-sonnet-4-5" }, "quotaInfo": { "remainingFraction": 0.1, "resetTime": "2027-01-01T00:00:00Z" } },
                        { "label": "Gemini Neon (High)", "modelOrAlias": { "model": "gemini-4-neon" }, "quotaInfo": { "remainingFraction": 0.4, "resetTime": "2027-01-07T00:00:00Z" } },
                        { "label": "Gemini Hydrogen (Low)", "modelOrAlias": { "model": "gemini-4-hydrogen" }, "quotaInfo": { "remainingFraction": 0.9, "resetTime": "2027-01-01T05:00:00Z" } }
                    ]
                }
            }
        });
        let normalized = limits::normalize_antigravity_response(&raw).unwrap();
        let presented = limits::present_antigravity_quota(normalized);
        assert_eq!(presented["quota_scope"], "gemini");
        assert!(presented.get("tertiary_window").is_none());
        assert!(presented.get("quaternary_window").is_none());
        assert_eq!(presented["primary_window"]["used_percent"], 60); // 100 - 0.4*100
        assert_eq!(presented["secondary_window"]["used_percent"], 10); // 100 - 0.9*100
    }

    #[test]
    fn codex_expired_windows_flagged() {
        let rl = json!({
            "primary_window": { "used_percent": 40, "limit_window_seconds": 18000, "reset_at": "2026-01-01T00:00:00Z" },
            "secondary_window": { "used_percent": 15, "limit_window_seconds": 604800, "reset_at": "2028-01-01T00:00:00Z" }
        });
        let now_ms = chrono::DateTime::parse_from_rfc3339("2027-01-01T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        let norm = limits::normalize_codex_rate_limit(&rl, now_ms);
        let expired = norm["expired_windows"].as_array().unwrap();
        assert_eq!(expired, &vec![json!("primary_window")]);
    }

    #[test]
    fn personal_root_never_touches_official_dir() {
        std::env::set_var("TOKENTRACKER_PERSONAL", "1");
        let home = temp_dir("isolated-home");
        assert!(!home.join(".tokentracker").exists());
        let p = paths::resolve_tracker_paths(Some(&home));
        assert_eq!(paths::tracker_root_dir_name(), ".tokentracker-personal");
        ensure_private_dir(&p.tracker_dir).unwrap();
        let _ = get_or_create_machine_id(&p.tracker_dir, &p.home_dir);
        assert!(p.tracker_dir.exists());
        assert!(!home.join(".tokentracker").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn fork_prefs_backup_and_tz_sign_roundtrip() {
        let tz = queue::TimeZoneContext {
            time_zone: None,
            offset_minutes: Some(480),
        };
        let row = json!({ "hour_start": "2027-01-01T20:00:00.000Z" });
        // 20:00 UTC + 480 min (+8h) = 2027-01-02 04:00 Beijing
        assert_eq!(queue::row_day_key(&row, &tz), "2027-01-02");

        let dir = temp_dir("backup");
        let home = dir.join("home");
        let tdir = home.join(".tokentracker-personal/tracker");
        ensure_private_dir(&tdir).unwrap();
        fork_prefs::append(
            &tdir,
            "m1",
            &json!({
                "action": "expense_set",
                "target": "e1",
                "payload": {
                    "kind": "subscription",
                    "amount": 20.5,
                    "currency": "USD",
                    "date": "2027-01-01",
                    "provider": "openai"
                }
            }),
            &[],
        )
        .unwrap();
        let exp = fork_backup::export_backup(&home, &tdir, "m1").unwrap();
        let res = fork_backup::restore_backup(&tdir, "m1", &exp).unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["added"], 0); // missing-records-only
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fork_health_notice_and_clear() {
        let dir = temp_dir("health");
        fork_health::record_worker_failed(&dir, "boom", Some(1));
        assert_eq!(
            fork_health::read_local_sync_health(&dir).0,
            vec!["local_sync_failed".to_string()]
        );
        fork_health::record_worker_ok(&dir);
        assert!(fork_health::read_local_sync_health(&dir).0.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mock_webdav_roundtrip() {
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let s_clone = store.clone();

        let app = Router::new().fallback(any(
            move |method: Method, uri: axum::http::Uri, body: Bytes| {
                let st = s_clone.clone();
                async move {
                    let key = uri.path().to_string();
                    let m = method.as_str();
                    match m {
                        "MKCOL" => (axum::http::StatusCode::CREATED, Vec::new()),
                        "OPTIONS" => (axum::http::StatusCode::OK, Vec::new()),
                        "PUT" => {
                            st.lock().await.insert(key, body.to_vec());
                            (axum::http::StatusCode::CREATED, Vec::new())
                        }
                        "GET" => {
                            if let Some(b) = st.lock().await.get(&key).cloned() {
                                (axum::http::StatusCode::OK, b)
                            } else {
                                (axum::http::StatusCode::NOT_FOUND, Vec::new())
                            }
                        }
                        "PROPFIND" => {
                            let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/tokentracker-fork/devices/m-remote/</d:href></d:response></d:multistatus>"#;
                            (axum::http::StatusCode::MULTI_STATUS, xml.as_bytes().to_vec())
                        }
                        _ => (axum::http::StatusCode::OK, Vec::new()),
                    }
                }
            },
        ));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base = format!("http://{addr}");
        let client = webdav::WebdavClient::allow_insecure_for_test(&base, "u", "p").unwrap();
        let dir = temp_dir("webdav-rt");
        let home = dir.join("home");
        let tdir = home.join(".tokentracker-personal/tracker");
        ensure_private_dir(&tdir).unwrap();
        queue::append_queue_rows(
            &tdir.join("queue.jsonl"),
            &[json!({
                "source": "codex",
                "model": "gpt-5",
                "hour_start": "2027-01-01T00:00:00.000Z",
                "input_tokens": 100,
                "output_tokens": 50,
                "total_tokens": 150,
                "billable_total_tokens": 150,
                "conversation_count": 1,
            })],
        )
        .unwrap();

        let cfg = webdav::WebdavConfig {
            url: base,
            username: "u".into(),
            directory: "tokentracker-fork".into(),
            device_name: Some("RustBox".into()),
            sync_titles: true,
            enabled: true,
            interval_minutes: 5,
        };
        let res = webdav::sync_now_with_client(&home, &tdir, "m-local", &client, &cfg)
            .await
            .unwrap();
        assert_eq!(res["ok"], true);
        assert!(store.lock().await.contains_key("/tokentracker-fork/devices/m-local/buckets.jsonl"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
