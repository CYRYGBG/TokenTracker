use crate::collectors::{cached_project_for_cwd, BucketTotals, HourlyAccumulator};
use crate::cursors::CursorStore;
use crate::queue::{ms_to_utc_half_hour_start, to_utc_half_hour_start};
use anyhow::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const EXTRACTOR_REVISION: i64 = 4;

fn decode_varint(buf: &[u8], mut offset: usize) -> Option<(u64, usize)> {
    let mut res: u64 = 0;
    for count in 0..10 {
        if offset >= buf.len() {
            return None;
        }
        let b = buf[offset];
        offset += 1;
        if count == 9 && b > 1 {
            return None;
        }
        res |= ((b & 0x7f) as u64) << (count * 7);
        if (b & 0x80) == 0 {
            return Some((res, offset));
        }
    }
    None
}

#[derive(Clone, Copy)]
enum ProtoVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

struct ProtoField<'a> {
    num: u64,
    val: ProtoVal<'a>,
}

fn proto_fields(buf: &[u8]) -> Option<Vec<ProtoField<'_>>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < buf.len() {
        let (tag, next) = decode_varint(buf, off)?;
        off = next;
        let num = tag >> 3;
        let wire = tag & 7;
        if num == 0 {
            return None;
        }
        match wire {
            0 => {
                let (v, vn) = decode_varint(buf, off)?;
                off = vn;
                out.push(ProtoField {
                    num,
                    val: ProtoVal::Varint(v),
                });
            }
            2 => {
                let (len, ln) = decode_varint(buf, off)?;
                off = ln;
                let len = usize::try_from(len).ok()?;
                if len > buf.len().saturating_sub(off) {
                    return None;
                }
                out.push(ProtoField {
                    num,
                    val: ProtoVal::Bytes(&buf[off..off + len]),
                });
                off += len;
            }
            1 => {
                if buf.len().saturating_sub(off) < 8 {
                    return None;
                }
                off += 8;
            }
            5 => {
                if buf.len().saturating_sub(off) < 4 {
                    return None;
                }
                off += 4;
            }
            _ => return None,
        }
    }
    Some(out)
}

fn field_bytes<'a>(fields: &[ProtoField<'a>], num: u64) -> Option<&'a [u8]> {
    fields.iter().find_map(|f| match (f.num == num, f.val) {
        (true, ProtoVal::Bytes(b)) => Some(b),
        _ => None,
    })
}

fn field_varint(fields: &[ProtoField<'_>], num: u64) -> Option<u64> {
    fields.iter().find_map(|f| match (f.num == num, f.val) {
        (true, ProtoVal::Varint(v)) => Some(v),
        _ => None,
    })
}

fn decode_proto_timestamp_ms(buf: Option<&[u8]>) -> Option<i64> {
    let b = buf?;
    let fs = proto_fields(b)?;
    let sec = field_varint(&fs, 1)? as i64;
    let nano = field_varint(&fs, 2).unwrap_or(0) as i64;
    let ms = sec.saturating_mul(1000) + nano / 1_000_000;
    if ms >= 1_577_836_800_000 && ms <= 8_640_000_000_000_000 {
        Some(ms)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct GenInfo {
    model: Option<String>,
    generation_identity: String,
    last_step_index: Option<i64>,
    has_usage: bool,
    uncached_input: u64,
    cached_input: u64,
    cache_write: u64,
    output_tokens: u64,
    reasoning_output: u64,
    timestamp_ms: Option<i64>,
    inherited: bool,
}

fn extract_gen_info(buf: &[u8], idx: i64) -> Option<GenInfo> {
    let root = proto_fields(buf)?;
    let f1 = field_bytes(&root, 1)?;
    let inner = proto_fields(f1)?;

    let model = field_bytes(&inner, 19)
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut last_step_index = None;
    for f in &inner {
        if f.num == 20 {
            if let ProtoVal::Bytes(b) = f.val {
                if let Some(kv) = proto_fields(b) {
                    if let (Some(k), Some(v)) = (field_bytes(&kv, 1), field_bytes(&kv, 2)) {
                        if k == b"last_step_index" {
                            if let Ok(s) = std::str::from_utf8(v) {
                                if let Ok(n) = s.trim().parse::<i64>() {
                                    last_step_index = Some(n);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut has_usage = false;
    let mut uncached_input = 0u64;
    let mut cached_input = 0u64;
    let mut cache_write = 0u64;
    let mut output_tokens = 0u64;
    let mut reasoning_output = 0u64;
    let mut response_id: Option<String> = None;

    if let Some(f4) = field_bytes(&inner, 4) {
        if let Some(f4_fields) = proto_fields(f4) {
            response_id = field_bytes(&f4_fields, 11)
                .and_then(|b| std::str::from_utf8(b).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let p_tok = field_varint(&f4_fields, 2);
            let w_tok = field_varint(&f4_fields, 4);
            let c_tok = field_varint(&f4_fields, 5);
            let o_tok = field_varint(&f4_fields, 3);
            let t_tok = field_varint(&f4_fields, 10);
            let r_tok = field_varint(&f4_fields, 9);
            if [p_tok, w_tok, c_tok, o_tok, t_tok, r_tok]
                .into_iter()
                .any(|x| x.is_some())
            {
                has_usage = true;
                uncached_input = p_tok.filter(|&v| v < (1u64 << 53)).unwrap_or(0);
                cache_write = w_tok.filter(|&v| v < (1u64 << 53)).unwrap_or(0);
                cached_input = c_tok.filter(|&v| v < (1u64 << 53)).unwrap_or(0);
                output_tokens = o_tok.filter(|&v| v < (1u64 << 53)).unwrap_or(0);
                reasoning_output = r_tok.filter(|&v| v < (1u64 << 53)).unwrap_or(0);
            }
        }
    }

    let timestamp_ms = field_bytes(&inner, 9)
        .and_then(|b| proto_fields(b))
        .and_then(|f9| field_bytes(&f9, 4))
        .and_then(|b| decode_proto_timestamp_ms(Some(b)));

    Some(GenInfo {
        model,
        generation_identity: response_id.unwrap_or_else(|| format!("generation:{idx}")),
        last_step_index,
        has_usage,
        uncached_input,
        cached_input,
        cache_write,
        output_tokens,
        reasoning_output,
        timestamp_ms,
        inherited: false,
    })
}

fn is_uuid_like(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter().enumerate().all(|(i, c)| {
            i == 8 || i == 13 || i == 18 || i == 23 || c.is_ascii_hexdigit()
        })
}

fn antigravity_reported_totals(
    input: u64,
    output: u64,
    cached: u64,
    written: u64,
    reasoning: u64,
) -> Option<BucketTotals> {
    let reas = reasoning.min(output);
    let vis_out = output.saturating_sub(reas);
    let total = input + output + cached + written;
    if total == 0 {
        return None;
    }
    Some(BucketTotals {
        input_tokens: input,
        cached_input_tokens: cached,
        cache_creation_input_tokens: written,
        output_tokens: vis_out,
        reasoning_output_tokens: reas,
        total_tokens: total,
        billable_total_tokens: total,
        conversation_count: 1,
        ..Default::default()
    })
}

struct DbSnapshot {
    generations_by_step: HashMap<i64, GenInfo>,
    generations: HashMap<String, GenInfo>,
    native_steps: HashMap<i64, (BucketTotals, Option<String>, Option<String>, Option<i64>)>,
    inherited_steps: HashSet<i64>,
    step_times: HashMap<i64, i64>,
    cwd: Option<String>,
    created_at_ms: Option<i64>,
}

fn read_antigravity_db(db_path: &Path) -> Option<DbSnapshot> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));

    let session_id = db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    let mut tables = HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for r in rows.flatten() {
                tables.insert(r);
            }
        }
    }

    let mut step_times = HashMap::new();
    let mut cwd = None;
    let mut created_at_ms = None;

    if tables.contains("trajectory_metadata_blob") {
        if let Ok(mut stmt) = conn.prepare("SELECT data FROM trajectory_metadata_blob") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)) {
                for blob in rows.flatten() {
                    if let Some(root) = proto_fields(&blob) {
                        if let Some(t) = decode_proto_timestamp_ms(field_bytes(&root, 2)) {
                            created_at_ms = Some(created_at_ms.unwrap_or(t));
                        }
                        if let Some(f1) = field_bytes(&root, 1).and_then(proto_fields) {
                            if let Some(uri_b) = field_bytes(&f1, 1) {
                                if let Ok(uri) = std::str::from_utf8(uri_b) {
                                    if let Ok(parsed) = url::Url::parse(uri) {
                                        if parsed.scheme() == "file" {
                                            if let Ok(p) = parsed.to_file_path() {
                                                cwd = Some(p.to_string_lossy().to_string());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut gens_by_idx: Vec<(i64, GenInfo)> = Vec::new();
    if tables.contains("gen_metadata") {
        if let Ok(mut stmt) = conn.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))) {
                for (idx, blob) in rows.flatten() {
                    if let Some(info) = extract_gen_info(&blob, idx) {
                        gens_by_idx.push((idx, info));
                    }
                }
            }
        }
    }

    let gen_map_by_idx: HashMap<i64, GenInfo> = gens_by_idx.iter().cloned().collect();
    let mut step_borrowed: HashMap<i64, bool> = HashMap::new();
    let mut inherited_steps = HashSet::new();
    let mut inherited_gen_indices = HashSet::new();
    let mut owned_gen_indices = HashSet::new();
    let mut native_steps = HashMap::new();

    if tables.contains("steps") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT idx, status, metadata FROM steps WHERE step_type=15 ORDER BY idx")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            }) {
                for (idx, status, blob) in rows.flatten() {
                    if let Some(fs) = proto_fields(&blob) {
                        if let Some(ts) = decode_proto_timestamp_ms(field_bytes(&fs, 1))
                            .or_else(|| decode_proto_timestamp_ms(field_bytes(&fs, 32)))
                        {
                            step_times.insert(idx, ts);
                        }
                        let ref_fields = field_bytes(&fs, 20).and_then(proto_fields);
                        let gen_idx = ref_fields
                            .as_ref()
                            .and_then(|rf| field_varint(rf, 3))
                            .unwrap_or(0) as i64;
                        let origin = ref_fields
                            .as_ref()
                            .and_then(|rf| field_bytes(rf, 4))
                            .and_then(|b| std::str::from_utf8(b).ok())
                            .unwrap_or("");
                        let has_origin = is_uuid_like(origin);
                        let borrowed = has_origin && !origin.eq_ignore_ascii_case(&session_id);
                        if has_origin {
                            step_borrowed.insert(idx, borrowed);
                            if borrowed {
                                inherited_steps.insert(idx);
                                inherited_gen_indices.insert(gen_idx);
                            } else {
                                owned_gen_indices.insert(gen_idx);
                            }
                        }
                        if status == 3 && !borrowed {
                            if let (Some(u_b), Some(c_b)) =
                                (field_bytes(&fs, 9), field_bytes(&fs, 1))
                            {
                                if let (Some(uf), Some(cf)) = (proto_fields(u_b), proto_fields(c_b))
                                {
                                    let r_tok = field_varint(&uf, 9).unwrap_or(0);
                                    let vis = field_varint(&uf, 10);
                                    let out = match vis {
                                        Some(v) => v.saturating_add(r_tok),
                                        None => field_varint(&uf, 3).unwrap_or(0),
                                    };
                                    if let Some(tot) = antigravity_reported_totals(
                                        field_varint(&uf, 2).unwrap_or(0),
                                        out,
                                        field_varint(&uf, 5).unwrap_or(0),
                                        field_varint(&uf, 4).unwrap_or(0),
                                        r_tok,
                                    ) {
                                        let millis = decode_proto_timestamp_ms(Some(c_b))
                                            .or_else(|| {
                                                let s = field_varint(&cf, 1)? as i64;
                                                let n = field_varint(&cf, 2).unwrap_or(0) as i64;
                                                Some(s * 1000 + n / 1_000_000)
                                            });
                                        let gen_ref = gen_map_by_idx.get(&gen_idx);
                                        native_steps.insert(
                                            idx,
                                            (
                                                tot,
                                                gen_ref.and_then(|g| g.model.clone()),
                                                gen_ref.map(|g| g.generation_identity.clone()),
                                                millis,
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut generations_by_step = HashMap::new();
    let mut generations = HashMap::new();
    for (idx, mut info) in gens_by_idx {
        let produced_borrowed = info
            .last_step_index
            .and_then(|s| step_borrowed.get(&(s + 1)).copied());
        if produced_borrowed.unwrap_or(
            inherited_gen_indices.contains(&idx) && !owned_gen_indices.contains(&idx),
        ) {
            info.inherited = true;
        }
        if info.has_usage && !info.inherited {
            generations
                .entry(info.generation_identity.clone())
                .or_insert_with(|| info.clone());
        }
        if let Some(last_step) = info.last_step_index {
            let preferred = generations
                .get(&info.generation_identity)
                .cloned()
                .unwrap_or(info);
            generations_by_step.insert(last_step + 1, preferred);
        }
    }

    Some(DbSnapshot {
        generations_by_step,
        generations,
        native_steps,
        inherited_steps,
        step_times,
        cwd,
        created_at_ms,
    })
}

fn sha256_file_hex(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

fn stat_triplet(path: &Path) -> (u64, u64, f64) {
    let Ok(m) = fs::metadata(path) else {
        return (0, 0, 0.0);
    };
    let size = m.len();
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        m.ino()
    };
    #[cfg(not(unix))]
    let ino = 0u64;
    (ino, size, mtime)
}

fn discover_antigravity_transcripts(home: &Path) -> Vec<PathBuf> {
    let gemini_home = std::env::var("GEMINI_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".gemini"));
    let mut out = Vec::new();
    for dir_name in [
        "antigravity",
        "antigravity-ide",
        "antigravity-insiders",
        "antigravity-cli",
    ] {
        let brain = gemini_home.join(dir_name).join("brain");
        if !brain.is_dir() {
            continue;
        }
        for entry in WalkDir::new(&brain).max_depth(5).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "transcript.jsonl" {
                let norm = p.to_string_lossy().replace('\\', "/");
                if norm.contains("/.system_generated/logs/transcript.jsonl") {
                    out.push(p.to_path_buf());
                }
            }
        }
    }
    out.sort();
    out
}

fn resolve_db_for_transcript(transcript: &Path) -> Option<PathBuf> {
    let norm = transcript.to_string_lossy().replace('\\', "/");
    let idx = norm.find("/brain/")?;
    let root = &norm[..idx];
    let rest = &norm[idx + "/brain/".len()..];
    let uuid = rest.split('/').next()?;
    if uuid.is_empty() {
        return None;
    }
    Some(PathBuf::from(root).join("conversations").join(format!("{uuid}.db")))
}

fn normalize_ag_model(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => "gemini-2.5-pro".to_string(),
    }
}

fn parse_model_selection(content: &str) -> Option<String> {
    for marker in ["\"model\":\"", "\"model\": \"", "model=", "Selected model: "] {
        if let Some(pos) = content.find(marker) {
            let tail = &content[pos + marker.len()..];
            let end = tail
                .find(|c: char| c == '"' || c == '\'' || c.is_whitespace() || c == ',' || c == '}')
                .unwrap_or(tail.len());
            let cand = tail[..end].trim();
            if !cand.is_empty() && cand.len() < 120 {
                return Some(cand.to_string());
            }
        }
    }
    None
}

pub fn collect_antigravity(
    home: &Path,
    _tracker_dir: &Path,
    machine_id: &str,
    store: &mut CursorStore,
    acc: &mut HourlyAccumulator,
    project_cache: &mut HashMap<String, Option<(String, Option<String>)>>,
) -> Result<usize> {
    let transcripts = discover_antigravity_transcripts(home);
    if transcripts.is_empty() {
        return Ok(0);
    }

    let mut processed = 0usize;
    for transcript in transcripts {
        let key = transcript.to_string_lossy().to_string();
        let (ino, size, mtime) = stat_triplet(&transcript);
        let db_path = resolve_db_for_transcript(&transcript);
        let db_exists = db_path.as_ref().map(|p| p.is_file()).unwrap_or(false);
        let (db_ino, db_size, db_mtime) = db_path
            .as_ref()
            .filter(|p| p.is_file())
            .map(|p| stat_triplet(p))
            .unwrap_or((0, 0, 0.0));
        let wal_path = db_path.as_ref().map(|p| PathBuf::from(format!("{}-wal", p.display())));
        let (_, wal_size, wal_mtime) = wal_path
            .as_ref()
            .filter(|p| p.is_file())
            .map(|p| stat_triplet(p))
            .unwrap_or((0, 0, 0.0));

        let prev = store.get_file_cursor(&key).cloned();
        if let Some(ref p) = prev {
            let rev = p.get("extractorRevision").and_then(|v| v.as_i64()).unwrap_or(0);
            let complete = p
                .get("contributionsComplete")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let same_t = p.get("inode").and_then(|v| v.as_u64()) == Some(ino)
                && p.get("size").and_then(|v| v.as_u64()) == Some(size)
                && (p.get("mtimeMs").and_then(|v| v.as_f64()).unwrap_or(-1.0) - mtime).abs() < 1.0;
            let same_db = p.get("dbExists").and_then(|v| v.as_bool()) == Some(db_exists)
                && p.get("dbInode").and_then(|v| v.as_u64()).unwrap_or(0) == db_ino
                && p.get("dbSize").and_then(|v| v.as_u64()).unwrap_or(0) == db_size
                && p.get("dbWalSize").and_then(|v| v.as_u64()).unwrap_or(0) == wal_size
                && (p.get("dbMtimeMs").and_then(|v| v.as_f64()).unwrap_or(0.0) - db_mtime).abs()
                    < 1.0
                && (p.get("dbWalMtimeMs").and_then(|v| v.as_f64()).unwrap_or(0.0) - wal_mtime)
                    .abs()
                    < 1.0;
            if rev >= EXTRACTOR_REVISION && complete && same_t && same_db {
                continue;
            }
        }

        let Ok(raw_bytes) = fs::read(&transcript) else {
            continue;
        };
        let transcript_hash = sha256_file_hex(&transcript).unwrap_or_default();
        let text = String::from_utf8_lossy(&raw_bytes);
        let lines: Vec<&str> = text.lines().collect();

        let prev_hash = prev
            .as_ref()
            .and_then(|p| p.get("transcriptHash"))
            .and_then(|v| v.as_str());
        let prev_last_line = prev
            .as_ref()
            .and_then(|p| p.get("lastLine"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let same_rev = prev
            .as_ref()
            .and_then(|p| p.get("extractorRevision"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            >= EXTRACTOR_REVISION;

        let can_resume = same_rev
            && prev_hash.is_some()
            && prev_last_line <= lines.len()
            && (prev_hash == Some(transcript_hash.as_str())
                || prev
                    .as_ref()
                    .and_then(|p| p.get("size"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
                    <= size);

        let db = db_path
            .as_ref()
            .filter(|p| p.is_file())
            .and_then(|p| read_antigravity_db(p));

        let scan_start = if can_resume { prev_last_line } else { 0 };
        let mut current_model = if can_resume {
            prev.as_ref()
                .and_then(|p| p.get("currentModel"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        } else {
            None
        };
        let mut prev_ctx_tokens = if can_resume {
            prev.as_ref()
                .and_then(|p| p.get("previousContextTokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        } else {
            0
        };
        let mut last_ctx_tokens = if can_resume {
            prev.as_ref()
                .and_then(|p| p.get("contextTokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        } else {
            0
        };
        let mut seen_gens: HashSet<String> = HashSet::new();
        let mut seen_steps: HashSet<i64> = prev
            .as_ref()
            .filter(|_| can_resume)
            .and_then(|p| p.get("supplementedSteps"))
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_i64()).collect())
            .unwrap_or_default();

        for l in &lines[..scan_start.min(lines.len())] {
            if let Ok(ev) = serde_json::from_str::<Value>(l) {
                if ev.get("type").and_then(|v| v.as_str()) == Some("PLANNER_RESPONSE") {
                    if let Some(si) = ev.get("step_index").and_then(|v| v.as_i64()) {
                        if let Some(ref d) = db {
                            if let Some(g) = d.generations_by_step.get(&si) {
                                seen_gens.insert(g.generation_identity.clone());
                            }
                        }
                    }
                }
            }
        }

        let proj_meta = db
            .as_ref()
            .and_then(|d| d.cwd.as_deref())
            .and_then(|c| cached_project_for_cwd(c, machine_id, project_cache));

        let mut last_completed_line = scan_start;
        for (idx, line) in lines.iter().enumerate().skip(scan_start) {
            let Ok(ev) = serde_json::from_str::<Value>(line) else {
                break;
            };
            last_completed_line = idx + 1;
            let ev_type = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if ev_type == "USER_INPUT" || ev_type == "USER_SETTINGS_CHANGE" {
                if let Some(c) = ev.get("content").and_then(|v| v.as_str()) {
                    if let Some(m) = parse_model_selection(c) {
                        current_model = Some(m);
                    }
                }
            }
            if ev_type != "PLANNER_RESPONSE" {
                continue;
            }
            let step_idx = ev.get("step_index").and_then(|v| v.as_i64());
            if let Some(si) = step_idx {
                if let Some(ref d) = db {
                    if d.inherited_steps.contains(&si) {
                        continue;
                    }
                    if let Some((tot, nm, gid, ms_opt)) = d.native_steps.get(&si) {
                        if !seen_steps.contains(&si) {
                            let bstart = ms_opt
                                .and_then(ms_to_utc_half_hour_start)
                                .or_else(|| {
                                    ev.get("created_at")
                                        .and_then(|v| v.as_str())
                                        .and_then(to_utc_half_hour_start)
                                });
                            if let Some(bs) = bstart {
                                let mdl = normalize_ag_model(
                                    nm.as_deref().or(current_model.as_deref()),
                                );
                                acc.add_bucket("antigravity", &mdl, &bs, tot);
                                if let Some((ref pk, ref pref)) = proj_meta {
                                    acc.add_project_bucket(
                                        pk,
                                        pref.as_deref(),
                                        "antigravity",
                                        &bs,
                                        tot,
                                    );
                                }
                                seen_steps.insert(si);
                                if let Some(id) = gid {
                                    seen_gens.insert(id.clone());
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(g) = d.generations_by_step.get(&si) {
                        if g.inherited || seen_gens.contains(&g.generation_identity) {
                            continue;
                        }
                        if g.has_usage {
                            let bstart = ev
                                .get("created_at")
                                .and_then(|v| v.as_str())
                                .and_then(to_utc_half_hour_start)
                                .or_else(|| g.timestamp_ms.and_then(ms_to_utc_half_hour_start));
                            if let Some(bs) = bstart {
                                if let Some(tot) = antigravity_reported_totals(
                                    g.uncached_input,
                                    g.output_tokens,
                                    g.cached_input,
                                    g.cache_write,
                                    g.reasoning_output,
                                ) {
                                    let mdl = normalize_ag_model(
                                        g.model.as_deref().or(current_model.as_deref()),
                                    );
                                    acc.add_bucket("antigravity", &mdl, &bs, &tot);
                                    if let Some((ref pk, ref pref)) = proj_meta {
                                        acc.add_project_bucket(
                                            pk,
                                            pref.as_deref(),
                                            "antigravity",
                                            &bs,
                                            &tot,
                                        );
                                    }
                                    seen_gens.insert(g.generation_identity.clone());
                                }
                            }
                        }
                    }
                }
            }

            // Fallback transcript-level token estimate when DB didn't cover it
            if let Some(ctx) = ev
                .get("context_tokens_used")
                .or_else(|| ev.get("contextTokens"))
                .and_then(|v| v.as_u64())
            {
                let delta_in = ctx.saturating_sub(prev_ctx_tokens);
                prev_ctx_tokens = ctx;
                last_ctx_tokens = ctx;
                let out_est = ev
                    .get("output_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if (delta_in > 0 || out_est > 0) && db.is_none() {
                    if let Some(bs) = ev
                        .get("created_at")
                        .and_then(|v| v.as_str())
                        .and_then(to_utc_half_hour_start)
                    {
                        let tot = BucketTotals {
                            input_tokens: delta_in,
                            output_tokens: out_est,
                            total_tokens: delta_in + out_est,
                            billable_total_tokens: delta_in + out_est,
                            conversation_count: 1,
                            ..Default::default()
                        };
                        let mdl = normalize_ag_model(current_model.as_deref());
                        acc.add_bucket("antigravity", &mdl, &bs, &tot);
                        if let Some((ref pk, ref pref)) = proj_meta {
                            acc.add_project_bucket(
                                pk,
                                pref.as_deref(),
                                "antigravity",
                                &bs,
                                &tot,
                            );
                        }
                    }
                }
            }
        }

        // Supplement any owned DB generations uncovered by transcript
        if let Some(ref d) = db {
            let mut sorted_gens: Vec<(&String, &GenInfo)> = d.generations.iter().collect();
            sorted_gens.sort_by(|a, b| a.0.cmp(b.0));
            for (gid, g) in sorted_gens {
                if g.inherited || !g.has_usage || seen_gens.contains(gid) {
                    continue;
                }
                let si_time = g
                    .last_step_index
                    .and_then(|s| d.step_times.get(&(s + 1)).copied());
                let ts_ms = g.timestamp_ms.or(si_time).or(d.created_at_ms);
                if let Some(bs) = ts_ms.and_then(ms_to_utc_half_hour_start) {
                    if let Some(tot) = antigravity_reported_totals(
                        g.uncached_input,
                        g.output_tokens,
                        g.cached_input,
                        g.cache_write,
                        g.reasoning_output,
                    ) {
                        let mdl =
                            normalize_ag_model(g.model.as_deref().or(current_model.as_deref()));
                        acc.add_bucket("antigravity", &mdl, &bs, &tot);
                        if let Some((ref pk, ref pref)) = proj_meta {
                            acc.add_project_bucket(pk, pref.as_deref(), "antigravity", &bs, &tot);
                        }
                        if let Some(s) = g.last_step_index {
                            seen_steps.insert(s + 1);
                        }
                        seen_gens.insert(gid.clone());
                    }
                }
            }
        }

        let mut steps_vec: Vec<i64> = seen_steps.into_iter().collect();
        steps_vec.sort_unstable();
        store.set_file_cursor(
            &key,
            json!({
                "inode": ino,
                "size": size,
                "mtimeMs": mtime,
                "source": "antigravity",
                "transcriptHash": transcript_hash,
                "dbExists": db_exists,
                "dbInode": db_ino,
                "dbSize": db_size,
                "dbMtimeMs": db_mtime,
                "dbWalSize": wal_size,
                "dbWalMtimeMs": wal_mtime,
                "extractorRevision": EXTRACTOR_REVISION,
                "lastLine": last_completed_line,
                "contextTokens": last_ctx_tokens,
                "previousContextTokens": prev_ctx_tokens,
                "currentModel": current_model,
                "supplementedSteps": steps_vec,
                "contributionsComplete": true,
                "updatedAt": Utc::now().to_rfc3339(),
            }),
        );
        processed += 1;
    }

    Ok(processed)
}

pub fn normalize_antigravity_epoch_iso(ts_ms: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(ts_ms).map(|dt| dt.to_rfc3339())
}
