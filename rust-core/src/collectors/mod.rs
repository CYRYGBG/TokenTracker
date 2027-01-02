pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod dsh;
pub mod others;
pub mod pi;
pub mod zcode;

use crate::cursors::{open_cursor_store, CursorStore};
use crate::fs_util::{AcquireOutcome, ProcessLock};
use crate::queue::{append_queue_rows, resolve_project_meta_for_path};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct SyncOptions {
    pub auto: bool,
    pub background: bool,
    pub all_local_sources: bool,
    pub wait_for_lock: bool,
}

#[derive(Debug, Default, Clone)]
pub struct SyncSummary {
    pub skipped: bool,
    pub lock_debris: bool,
    pub files_processed: usize,
    pub buckets_written: usize,
    pub project_buckets_written: usize,
    pub skipped_files: usize,
}

#[derive(Debug, Default, Clone)]
pub struct BucketTotals {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub total_tokens: u64,
    pub billable_total_tokens: u64,
    pub conversation_count: u64,
    pub total_cost_usd: f64,
    pub long_context_input_tokens: u64,
    pub long_context_cached_input_tokens: u64,
    pub long_context_output_tokens: u64,
    pub long_context_reasoning_output_tokens: u64,
    pub priority_input_tokens: u64,
    pub priority_cached_input_tokens: u64,
    pub priority_output_tokens: u64,
    pub priority_reasoning_output_tokens: u64,
    pub priority_long_context_input_tokens: u64,
    pub priority_long_context_cached_input_tokens: u64,
    pub priority_long_context_output_tokens: u64,
    pub priority_long_context_reasoning_output_tokens: u64,
}

impl BucketTotals {
    pub fn add_delta(&mut self, other: &BucketTotals) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self.cached_input_tokens.saturating_add(other.cached_input_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.reasoning_output_tokens = self
            .reasoning_output_tokens
            .saturating_add(other.reasoning_output_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        self.billable_total_tokens = self
            .billable_total_tokens
            .saturating_add(other.billable_total_tokens);
        self.conversation_count = self.conversation_count.saturating_add(other.conversation_count);
        self.total_cost_usd += other.total_cost_usd;
        self.long_context_input_tokens = self
            .long_context_input_tokens
            .saturating_add(other.long_context_input_tokens);
        self.long_context_cached_input_tokens = self
            .long_context_cached_input_tokens
            .saturating_add(other.long_context_cached_input_tokens);
        self.long_context_output_tokens = self
            .long_context_output_tokens
            .saturating_add(other.long_context_output_tokens);
        self.long_context_reasoning_output_tokens = self
            .long_context_reasoning_output_tokens
            .saturating_add(other.long_context_reasoning_output_tokens);
        self.priority_input_tokens = self
            .priority_input_tokens
            .saturating_add(other.priority_input_tokens);
        self.priority_cached_input_tokens = self
            .priority_cached_input_tokens
            .saturating_add(other.priority_cached_input_tokens);
        self.priority_output_tokens = self
            .priority_output_tokens
            .saturating_add(other.priority_output_tokens);
        self.priority_reasoning_output_tokens = self
            .priority_reasoning_output_tokens
            .saturating_add(other.priority_reasoning_output_tokens);
        self.priority_long_context_input_tokens = self
            .priority_long_context_input_tokens
            .saturating_add(other.priority_long_context_input_tokens);
        self.priority_long_context_cached_input_tokens = self
            .priority_long_context_cached_input_tokens
            .saturating_add(other.priority_long_context_cached_input_tokens);
        self.priority_long_context_output_tokens = self
            .priority_long_context_output_tokens
            .saturating_add(other.priority_long_context_output_tokens);
        self.priority_long_context_reasoning_output_tokens = self
            .priority_long_context_reasoning_output_tokens
            .saturating_add(other.priority_long_context_reasoning_output_tokens);
    }

    pub fn to_json_fields(&self, map: &mut serde_json::Map<String, Value>) {
        map.insert("input_tokens".to_string(), json!(self.input_tokens));
        map.insert(
            "cached_input_tokens".to_string(),
            json!(self.cached_input_tokens),
        );
        map.insert(
            "cache_creation_input_tokens".to_string(),
            json!(self.cache_creation_input_tokens),
        );
        map.insert("output_tokens".to_string(), json!(self.output_tokens));
        map.insert(
            "reasoning_output_tokens".to_string(),
            json!(self.reasoning_output_tokens),
        );
        map.insert("total_tokens".to_string(), json!(self.total_tokens));
        map.insert(
            "billable_total_tokens".to_string(),
            json!(self.billable_total_tokens),
        );
        map.insert("total_cost_usd".to_string(), json!(self.total_cost_usd));
        map.insert(
            "conversation_count".to_string(),
            json!(self.conversation_count),
        );
        for (k, v) in [
            ("long_context_input_tokens", self.long_context_input_tokens),
            (
                "long_context_cached_input_tokens",
                self.long_context_cached_input_tokens,
            ),
            ("long_context_output_tokens", self.long_context_output_tokens),
            (
                "long_context_reasoning_output_tokens",
                self.long_context_reasoning_output_tokens,
            ),
            ("priority_input_tokens", self.priority_input_tokens),
            (
                "priority_cached_input_tokens",
                self.priority_cached_input_tokens,
            ),
            ("priority_output_tokens", self.priority_output_tokens),
            (
                "priority_reasoning_output_tokens",
                self.priority_reasoning_output_tokens,
            ),
            (
                "priority_long_context_input_tokens",
                self.priority_long_context_input_tokens,
            ),
            (
                "priority_long_context_cached_input_tokens",
                self.priority_long_context_cached_input_tokens,
            ),
            (
                "priority_long_context_output_tokens",
                self.priority_long_context_output_tokens,
            ),
            (
                "priority_long_context_reasoning_output_tokens",
                self.priority_long_context_reasoning_output_tokens,
            ),
        ] {
            if v > 0 {
                map.insert(k.to_string(), json!(v));
            }
        }
    }

    pub fn from_json(v: &Value) -> Self {
        let u = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        Self {
            input_tokens: u("input_tokens"),
            cached_input_tokens: u("cached_input_tokens"),
            cache_creation_input_tokens: u("cache_creation_input_tokens"),
            output_tokens: u("output_tokens"),
            reasoning_output_tokens: u("reasoning_output_tokens"),
            total_tokens: u("total_tokens"),
            billable_total_tokens: v
                .get("billable_total_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or_else(|| u("total_tokens")),
            conversation_count: u("conversation_count"),
            total_cost_usd: v
                .get("total_cost_usd")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0),
            long_context_input_tokens: u("long_context_input_tokens"),
            long_context_cached_input_tokens: u("long_context_cached_input_tokens"),
            long_context_output_tokens: u("long_context_output_tokens"),
            long_context_reasoning_output_tokens: u("long_context_reasoning_output_tokens"),
            priority_input_tokens: u("priority_input_tokens"),
            priority_cached_input_tokens: u("priority_cached_input_tokens"),
            priority_output_tokens: u("priority_output_tokens"),
            priority_reasoning_output_tokens: u("priority_reasoning_output_tokens"),
            priority_long_context_input_tokens: u("priority_long_context_input_tokens"),
            priority_long_context_cached_input_tokens: u("priority_long_context_cached_input_tokens"),
            priority_long_context_output_tokens: u("priority_long_context_output_tokens"),
            priority_long_context_reasoning_output_tokens: u("priority_long_context_reasoning_output_tokens"),
        }
    }
}

pub struct HourlyAccumulator {
    pub buckets: BTreeMap<String, BucketTotals>,
    pub touched: Vec<String>,
    pub project_buckets: BTreeMap<String, (String, BucketTotals)>,
    pub project_touched: Vec<String>,
}

impl HourlyAccumulator {
    pub fn from_cursors(store: &CursorStore) -> Self {
        let mut buckets = BTreeMap::new();
        if let Some(hourly_buckets) = store
            .core
            .get("hourly")
            .and_then(|h| h.get("buckets"))
            .and_then(|b| b.as_object())
        {
            for (k, v) in hourly_buckets {
                let totals_val = v.get("totals").unwrap_or(v);
                buckets.insert(k.clone(), BucketTotals::from_json(totals_val));
            }
        }
        let mut project_buckets = BTreeMap::new();
        if let Some(pb) = store
            .core
            .get("projectHourly")
            .and_then(|h| h.get("buckets"))
            .and_then(|b| b.as_object())
        {
            for (k, v) in pb {
                let totals_val = v.get("totals").unwrap_or(v);
                let pref = v
                    .get("project_ref")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                project_buckets.insert(k.clone(), (pref, BucketTotals::from_json(totals_val)));
            }
        }
        Self {
            buckets,
            touched: Vec::new(),
            project_buckets,
            project_touched: Vec::new(),
        }
    }

    pub fn add_bucket(&mut self, source: &str, model: &str, hour_start: &str, delta: &BucketTotals) {
        let key = format!("{source}|{model}|{hour_start}");
        let entry = self.buckets.entry(key.clone()).or_default();
        entry.add_delta(delta);
        if !self.touched.contains(&key) {
            self.touched.push(key);
        }
    }

    pub fn add_project_bucket(
        &mut self,
        project_key: &str,
        project_ref: Option<&str>,
        source: &str,
        hour_start: &str,
        delta: &BucketTotals,
    ) {
        let key = format!("{project_key}|{source}|{hour_start}");
        let entry = self
            .project_buckets
            .entry(key.clone())
            .or_insert_with(|| (project_ref.unwrap_or("").to_string(), BucketTotals::default()));
        if entry.0.is_empty() {
            if let Some(r) = project_ref {
                entry.0 = r.to_string();
            }
        }
        entry.1.add_delta(delta);
        if !self.project_touched.contains(&key) {
            self.project_touched.push(key);
        }
    }

    pub fn flush_into(
        &self,
        store: &mut CursorStore,
        queue_path: &Path,
        project_queue_path: &Path,
    ) -> Result<(usize, usize)> {
        let mut q_rows = Vec::new();
        let hourly_obj = store
            .core
            .entry("hourly".to_string())
            .or_insert_with(|| json!({ "version": 1, "buckets": {} }));
        let buckets_map = hourly_obj
            .as_object_mut()
            .unwrap()
            .entry("buckets".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .unwrap();

        for key in &self.touched {
            if let Some(totals) = self.buckets.get(key) {
                let parts: Vec<&str> = key.splitn(3, '|').collect();
                if parts.len() == 3 {
                    let mut m = serde_json::Map::new();
                    m.insert("source".to_string(), json!(parts[0]));
                    m.insert("model".to_string(), json!(parts[1]));
                    m.insert("hour_start".to_string(), json!(parts[2]));
                    totals.to_json_fields(&mut m);
                    let qk = format!(
                        "{}|{}|{}|{}|{}|{}|{}|{}|{}",
                        totals.input_tokens,
                        totals.cached_input_tokens,
                        totals.cache_creation_input_tokens,
                        totals.output_tokens,
                        totals.reasoning_output_tokens,
                        totals.total_tokens,
                        totals.billable_total_tokens,
                        totals.total_cost_usd,
                        totals.conversation_count,
                    );
                    let row = Value::Object(m.clone());
                    q_rows.push(row);
                    buckets_map.insert(
                        key.clone(),
                        json!({
                            "source": parts[0],
                            "model": parts[1],
                            "hour_start": parts[2],
                            "totals": Value::Object(m),
                            "queuedKey": qk,
                        }),
                    );
                }
            }
        }
        let bw = append_queue_rows(queue_path, &q_rows)?;

        let mut pq_rows = Vec::new();
        let proj_obj = store
            .core
            .entry("projectHourly".to_string())
            .or_insert_with(|| json!({ "version": 1, "buckets": {} }));
        let pb_map = proj_obj
            .as_object_mut()
            .unwrap()
            .entry("buckets".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .unwrap();

        for key in &self.project_touched {
            if let Some((pref, totals)) = self.project_buckets.get(key) {
                let parts: Vec<&str> = key.splitn(3, '|').collect();
                if parts.len() == 3 {
                    let mut m = serde_json::Map::new();
                    m.insert("project_key".to_string(), json!(parts[0]));
                    if !pref.is_empty() {
                        m.insert("project_ref".to_string(), json!(pref));
                    }
                    m.insert("source".to_string(), json!(parts[1]));
                    m.insert("hour_start".to_string(), json!(parts[2]));
                    totals.to_json_fields(&mut m);
                    let qk = format!(
                        "{}|{}|{}|{}|{}|{}|{}|{}|{}",
                        totals.input_tokens,
                        totals.cached_input_tokens,
                        totals.cache_creation_input_tokens,
                        totals.output_tokens,
                        totals.reasoning_output_tokens,
                        totals.total_tokens,
                        totals.billable_total_tokens,
                        totals.total_cost_usd,
                        totals.conversation_count,
                    );
                    let row = Value::Object(m.clone());
                    pq_rows.push(row);
                    pb_map.insert(
                        key.clone(),
                        json!({
                            "project_key": parts[0],
                            "project_ref": pref,
                            "source": parts[1],
                            "hour_start": parts[2],
                            "totals": Value::Object(m),
                            "queuedKey": qk,
                        }),
                    );
                }
            }
        }
        let pw = append_queue_rows(project_queue_path, &pq_rows)?;
        Ok((bw, pw))
    }
}

pub fn run_sync_pass(home: &Path, tracker_dir: &Path, machine_id: &str, opts: &SyncOptions) -> Result<SyncSummary> {
    let lock_path = tracker_dir.join("sync.lock");
    let _lock = if opts.wait_for_lock {
        match ProcessLock::acquire_wait(&lock_path, 90_000)? {
            Some(l) => l,
            None => {
                return Ok(SyncSummary {
                    skipped: true,
                    lock_debris: true,
                    ..Default::default()
                })
            }
        }
    } else {
        match ProcessLock::try_acquire_or_reclaim(&lock_path)? {
            AcquireOutcome::Acquired(l) => l,
            AcquireOutcome::Skipped(r) => {
                return Ok(SyncSummary {
                    skipped: true,
                    lock_debris: r == crate::fs_util::LockSkipReason::LockDebris,
                    ..Default::default()
                })
            }
        }
    };

    let mut store = open_cursor_store(tracker_dir)?;
    let mut acc = HourlyAccumulator::from_cursors(&store);
    let mut project_cache: HashMap<String, Option<(String, Option<String>)>> = HashMap::new();
    let mut files_processed = 0usize;
    let mut skipped_files = 0usize;

    let codex_res = codex::collect_codex(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;
    files_processed += codex_res.files_processed;
    skipped_files += codex_res.skipped_files;

    let claude_res = claude::collect_claude(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;
    files_processed += claude_res.files_processed;

    files_processed += zcode::collect_zcode(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;

    files_processed += antigravity::collect_antigravity(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;

    files_processed += dsh::collect_dsh(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;

    files_processed += pi::collect_pi(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;

    files_processed += others::collect_others(
        home,
        tracker_dir,
        machine_id,
        &mut store,
        &mut acc,
        &mut project_cache,
    )?;

    let queue_path = tracker_dir.join("queue.jsonl");
    let project_queue_path = tracker_dir.join("project.queue.jsonl");
    let (bw, pw) = acc.flush_into(&mut store, &queue_path, &project_queue_path)?;
    store.commit()?;

    Ok(SyncSummary {
        skipped: false,
        lock_debris: false,
        files_processed,
        buckets_written: bw,
        project_buckets_written: pw,
        skipped_files,
    })
}

pub fn cached_project_for_cwd(
    cwd: &str,
    machine_id: &str,
    cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Option<(String, Option<String>)> {
    if let Some(hit) = cache.get(cwd) {
        return hit.clone();
    }
    let res = resolve_project_meta_for_path(Path::new(cwd), machine_id);
    cache.insert(cwd.to_string(), res.clone());
    res
}
