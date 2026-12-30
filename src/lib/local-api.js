const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const zlib = require("node:zlib");
const { promisify } = require("node:util");
const { spawn } = require("node:child_process");
const crypto = require("node:crypto");
const { setImmediate: yieldToRequests } = require("node:timers/promises");
const { createAsyncQueueReader } = require("./async-queue-reader");
// This fork removed the InsForge cloud (login / sync / leaderboard / billing)
// from the runtime path: local-api only serves local statistics endpoints.
const { resolveRuntimeConfig } = require("./runtime-config");
const {
  filterRowsByUsageScope,
  getSourceScope,
  listExcludedSources,
  normalizeUsageScope,
} = require("./source-metadata");
const { getOrCreateMachineId, computeStableMachineId } = require("./machine-id");
const { negotiateEncoding } = require("./accept-encoding");
const { isSupersededHourlySnapshot } = require("./upload-queue");
const { createLocalUsageTransfer, MAX_BYTES: LOCAL_USAGE_MAX_BYTES } = require("./local-usage-transfer");
// Personal fork: nothing waits for the local sync worker, so its outcome has
// to be recorded for the next request to report (see ./fork-sync-health).
const syncHealth = require("./fork-sync-health");

// Local sync children own their lifetime (#1055): the endpoint answers
// immediately and the child holds the sync lock until the whole scan finishes,
// so killing it on a wait window would discard uncommitted cursors forever.
const { filterRowsByProfile } = require("./profile-source");
const TRACKER_BIN = path.resolve(__dirname, "../../bin/tracker.js");
const MAX_DEVICE_NAME_LENGTH = 128;

function getSystemDeviceName() {
  try {
    const hostname = os.hostname()
      .replace(/[\u0000-\u001f\u007f]/g, "")
      .trim()
      .slice(0, MAX_DEVICE_NAME_LENGTH);
    return hostname || null;
  } catch {
    return null;
  }
}

// The sessions endpoint serializes ~9MB of row data. Building it twice in a
// row is pure duplicate work when the sidecar and pricing revision have not
// changed; keep the exact JSON bytes keyed by both. A short TTL also covers
// new source session files without requiring a sidecar rebuild; sync's
// writeAtomic() replaces the sidecar and invalidates immediately. Force-refresh
// requests bypass reads but still refresh the cache.
// Keyed by sidecar signature + pricing revision + query, so one entry per
// (include_buckets, range) variant the dashboard has open. Keep a few variants
// but bound the total bytes: the bucket-less summary is ~2.9MB raw while the
// full legacy variant is ~9MB.
const SESSIONS_RESPONSE_CACHE_MAX = 8;
const SESSIONS_RESPONSE_CACHE_MAX_BYTES = 32 * 1024 * 1024;
const SESSIONS_RESPONSE_CACHE_TTL_MS = 60 * 1000;
const sessionsResponseCache = new Map();


function rememberSessionsResponse(key, body) {
  const entry = { raw: body, gzip: null, br: null, expiresAt: Date.now() + SESSIONS_RESPONSE_CACHE_TTL_MS };
  if (!key) return entry;
  // Re-inserting moves the entry to the end, so eviction stays least-recently-used.
  sessionsResponseCache.delete(key);
  sessionsResponseCache.set(key, entry);
  while (sessionsResponseCache.size > SESSIONS_RESPONSE_CACHE_MAX
    || (sessionsResponseCache.size > 1 && sessionsResponseCacheBytes() > SESSIONS_RESPONSE_CACHE_MAX_BYTES)) {
    sessionsResponseCache.delete(sessionsResponseCache.keys().next().value);
  }
  return entry;
}

function getCachedSessionsResponse(key) {
  const entry = sessionsResponseCache.get(key);
  if (!entry) return null;
  if (entry.expiresAt <= Date.now()) {
    sessionsResponseCache.delete(key);
    return null;
  }
  return entry;
}

// Eviction budget measured on raw bodies only: compressed copies are derived
// lazily per accepted encoding and would otherwise double-count one entry.
function sessionsResponseCacheBytes() {
  let total = 0;
  for (const entry of sessionsResponseCache.values()) total += entry.raw.length;
  return total;
}

const gzipAsync = promisify(zlib.gzip);
const brotliCompressAsync = promisify(zlib.brotliCompress);

async function sendSessionsResponse(req, res, entry) {
  if (res.forkMeta) {
    const local = res.forkMeta.device === 'local' || res.forkMeta.device === res.forkMeta.machine_id;
    res.setHeader('X-TokenTracker-Account-View', local ? '0' : '1');
    res.setHeader('X-TokenTracker-Account-Fallback', local ? 'fork-local' : 'fork-webdav');
    res.setHeader('X-TokenTracker-Sync-Partial', res.forkMeta.partial ? '1' : '0');
  }
  const { encoding: accepted, identityAllowed } = negotiateEncoding(req.headers["accept-encoding"]);
  const notAcceptable = () => {
    const message = "Not Acceptable";
    res.writeHead(406, {
      "Content-Type": "text/plain; charset=utf-8",
      "Content-Length": Buffer.byteLength(message),
      "Cache-Control": "no-store",
      "Vary": "Accept-Encoding",
    });
    res.end(message);
  };
  if (!accepted && !identityAllowed) {
    notAcceptable();
    return;
  }
  let body = entry.raw;
  let encoding = null;
  if (entry.raw.length > 32 * 1024 && accepted === "br") {
    try {
      entry.br ||= brotliCompressAsync(entry.raw, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 5 } });
      body = await entry.br;
      encoding = "br";
    } catch (error) {
      entry.br = null;
      console.warn("[local-api] sessions brotli failed, serving identity:", error?.message || error);
    }
  } else if (entry.raw.length > 32 * 1024 && accepted === "gzip") {
    try {
      entry.gzip ||= gzipAsync(entry.raw);
      body = await entry.gzip;
      encoding = "gzip";
    } catch (error) {
      entry.gzip = null;
      console.warn("[local-api] sessions gzip failed, serving identity:", error?.message || error);
    }
  }
  if (!encoding && !identityAllowed) {
    notAcceptable();
    return;
  }
  const headers = {
    "Content-Type": "application/json",
    "Content-Length": body.length,
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
    "Vary": "Accept-Encoding",
  };
  if (encoding) headers["Content-Encoding"] = encoding;
  res.writeHead(200, headers);
  res.end(body);
}

// ---------------------------------------------------------------------------
// Per-model pricing — delegated to src/lib/pricing/
//   - CURATED overrides (kiro-*, hy3-*, composer-*, kimi-for-coding, etc.)
//   - LiteLLM live data (mainstream claude / gpt-5 / gemini), 24h disk-cached
//   - Bundled seed snapshot for first-install / offline fallback
// ---------------------------------------------------------------------------

const {
  MODEL_PRICING,
  getModelPricing,
  computeRowCost,
  computeRowTierCosts,
  ensurePricingLoaded,
  getPricingRevision,
  getModelPricingInfo,
} = require("./pricing");

const {
  computeClaudeCategoryBreakdown,
  unsupportedSourcePayload: unsupportedCategoryPayload,
} = require("./claude-categorizer");

const { computeCodexContextBreakdown } = require("./codex-context-breakdown");
const { computeGrokContextBreakdown } = require("./grok-context-breakdown");

const {
  deriveProjectKeyFromRef,
  CLAUDE_MEM_OBSERVER_PROJECT_REF,
} = require("./rollout");

// ---------------------------------------------------------------------------
// Queue data helpers
// ---------------------------------------------------------------------------

function resolveQueuePath() {
  const home = os.homedir();
  return path.join(home, (process.env.TOKENTRACKER_PERSONAL === "1" ? ".tokentracker-personal" : ".tokentracker"), "tracker", "queue.jsonl");
}

// Pseudo-project written by the pre-fix claude-mem observer attribution;
// mirrored Claude Code sessions, not a real repository. Excluded at read
// time so historical rows never surface on the Project Usage panel. Derived
// from rollout.js's ref so a rename there cannot silently desync the filter.
const CLAUDE_MEM_OBSERVER_PROJECT_KEY = deriveProjectKeyFromRef(
  CLAUDE_MEM_OBSERVER_PROJECT_REF,
);
const PROJECT_USAGE_MAX_ENTRIES = 10;

// Speed-tier subset columns surfaced by /usage-model-breakdown (issue 886):
// the Codex parser persists these on queue rows as annotations of the base
// columns ("how much of this row came from Fast/Ultrafast requests"), so the
// model breakdown can sum them per model without re-adding volume.
const SPEED_TIER_SUBSET_PREFIXES = ["priority_", "ultrafast_"];
const SPEED_TIER_SUBSET_TOKEN_FIELDS = [
  "input_tokens",
  "cached_input_tokens",
  "cache_creation_input_tokens",
  "output_tokens",
  "reasoning_output_tokens",
];
const MAX_TIME_ZONE_CACHE_ENTRIES = 16;
// Half-hour buckets: 65536 keys cover 3.7 years, so one full scan stays warm.
const MAX_ZONED_TIMESTAMP_CACHE_ENTRIES = 65536;
const AGGREGATION_BATCH_ROWS = 256;

// The native dashboard fans one refresh out across several local endpoints.
// Keep one immutable, deduped view of the current queue so those endpoints do
// not all read and JSON.parse the same append-only file. A file identity +
// nanosecond timestamp signature invalidates the cache immediately on append,
// in-place rewrite, or atomic replacement.
const dailyAggregationCache = new WeakMap();
const zonedPartsFormatters = new Map();
const zonedTimestampCache = new Map();

function compareCodeUnits(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

function boundedCacheSet(cache, key, value, maxEntries) {
  if (cache.has(key)) cache.delete(key);
  cache.set(key, value);
  while (cache.size > maxEntries) {
    cache.delete(cache.keys().next().value);
  }
}

function timeZoneContextKey({ timeZone, offsetMinutes } = {}) {
  return `${timeZone || ""}|${Number.isFinite(offsetMinutes) ? offsetMinutes : ""}|p${getPricingRevision()}`;
}

// Shared by project-usage-summary and project-usage-detail: reads the
// deduped project bucket log, drops the claude-mem pseudo project, and
// builds the from/to day-range predicate. Callers compute each row's day
// key ONCE (rowDayKey constructs an Intl.DateTimeFormat per call — the
// dominant per-row cost) and reuse it for both the range check and any
// day bucketing.
async function readProjectUsageContext(qp, url) {
  const from = url.searchParams.get("from") || "";
  const to = url.searchParams.get("to") || "";
  const timeZoneContext = getTimeZoneContext(url);
  const hasRange = Boolean(from || to);
  const dayInRange = (day) => {
    if (!hasRange) return true;
    if (!day) return false;
    return (!from || day >= from) && (!to || day <= to);
  };
  // time_window (#1073): narrow rows to the half-hour window alongside the
  // day range. localTimeFilter reads row.hour_start directly.
  const inWindow = url.searchParams?.has("time_window") ? localTimeFilter(url) : null;
  const projectQueuePath = path.join(path.dirname(qp), "project.queue.jsonl");
  const projectRows = (await require("./fork-view").projects(path.dirname(qp), url)).filter(
    (row) => row.project_key !== CLAUDE_MEM_OBSERVER_PROJECT_KEY,
  );
  const filteredProjectRows = typeof inWindow === "function" ? projectRows.filter(inWindow) : projectRows;
  return { from, to, timeZoneContext, hasRange, dayInRange, projectRows: filteredProjectRows };
}

// The entry aggregation shared by the project-usage-summary endpoint and the
// /api/fork/report aggregate: identical rows, ordering, limits and the
// per-source empty fallback.
async function buildProjectUsageSummaryEntries(qp, url, limit) {
  const { timeZoneContext, hasRange, dayInRange, projectRows } =
    await readProjectUsageContext(qp, url);

  const aggregateEntries = async (rows, keyOf, refOf) => {
    const byKey = new Map();
    let processed = 0;
    for (const row of rows) {
      if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
      if (hasRange && !dayInRange(rowDayKey(row, timeZoneContext))) continue;
      const key = keyOf(row);
      if (!byKey.has(key)) {
        byKey.set(key, {
          project_key: key,
          project_ref: refOf(row),
          total_tokens: 0,
          billable_total_tokens: 0,
          input_tokens: 0,
          output_tokens: 0,
          cached_input_tokens: 0,
          cache_creation_input_tokens: 0,
          reasoning_output_tokens: 0,
          conversation_count: 0,
          sourceTotals: new Map(),
        });
      }
      const agg = byKey.get(key);
      agg.total_tokens += Number(row.total_tokens || 0);
      agg.billable_total_tokens += Number(
        row.billable_total_tokens ?? row.total_tokens ?? 0,
      );
      agg.input_tokens += Number(row.input_tokens || 0);
      agg.output_tokens += Number(row.output_tokens || 0);
      agg.cached_input_tokens += Number(row.cached_input_tokens || 0);
      agg.cache_creation_input_tokens += Number(row.cache_creation_input_tokens || 0);
      agg.reasoning_output_tokens += Number(row.reasoning_output_tokens || 0);
      agg.conversation_count += Number(row.conversation_count || 0);
      if (!agg.project_ref) agg.project_ref = refOf(row);
      const src = row.source || "unknown";
      agg.sourceTotals.set(
        src,
        (agg.sourceTotals.get(src) || 0) + Number(row.total_tokens || 0),
      );
    }
    return Array.from(byKey.values())
      .sort((a, b) => b.billable_total_tokens - a.billable_total_tokens)
      .slice(0, limit)
      .map(({ sourceTotals, ...entry }) => ({
        ...entry,
        total_tokens: String(entry.total_tokens),
        billable_total_tokens: String(entry.billable_total_tokens),
        sources: Array.from(sourceTotals.entries())
          .sort((a, b) => b[1] - a[1])
          .map(([source, totalTokens]) => ({ source, total_tokens: totalTokens })),
      }));
  };

  let entries = await aggregateEntries(
    projectRows,
    (row) => row.project_key || "unknown",
    (row) => row.project_ref || "",
  );

  // If no project-attributed rows exist yet (user hasn't synced project
  // attribution, or never used a project-capable CLI), fall back to
  // per-source aggregation over the main queue so the panel isn't
  // totally empty. This path used to also exist for the non-empty case
  // and produce wrong numbers; keep it only as the empty fallback.
  if (entries.length === 0 && projectRows.length === 0) {
    entries = await aggregateEntries(
      await readQueueData(qp),
      (row) => row.source || "unknown",
      // Synthetic source-only row: leave project_ref empty rather than
      // fabricating `https://${src}.ai`, which resolves to unrelated
      // domains (e.g. codex.ai, cursor.ai) and was sent to the
      // dashboard as a clickable href before v0.11.1 / this commit.
      () => "",
    );
  }
  return entries;
}

// Same signature-based caching as readQueueData: the project-usage endpoints
// all fan out from one dashboard refresh, so without this every request
// re-read and re-parsed the whole append-only project queue.
const readProjectQueueData = createAsyncQueueReader({
  label: "readProjectQueueData",
  parseRow(row) {
    return {
      key: `${row.project_key || ""}|${row.source || ""}|${row.hour_start || ""}`,
      row: normalizeQueueRow(row),
    };
  },
});

function isLegacyInclusiveCodexRow(row) {
  if (!row || (row.source !== "codex" && row.source !== "every-code")) return false;
  const inputTokens = Number(row.input_tokens || 0);
  const cachedInputTokens = Number(row.cached_input_tokens || 0);
  const outputTokens = Number(row.output_tokens || 0);
  const totalTokens = Number(row.total_tokens || 0);
  if (!Number.isFinite(inputTokens) || !Number.isFinite(cachedInputTokens)) return false;
  if (cachedInputTokens <= 0 || inputTokens < cachedInputTokens) return false;
  // Legacy Codex queue rows stored input inclusive of cache reads, while
  // total_tokens remained input + output. Canonical rows keep input as pure
  // non-cached input, so cache-heavy legacy rows can be identified by this
  // exact invariant.
  return totalTokens === inputTokens + outputTokens;
}

function normalizeQueueRow(row) {
  let normalized = row;
  if (isLegacyInclusiveCodexRow(normalized)) {
    normalized = {
      ...normalized,
      input_tokens:
        Number(normalized.input_tokens || 0) - Number(normalized.cached_input_tokens || 0),
    };
  }
  // Legacy Cursor rows from versions ≤ 0.26.5 wrote billable_total_tokens = 0
  // for "Included in Pro" / "Enterprise" / "no charge" records (kind-based
  // gating in cursor-config.js#normalizeCursorUsage). The dashboard headline
  // sums billable_total_tokens across sources, so those rows silently
  // disappeared from the displayed total once any other source contributed
  // non-zero billable usage (GitHub issue #106). Treat billing and usage as
  // orthogonal: bump billable up to total_tokens at read time so historical
  // queue.jsonl entries render correctly without requiring a file rewrite.
  // Antigravity had the same symptom from e69e2746a (billable deleted during
  // the O(N) refactoring, leaving 167 local rows with billable=0 until the
  // parser fix). Apply the same read-time healing so upgraded installs show
  // correct heatmap / rolling numbers without a queue rewrite.
  const sourceName = String(normalized.source || "").toLowerCase();
  if (sourceName === "cursor" || sourceName === "antigravity") {
    const totalTokens = Number(normalized.total_tokens || 0);
    const billable = Number(normalized.billable_total_tokens || 0);
    if (totalTokens > 0 && billable < totalTokens) {
      normalized = { ...normalized, billable_total_tokens: totalTokens };
    }
  }
  return normalized;
}

const readQueueData = createAsyncQueueReader({
  label: "readQueueData",
  parseRow(row) {
    if (isSupersededHourlySnapshot(row)) {
      delete row.kind;
      delete row.superseded_hourly;
    } else if (row?.kind === "account_session_state" || row?.kind === "account_sync_watermark") return null;
    return {
      key: `${row.source || ""}|${row.model || ""}|${row.hour_start || ""}`,
      row: normalizeQueueRow(row),
    };
  },
});

function rowDayKey(row, timeZoneContext) {
  const hs = row.hour_start;
  if (!hs) return "";
  if (
    timeZoneContext &&
    (timeZoneContext.timeZone || Number.isFinite(timeZoneContext.offsetMinutes))
  ) {
    const key = getZonedDayKey(hs, timeZoneContext);
    if (key) return key;
  }
  return hs.slice(0, 10);
}

function aggregateByDay(rows, timeZoneContext = null) {
  const normalizedRows = Array.isArray(rows) ? rows : [];
  const cacheKey = timeZoneContextKey(timeZoneContext || {});
  let cachedByTimeZone = dailyAggregationCache.get(normalizedRows);
  if (cachedByTimeZone?.has(cacheKey)) {
    const cached = cachedByTimeZone.get(cacheKey);
    // Touch the entry so the small per-queue map behaves as an LRU.
    cachedByTimeZone.delete(cacheKey);
    cachedByTimeZone.set(cacheKey, cached);
    return cached;
  }

  if (!cachedByTimeZone) {
    cachedByTimeZone = new Map();
    dailyAggregationCache.set(normalizedRows, cachedByTimeZone);
  }
  const pending = buildDailyAggregates(normalizedRows, timeZoneContext).then((daily) => {
    // Pricing can refresh while a large aggregation yields. Rebuild consistently
    // with the current catalog instead of publishing a mix of two revisions.
    if (cacheKey !== timeZoneContextKey(timeZoneContext || {})) {
      cachedByTimeZone.delete(cacheKey);
      return aggregateByDay(normalizedRows, timeZoneContext);
    }
    return daily;
  }).catch((error) => {
    if (cachedByTimeZone.get(cacheKey) === pending) cachedByTimeZone.delete(cacheKey);
    throw error;
  });
  // Share both completed and in-flight aggregates across summary/daily/heatmap.
  boundedCacheSet(cachedByTimeZone, cacheKey, pending, MAX_TIME_ZONE_CACHE_ENTRIES);
  return pending;
}

async function buildDailyAggregates(normalizedRows, timeZoneContext) {
  const byDay = new Map();
  let processed = 0;
  for (const row of normalizedRows) {
    if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
    if (!row.hour_start) continue;
    const day = rowDayKey(row, timeZoneContext);
    if (!day) continue;
    if (!byDay.has(day)) {
      byDay.set(day, {
        day,
        total_tokens: 0,
        billable_total_tokens: 0,
        total_cost_usd: 0,
        input_tokens: 0,
        output_tokens: 0,
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_output_tokens: 0,
        conversation_count: 0,
      });
    }
    const a = byDay.get(day);
    a.total_tokens += row.total_tokens || 0;
    a.billable_total_tokens += row.billable_total_tokens ?? row.total_tokens ?? 0;
    a.total_cost_usd += computeRowCost(row);
    a.input_tokens += row.input_tokens || 0;
    a.output_tokens += row.output_tokens || 0;
    a.cached_input_tokens += row.cached_input_tokens || 0;
    a.cache_creation_input_tokens += row.cache_creation_input_tokens || 0;
    a.reasoning_output_tokens += row.reasoning_output_tokens || 0;
    a.conversation_count += row.conversation_count || 0;

    if (!a.models) {
      a.models = {};
    }
    const model = row.model || "unknown";
    a.models[model] = (a.models[model] || 0) + (row.total_tokens || 0);
  }
  const daily = Array.from(byDay.values()).sort((a, b) => compareCodeUnits(a.day, b.day));
  return daily;
}

function buildCodexCategoryFallbackFromQueue(queueRows, { from, to, timeZoneContext }) {
  const totals = {
    input_tokens: 0,
    cached_input_tokens: 0,
    cache_creation_input_tokens: 0,
    output_tokens: 0,
    reasoning_output_tokens: 0,
    total_tokens: 0,
  };
  let conversationCount = 0;

  for (const row of queueRows || []) {
    if ((row?.source || "") !== "codex") continue;
    if (!row.hour_start) continue;
    const day = rowDayKey(row, timeZoneContext);
    if (from && day < from) continue;
    if (to && day > to) continue;
    totals.input_tokens += Number(row.input_tokens || 0);
    totals.cached_input_tokens += Number(row.cached_input_tokens || 0);
    totals.cache_creation_input_tokens += Number(row.cache_creation_input_tokens || 0);
    totals.output_tokens += Number(row.output_tokens || 0);
    totals.reasoning_output_tokens += Number(row.reasoning_output_tokens || 0);
    totals.total_tokens += Number(row.total_tokens || 0);
    conversationCount += Number(row.conversation_count || 0);
  }

  return {
    source: "codex",
    scope: "supported",
    breakdown_status: "queue_fallback",
    totals,
    session_count: 0,
    message_count: conversationCount,
    fallback: "queue_totals",
    message_breakdown: {
      categories: [
        {
          key: "user_input",
          name: "User input",
          totals: {
            input_tokens: totals.input_tokens,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            output_tokens: 0,
            reasoning_output_tokens: 0,
            total_tokens: totals.input_tokens,
          },
        },
        {
          key: "conversation_history",
          name: "Conversation history",
          totals: {
            input_tokens: 0,
            cached_input_tokens: totals.cached_input_tokens,
            cache_creation_input_tokens: totals.cache_creation_input_tokens,
            output_tokens: 0,
            reasoning_output_tokens: 0,
            total_tokens: totals.cached_input_tokens + totals.cache_creation_input_tokens,
          },
        },
        {
          key: "assistant_response",
          name: "Assistant response",
          totals: {
            input_tokens: 0,
            cached_input_tokens: 0,
            cache_creation_input_tokens: 0,
            output_tokens: Math.max(0, totals.output_tokens - totals.reasoning_output_tokens),
            reasoning_output_tokens: 0,
            total_tokens: Math.max(0, totals.output_tokens - totals.reasoning_output_tokens),
          },
        },
      ].sort((a, b) => Number(b.totals.total_tokens || 0) - Number(a.totals.total_tokens || 0)),
      privacy: {
        includes_content: false,
        note: "Queue fallback includes aggregated token categories only; message text is never returned.",
      },
    },
    tool_calls_breakdown: {
      total_calls: 0,
      tools: [],
      categories: [],
      tools_total: 0,
      privacy: {
        includes_inputs: false,
        note: "Codex rollout sessions were unavailable; totals come from TokenTracker queue rows.",
      },
    },
    exec_command_breakdown: {
      by_type: [],
      by_exit: [],
    },
  };
}

function getRequestedUsageScope(url) {
  if (url.searchParams.get("include_account_level") === "1") return "all";
  return normalizeUsageScope(url.searchParams.get("scope"));
}

// ── Local achievements ───────────────────────────────────────────────────────
// Local-only badges (the cloud nine live in scripts/ops/user-badges.sql).
// Thresholds are ordered bronze → silver → gold → diamond. This module is the
// single server-side home for LOCAL thresholds; the dashboard renders whatever
// the payload says and embeds none of these numbers.
const LOCAL_BADGE_THRESHOLDS = {
  project_hopper: [3, 5, 10, 20], // distinct projects
  project_devotion: [1000000, 10000000, 100000000, 1000000000], // max tokens in one project
  night_owl: [5, 20, 60, 150], // active hour buckets between 00:00–05:59 local
};

const LOCAL_TIER_KEYS = ["bronze", "silver", "gold", "diamond"];

/**
 * Compute the local badge set from deduped queue rows.
 * Rows are replayed in hour_start order so each tier's `achieved` timestamp is
 * the hour at which the running metric first crossed that threshold. Local
 * time (night_owl) follows the caller's tz query params like every other
 * usage endpoint.
 */
function computeLocalAchievements(queueRows, projectRows, { timeZoneContext } = {}) {
  const sortByHour = (rows) =>
    rows
      .filter((row) => row && row.hour_start)
      .slice()
      .sort((a, b) => compareCodeUnits(String(a.hour_start), String(b.hour_start)));

  const trackers = {
    project_hopper: { value: 0, achieved: {}, meta: {} },
    project_devotion: { value: 0, achieved: {}, meta: {} },
    night_owl: { value: 0, achieved: {}, meta: {} },
  };

  const bump = (badgeId, newValue, atIso, meta) => {
    const tracker = trackers[badgeId];
    if (newValue <= tracker.value) return;
    tracker.value = newValue;
    if (meta) tracker.meta = meta;
    const thresholds = LOCAL_BADGE_THRESHOLDS[badgeId];
    for (let i = 0; i < thresholds.length; i += 1) {
      const tierKey = LOCAL_TIER_KEYS[i];
      if (newValue >= thresholds[i] && !tracker.achieved[tierKey]) {
        tracker.achieved[tierKey] = atIso;
      }
    }
  };

  const seenProjects = new Set();
  const perProjectTokens = new Map();
  for (const row of sortByHour(projectRows || [])) {
    const projectKey = row.project_key;
    const tokens = Number(row.total_tokens || 0);
    if (!projectKey || tokens <= 0) continue;
    if (!seenProjects.has(projectKey)) {
      seenProjects.add(projectKey);
      bump("project_hopper", seenProjects.size, row.hour_start);
    }
    const running = (perProjectTokens.get(projectKey) || 0) + tokens;
    perProjectTokens.set(projectKey, running);
    if (running > trackers.project_devotion.value) {
      bump("project_devotion", running, row.hour_start, { project_key: projectKey });
    }
  }

  const nightHours = new Set();
  for (const row of sortByHour(queueRows || [])) {
    if (Number(row.total_tokens || 0) <= 0) continue;
    if (nightHours.has(row.hour_start)) continue;
    const parts = getZonedParts(row.hour_start, timeZoneContext || {});
    if (!parts || parts.hour >= 6) continue;
    nightHours.add(row.hour_start);
    bump("night_owl", nightHours.size, row.hour_start);
  }

  return Object.entries(LOCAL_BADGE_THRESHOLDS).map(([badgeId, thresholds]) => {
    const tracker = trackers[badgeId];
    let tier = 0;
    for (let i = 0; i < thresholds.length; i += 1) {
      if (tracker.value >= thresholds[i]) tier = i + 1;
    }
    return {
      id: badgeId,
      tier,
      metric_value: tracker.value,
      thresholds: thresholds.slice(),
      lower_is_better: false,
      next_threshold: tier >= 4 ? null : thresholds[tier],
      achieved: {
        bronze: tracker.achieved.bronze || null,
        silver: tracker.achieved.silver || null,
        gold: tracker.achieved.gold || null,
        diamond: tracker.achieved.diamond || null,
      },
      meta: tracker.meta,
    };
  });
}

function getTimeZoneContext(url) {
  const tz = String(url.searchParams.get("tz") || "").trim();
  const rawOffset = Number(url.searchParams.get("tz_offset_minutes"));
  return {
    timeZone: tz || null,
    offsetMinutes: Number.isFinite(rawOffset) ? Math.trunc(rawOffset) : null,
  };
}

function resolveZonedEntry(date, { timeZone, offsetMinutes } = {}) {
  const isStringKey = typeof date === "string" && date.length > 0;
  const hasExplicitZone = Boolean(timeZone) || Number.isFinite(offsetMinutes);
  const zoneKey = isStringKey && hasExplicitZone
    ? `${timeZone || ""}|${Number.isFinite(offsetMinutes) ? Math.trunc(offsetMinutes) : ""}`
    : null;
  let zoneEntries = zoneKey ? zonedTimestampCache.get(zoneKey) : null;
  if (zoneEntries && zoneEntries.has(date)) {
    const hit = zoneEntries.get(date);
    zoneEntries.delete(date);
    zoneEntries.set(date, hit);
    return hit;
  }

  const dt = date instanceof Date ? date : new Date(date);
  if (!Number.isFinite(dt.getTime())) return null;

  let resolvedParts = null;
  let cacheable = false;
  if (timeZone && typeof Intl !== "undefined" && Intl.DateTimeFormat) {
    try {
      let formatter;
      if (zonedPartsFormatters.has(timeZone)) {
        formatter = zonedPartsFormatters.get(timeZone);
      } else {
        try {
          formatter = new Intl.DateTimeFormat("en-CA", {
            timeZone,
            year: "numeric",
            month: "2-digit",
            day: "2-digit",
            hour: "2-digit",
            minute: "2-digit",
            second: "2-digit",
            hourCycle: "h23",
          });
        } catch {
          // Cache invalid zone ids too; otherwise a bad local query would
          // throw once per queue row before falling back to its fixed offset.
          formatter = null;
        }
        boundedCacheSet(
          zonedPartsFormatters,
          timeZone,
          formatter,
          MAX_TIME_ZONE_CACHE_ENTRIES,
        );
      }
      if (formatter) {
        const parts = formatter.formatToParts(dt);
        let year = NaN;
        let month = NaN;
        let day = NaN;
        let hour = NaN;
        let minute = NaN;
        let second = NaN;
        for (let i = 0; i < parts.length; i += 1) {
          const part = parts[i];
          if (!part || !part.value) continue;
          if (part.type === "year") year = Number(part.value);
          else if (part.type === "month") month = Number(part.value);
          else if (part.type === "day") day = Number(part.value);
          else if (part.type === "hour") hour = Number(part.value);
          else if (part.type === "minute") minute = Number(part.value);
          else if (part.type === "second") second = Number(part.value);
        }
        if (
          Number.isFinite(year) &&
          Number.isFinite(month) &&
          Number.isFinite(day) &&
          Number.isFinite(hour) &&
          Number.isFinite(minute) &&
          Number.isFinite(second)
        ) {
          resolvedParts = { year, month, day, hour, minute, second };
          cacheable = true;
        }
      }
    } catch (_e) {
      // fall through
    }
  }

  if (!resolvedParts && Number.isFinite(offsetMinutes)) {
    const shifted = new Date(dt.getTime() + offsetMinutes * 60 * 1000);
    resolvedParts = {
      year: shifted.getUTCFullYear(),
      month: shifted.getUTCMonth() + 1,
      day: shifted.getUTCDate(),
      hour: shifted.getUTCHours(),
      minute: shifted.getUTCMinutes(),
      second: shifted.getUTCSeconds(),
    };
    cacheable = true;
  }

  if (!resolvedParts) {
    resolvedParts = {
      year: dt.getFullYear(),
      month: dt.getMonth() + 1,
      day: dt.getDate(),
      hour: dt.getHours(),
      minute: dt.getMinutes(),
      second: dt.getSeconds(),
    };
  }

  const entry = {
    parts: resolvedParts,
    dayKey: `${resolvedParts.year}-${String(resolvedParts.month).padStart(2, "0")}-${String(resolvedParts.day).padStart(2, "0")}`,
  };
  if (zoneKey && cacheable) {
    if (!zoneEntries) {
      zoneEntries = new Map();
      boundedCacheSet(zonedTimestampCache, zoneKey, zoneEntries, MAX_TIME_ZONE_CACHE_ENTRIES);
    }
    boundedCacheSet(zoneEntries, date, entry, MAX_ZONED_TIMESTAMP_CACHE_ENTRIES);
  }
  return entry;
}

function getZonedParts(date, timeZoneContext = {}) {
  const entry = resolveZonedEntry(date, timeZoneContext);
  return entry ? { ...entry.parts } : null;
}

function getZonedDayKey(date, timeZoneContext = {}) {
  const entry = resolveZonedEntry(date, timeZoneContext);
  return entry ? entry.dayKey : "";
}

function formatPartsDayKey(parts) {
  if (!parts) return "";
  return `${parts.year}-${String(parts.month).padStart(2, "0")}-${String(parts.day).padStart(2, "0")}`;
}

// Compare local wall-clock labels. This keeps both occurrences of a repeated
// DST hour and handles fractional offsets without inventing sub-bucket usage.
function localTimeFilter(url) {
  const raw = url.searchParams.get("time_window");
  if (!raw) return null;
  const [start, end, ...rest] = raw.split("/");
  const valid = (value, allowMidnight) => {
    if (!/^\d{4}-\d{2}-\d{2}T(?:(?:[01]\d|2[0-3]):(?:00|30)|24:00)$/.test(value)) return false;
    if (!allowMidnight && value.endsWith("T24:00")) return false;
    const date = value.slice(0, 10);
    const ms = Date.parse(date + "T00:00:00Z");
    return Number.isFinite(ms) && new Date(ms).toISOString().slice(0, 10) === date;
  };
  if (rest.length || !valid(start, false) || !valid(end, true) || start >= end) return false;
  const zone = getTimeZoneContext(url);
  return row => {
    const entry = resolveZonedEntry(row.hour_start, zone);
    if (!entry) return false;
    const time = entry.dayKey + "T" + String(entry.parts.hour).padStart(2, "0") + ":" + String(entry.parts.minute).padStart(2, "0");
    return time >= start && time < end;
  };
}

async function aggregateHourlyByDay(rows, dayKey, timeZoneContext) {
  const byHour = new Map();
  let processed = 0;
  for (const row of rows) {
    if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
    if (!row.hour_start) continue;
    const entry = resolveZonedEntry(row.hour_start, timeZoneContext || {});
    if (!entry || entry.dayKey !== dayKey) continue;
    const hourKey = `${dayKey}T${String(entry.parts.hour).padStart(2, "0")}:00:00`;
    if (!byHour.has(hourKey)) {
      byHour.set(hourKey, {
        hour: hourKey,
        total_tokens: 0,
        billable_total_tokens: 0,
        input_tokens: 0,
        output_tokens: 0,
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_output_tokens: 0,
        conversation_count: 0,
      });
    }
    const bucket = byHour.get(hourKey);
    bucket.total_tokens += row.total_tokens || 0;
    bucket.billable_total_tokens += row.billable_total_tokens ?? row.total_tokens ?? 0;
    bucket.input_tokens += row.input_tokens || 0;
    bucket.output_tokens += row.output_tokens || 0;
    bucket.cached_input_tokens += row.cached_input_tokens || 0;
    bucket.cache_creation_input_tokens += row.cache_creation_input_tokens || 0;
    bucket.reasoning_output_tokens += row.reasoning_output_tokens || 0;
    bucket.conversation_count += row.conversation_count || 0;

    if (!bucket.models) {
      bucket.models = {};
    }
    const model = row.model || "unknown";
    bucket.models[model] = (bucket.models[model] || 0) + (row.total_tokens || 0);
  }
  return Array.from(byHour.values()).sort((a, b) => compareCodeUnits(a.hour, b.hour));
}

// ---------------------------------------------------------------------------
// Sync helper
// ---------------------------------------------------------------------------


// Only send stable, allowlisted codes to native UI. Match before trimming
// stderr: a later provider warning can push the first one out of the tail.
function localSyncWarnings(stderr) {
  const text = String(stderr || "");
  const notices = [];
  if (/^Qoder(?: CN)? \(new\) sync: \d+ session paths? could not be read\b/m.test(text)) {
    notices.push("qoder_unreadable");
  }
  if (/^Cursor sync: /m.test(text)) notices.push("cursor_export_failed");
  return notices;
}

function trimOutput(value, max = 4000) {
  const t = String(value || "");
  return t.length <= max ? t : t.slice(t.length - max);
}

function parseCookieHeader(value) {
  const out = new Map();
  if (typeof value !== "string" || !value.trim()) return out;
  for (const part of value.split(";")) {
    const idx = part.indexOf("=");
    if (idx < 1) continue;
    const key = part.slice(0, idx).trim();
    const rawValue = part.slice(idx + 1).trim();
    if (key) out.set(key, rawValue);
  }
  return out;
}

const LOCAL_HOST_DNS_LABEL_RE = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
const PRODUCTION_HOSTNAMES = new Set(["tokentracker.cc", "www.tokentracker.cc"]);

function normalizeHostToken(hostname) {
  if (typeof hostname !== "string") return null;
  if (/[\u0000-\u001f\u007f]/.test(hostname)) return null;
  const raw = hostname.trim().toLowerCase();
  if (!raw || /[\s@/?#\\]/.test(raw)) return null;
  if (raw === "::1" || raw === "[::1]") return "::1";
  if (raw.includes(":")) return null;
  const h = raw.endsWith(".") ? raw.slice(0, -1) : raw;
  if (!h || h.startsWith(".") || h.endsWith(".") || h.includes("..") || h.length > 253) return null;
  return h;
}

function isBuiltinLoopbackHostname(hostname) {
  const h = normalizeHostToken(hostname);
  if (!h) return false;
  if (h === "127.0.0.1" || h === "::1" || h === "localhost") return true;
  if (!h.endsWith(".localhost")) return false;
  const prefix = h.slice(0, -".localhost".length);
  if (!prefix) return false;
  return prefix.split(".").every((label) => LOCAL_HOST_DNS_LABEL_RE.test(label));
}

function normalizeLocalHostAlias(value) {
  const h = normalizeHostToken(value);
  if (!h) return null;
  if (PRODUCTION_HOSTNAMES.has(h)) return null;
  if (/^\d+(?:\.\d+){3}$/.test(h) && h !== "127.0.0.1") return null;
  if (h === "::1") return "::1";
  if (!h.split(".").every((label) => LOCAL_HOST_DNS_LABEL_RE.test(label))) return null;
  return h;
}

function parseLocalHosts(input) {
  let items;
  if (typeof input === "string") {
    items = input.split(",");
  } else if (Array.isArray(input)) {
    items = input;
  } else {
    return [];
  }
  const seen = new Set();
  const out = [];
  for (const item of items) {
    const normalized = normalizeLocalHostAlias(item);
    if (!normalized || seen.has(normalized)) continue;
    seen.add(normalized);
    out.push(normalized);
  }
  return out;
}

function isLoopbackHostname(hostname, { localHosts = [] } = {}) {
  const h = normalizeHostToken(hostname);
  if (!h) return false;
  if (isBuiltinLoopbackHostname(h)) return true;
  return parseLocalHosts(localHosts).includes(h);
}

function hasAllowedLoopbackOrigin(headers = {}, { localHosts = [] } = {}) {
  const h = headers && typeof headers === "object" ? headers : {};
  const candidates = [h.origin, h.Origin, h.referer, h.Referer];
  for (const raw of candidates) {
    if (raw === undefined || raw === null) continue;
    if (typeof raw !== "string" || !raw.trim() || /[\u0000-\u001f\u007f]/.test(raw)) return false;
    try {
      const url = new URL(raw);
      if (url.protocol !== "http:" || url.username || url.password) return false;
      if (!isLoopbackHostname(url.hostname, { localHosts })) return false;
    } catch (_e) {
      return false;
    }
  }
  return true;
}

function isAllowedHostToken(rawHost, { localHosts = [] } = {}) {
  if (typeof rawHost !== "string" || !rawHost) return false;
  if (/[\s@/?#\\]/.test(rawHost) || /[\u0000-\u001f\u007f]/.test(rawHost)) return false;
  try {
    const parsed = new URL(`http://${rawHost}`);
    if (parsed.username || parsed.password || parsed.pathname !== "/" || parsed.search || parsed.hash) {
      return false;
    }
    return isLoopbackHostname(parsed.hostname, { localHosts });
  } catch (_e) {
    return false;
  }
}

function isAllowedHostHeader(headers = {}, { localHosts = [] } = {}) {
  const h = headers && typeof headers === "object" ? headers : {};
  const hostCandidates = [h.host, h.Host];
  for (const rawHost of hostCandidates) {
    if (rawHost === undefined || rawHost === null) continue;
    if (!isAllowedHostToken(rawHost, { localHosts })) return false;
  }
  const forwardedCandidates = [h["x-forwarded-host"], h["X-Forwarded-Host"]];
  for (const rawForwarded of forwardedCandidates) {
    if (rawForwarded === undefined || rawForwarded === null) continue;
    if (typeof rawForwarded !== "string" || !rawForwarded || /[\u0000-\u001f\u007f]/.test(rawForwarded)) {
      return false;
    }
    const tokens = rawForwarded.split(",");
    for (const token of tokens) {
      if (!isAllowedHostToken(token.trim(), { localHosts })) return false;
    }
  }
  return true;
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      try {
        const raw = Buffer.concat(chunks).toString("utf8");
        if (!raw.trim()) return resolve({});
        resolve(JSON.parse(raw));
      } catch (e) {
        reject(e);
      }
    });
    req.on("error", reject);
  });
}

function readBodyLimited(req, maxBytes) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let failed = false;
    req.on("data", (chunk) => {
      if (failed) return;
      total += chunk.length;
      if (total > maxBytes) {
        failed = true;
        reject(new Error(`Request body exceeds ${Math.ceil(maxBytes / 1024 / 1024)} MB`));
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => { if (!failed) resolve(Buffer.concat(chunks)); });
    req.on("error", (error) => { if (!failed) reject(error); });
  });
}

// Spawn one local `tracker sync` scan. Cloud-only flags (device tokens,
// backend env, publish-account/drain upload modes) were removed with the
// InsForge cloud; this only drives the local source scan.
function runSyncCommand(extraEnv = {}, opts = {}) {
  return new Promise((resolve, reject) => {
    const args = opts.trackerDataDir
      ? ["-e", `require(${JSON.stringify(path.resolve(__dirname, "../commands/sync.js"))}).cmdSync(process.argv.slice(1), ${JSON.stringify({ trackerDataDir: opts.trackerDataDir, home: path.dirname(opts.trackerDataDir), ...(opts.syncContext || {}) })}).catch(e => { console.error(e.message); process.exitCode = 1; })`, "--"]
      : [TRACKER_BIN, "sync"];
    if (opts.auto === true) args.push("--auto");
    if (opts.background === true) args.push("--background");
    if (opts.allLocalSources === true) args.push("--all-local-sources");
    if (opts.waitForLock === true) args.push("--wait-for-lock");
    const child = spawn(process.execPath, args, {
      env: { ...process.env, ...extraEnv },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    let settled = false;
    const finish = (fn, v) => {
      if (settled) return;
      settled = true;
      fn(v);
    };
    child.stdout?.on("data", (c) => {
      stdout += c;
    });
    child.stderr?.on("data", (c) => {
      stderr += c;
    });
    child.on("error", (e) => {
      finish(reject, Object.assign(e, { stdout: trimOutput(stdout), stderr: trimOutput(stderr) }));
    });
    child.on("close", (code) => {
      const r = { code: code ?? 1, stdout: trimOutput(stdout), stderr: trimOutput(stderr) };
      if (code === 0) {
        // Lock contention exits zero without inspecting any provider.
        // A skipped scan is not evidence that an earlier error has cleared.
        if (/^Sync skipped: (?:lock_busy|lock_debris)\b/m.test(stderr)) r.sync_skipped = true;
        const warnings = localSyncWarnings(stderr);
        if (warnings.length) r.sync_warnings = warnings;
        finish(resolve, r);
        return;
      }
      const error = Object.assign(
        new Error(r.stderr || r.stdout || `exit ${r.code}`),
        r,
      );
      if (/\bSYNC_BUSY\b/.test(`${r.stderr}\n${r.stdout}`)) {
        error.code = "SYNC_BUSY";
      }
      finish(reject, error);
    });
  });
}

// ---------------------------------------------------------------------------
// Project detection helpers
// ---------------------------------------------------------------------------

function parseGitUrl(url) {
  if (!url) return null;
  const ssh = url.match(/git@[^:]+:([^/]+)\/(.+?)(?:\.git)?$/);
  if (ssh) return { owner: ssh[1], repo: ssh[2] };
  const http = url.match(/https?:\/\/[^/]+\/([^/]+)\/(.+?)(?:\.git)?$/);
  if (http) return { owner: http[1], repo: http[2] };
  return null;
}

function extractProjectFromCwd(cwd) {
  const home = os.homedir();
  if (!cwd || cwd === home) return null;
  const rel = cwd.replace(home + "/", "");
  const parts = rel.split("/").filter((p) => p && !p.startsWith(".") && p !== "ext-global");
  return parts.length > 0 ? parts[0] : null;
}

function scanCodexProjects(projectMap) {
  const dir = path.join(os.homedir(), ".codex", "sessions");
  try {
    for (const year of fs.readdirSync(dir)) {
      const yp = path.join(dir, year);
      if (!fs.statSync(yp).isDirectory()) continue;
      for (const month of fs.readdirSync(yp)) {
        const mp = path.join(yp, month);
        if (!fs.statSync(mp).isDirectory()) continue;
        for (const day of fs.readdirSync(mp)) {
          const dp = path.join(mp, day);
          if (!fs.statSync(dp).isDirectory()) continue;
          const files = fs.readdirSync(dp).filter((f) => f.endsWith(".jsonl"));
          for (const file of files.slice(0, 200)) {
            try {
              const first = fs.readFileSync(path.join(dp, file), "utf8").split("\n")[0];
              const d = JSON.parse(first);
              if (d.git?.repository_url) {
                const p = parseGitUrl(d.git.repository_url);
                if (p) {
                  const key = `${p.owner}/${p.repo}`;
                  if (!projectMap.has(key))
                    projectMap.set(key, {
                      project_key: key,
                      project_ref: d.git.repository_url,
                      count: 0,
                    });
                  projectMap.get(key).count++;
                }
              }
            } catch (_e) {}
          }
        }
      }
    }
  } catch (_e) {}
}

function findSubagentsDirs(dir, depth) {
  const out = [];
  if (depth > 3) return out;
  try {
    for (const item of fs.readdirSync(dir)) {
      const fp = path.join(dir, item);
      if (!fs.statSync(fp).isDirectory()) continue;
      if (item === "subagents") out.push(fp);
      else out.push(...findSubagentsDirs(fp, depth + 1));
    }
  } catch (_e) {}
  return out;
}

function scanClaudeProjects(projectMap) {
  const dir = path.join(os.homedir(), ".claude", "projects");
  try {
    for (const subDir of findSubagentsDirs(dir, 0)) {
      const files = fs.readdirSync(subDir).filter((f) => f.endsWith(".jsonl"));
      for (const file of files.slice(0, 100)) {
        try {
          const first = fs.readFileSync(path.join(subDir, file), "utf8").split("\n")[0];
          if (!first) continue;
          const d = JSON.parse(first);
          const name = extractProjectFromCwd(d.cwd);
          if (name) {
            if (!projectMap.has(name))
              projectMap.set(name, {
                project_key: name,
                project_ref: `file://${d.cwd}`,
                count: 0,
              });
            projectMap.get(name).count++;
          }
        } catch (_e) {}
      }
    }
  } catch (_e) {}
}

// ---------------------------------------------------------------------------
// JSON response helper
// ---------------------------------------------------------------------------

function json(res, data, status) {
  if (res.forkMeta) {
    const local = res.forkMeta.device === 'local' || res.forkMeta.device === res.forkMeta.machine_id;
    res.setHeader('X-TokenTracker-Account-View',local?'0':'1');
    res.setHeader('X-TokenTracker-Account-Fallback',local?'fork-local':'fork-webdav');
    res.setHeader('X-TokenTracker-Sync-Partial',res.forkMeta.partial?'1':'0');
  }
  if (res.forkMeta && data && typeof data === "object" && !Array.isArray(data)) data = {...data,...res.forkMeta};
  // Usage and cost payloads change on every sync, and cost is re-priced on
  // every read (pricing is applied per request, never stored in the queue) —
  // so a cached response can pin stale costs on screen indefinitely. WebView2
  // caches responses that carry no freshness directive, and the dashboard's
  // local fetch path omits `cache: "no-store"`.
  // Endpoints that care already set this header by hand; do it once here so
  // every JSON response is covered.
  res.writeHead(status || 200, {
    "Content-Type": "application/json",
    "Cache-Control": "no-store",
  });
  res.end(JSON.stringify(data));
}

// ---------------------------------------------------------------------------
// IP check API proxy: dashboard/src/pages/IpCheckPage.jsx is a native React
// page that calls ip.net.coffee's data endpoints (/api/iprisk, /api/geoip,
// /api/dns/result, /favicons, /claude/status.json). Browser-side fetch can't
// hit them cross-origin from the dashboard, so we reverse-proxy /proxy/ipcheck/*
// to https://ip.net.coffee/* and strip embedding-hostile headers.
// (Previously this proxy also served the upstream HTML page for an iframe;
// the iframe and its HTML-rewrite path have been removed.)
// ---------------------------------------------------------------------------

const IP_CHECK_PROXY_PREFIX = "/proxy/ipcheck";
const IP_CHECK_TARGET = "https://ip.net.coffee";

// HTTP hop-by-hop headers (RFC 7230 §6.1) plus headers undici/fetch manages
// internally. Forwarding any of these to `fetch(...)` either silently breaks
// the request (host being wrong) or, on stricter undici versions like the
// 6.24.1 shipped with Node 22.22.2, throws UND_ERR_INVALID_ARG and turns
// every proxied POST into a 502. Keep this set authoritative for every
// reverse-proxy site in this module.
const HOP_BY_HOP_HEADERS = new Set([
  "host",
  "connection",
  "keep-alive",
  "content-length",
  "transfer-encoding",
  "upgrade",
  "proxy-authorization",
  "proxy-authenticate",
  "proxy-connection",
  "te",
  "trailer",
  "trailers",
]);

// Strip forbidden + hop-by-hop headers when forwarding an inbound request to
// fetch(). Honours the Connection header's named-headers list (RFC 7230 §6.1)
// so values like `Connection: keep-alive, x-custom` also drop x-custom.
function buildProxyHeaders(headers) {
  const entries =
    headers && typeof headers.entries === "function"
      ? Array.from(headers.entries())
      : Object.entries(headers || {});

  const connectionNamed = new Set();
  const normalized = [];
  for (const [rawKey, rawValue] of entries) {
    if (rawValue == null) continue;
    const key = String(rawKey).toLowerCase();
    normalized.push([key, rawValue]);
    if (key === "connection") {
      const values = Array.isArray(rawValue) ? rawValue : [rawValue];
      for (const v of values) {
        String(v)
          .split(",")
          .map((part) => part.trim().toLowerCase())
          .filter(Boolean)
          .forEach((part) => connectionNamed.add(part));
      }
    }
  }

  const out = {};
  for (const [key, rawValue] of normalized) {
    if (HOP_BY_HOP_HEADERS.has(key) || connectionNamed.has(key)) continue;
    if (Array.isArray(rawValue)) {
      const joined = rawValue.filter((e) => e != null).map(String).join(", ");
      if (joined) out[key] = joined;
      continue;
    }
    out[key] = String(rawValue);
  }
  return out;
}

// Shared by the individual usage endpoints and the /api/fork/report
// aggregate: one implementation so a single report request produces exactly
// the payloads the six separate endpoints would have produced.
function buildUsageSummaryPayload({ allDaily, rollingDaily = null, from, to, scope, excludedSources, timeZoneContext, dataRevision = null }) {
  const daily = allDaily.filter((d) => d.day >= from && d.day <= to);
  const totals = daily.reduce(
    (acc, r) => {
      acc.total_tokens += r.total_tokens;
      acc.billable_total_tokens += r.billable_total_tokens;
      acc.total_cost_usd += r.total_cost_usd || 0;
      acc.input_tokens += r.input_tokens;
      acc.output_tokens += r.output_tokens;
      acc.cached_input_tokens += r.cached_input_tokens;
      acc.cache_creation_input_tokens += r.cache_creation_input_tokens;
      acc.reasoning_output_tokens += r.reasoning_output_tokens;
      acc.conversation_count += r.conversation_count;
      return acc;
    },
    { total_tokens: 0, billable_total_tokens: 0, total_cost_usd: 0, input_tokens: 0, output_tokens: 0, cached_input_tokens: 0, cache_creation_input_tokens: 0, reasoning_output_tokens: 0, conversation_count: 0 },
  );
  const totalCost = totals.total_cost_usd;

  const todayParts = getZonedParts(new Date(), timeZoneContext);
  const todayStr = formatPartsDayKey(todayParts) || new Date().toISOString().slice(0, 10);

  const shiftDay = (dayStr, delta) => {
    const d = new Date(`${dayStr}T00:00:00Z`);
    d.setUTCDate(d.getUTCDate() + delta);
    return d.toISOString().slice(0, 10);
  };
  const collectDays = (n) => {
    const out = [];
    for (let i = n - 1; i >= 0; i--) {
      const ds = shiftDay(todayStr, -i);
      const dd = allDaily.find((x) => x.day === ds);
      if (dd) out.push(dd);
    }
    return out;
  };
  const sumDays = (days) =>
    days.reduce((a, r) => {
      a.billable_total_tokens += r.billable_total_tokens;
      a.conversation_count += r.conversation_count;
      return a;
    }, { billable_total_tokens: 0, conversation_count: 0 });

  const rollingBase = rollingDaily || allDaily;
  const collectRollingDays = (n) => {
    const out = [];
    for (let i = n - 1; i >= 0; i--) {
      const ds = shiftDay(todayStr, -i);
      const dd = rollingBase.find((x) => x.day === ds);
      if (dd) out.push(dd);
    }
    return out;
  };
  const l7 = collectRollingDays(7);
  const l30 = collectRollingDays(30);
  const l7t = sumDays(l7);
  const l30t = sumDays(l30);
  const l7fromStr = shiftDay(todayStr, -6);
  const l30fromStr = shiftDay(todayStr, -29);

  return {
    from, to, days: daily.length, scope, excluded_sources: excludedSources,
    ...(dataRevision ? { data_revision: dataRevision } : {}),
    totals: { ...totals, total_cost_usd: totalCost.toFixed(6) },
    rolling: {
      last_7d: { from: l7fromStr, to: todayStr, active_days: l7.length, totals: l7t },
      last_30d: { from: l30fromStr, to: todayStr, active_days: l30.length, totals: l30t, avg_per_active_day: l30.length > 0 ? Math.round(l30t.billable_total_tokens / l30.length) : 0 },
    },
  };
}

async function buildModelBreakdownPayload({ rows, from, to, timeZoneContext, scope, excludedSources, dataRevision = null }) {
  const pricingRevision = getPricingRevision();
  const bySource = new Map();
  let processed = 0;
  for (const row of rows) {
    if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
    if (!row.hour_start) continue;
    const day = rowDayKey(row, timeZoneContext);
    if (day < from || day > to) continue;
    const src = row.source || "unknown";
    const mdl = row.model || "unknown";
    if (!bySource.has(src))
      bySource.set(src, { source: src, source_scope: getSourceScope(src), totals: { total_tokens: 0, billable_total_tokens: 0, input_tokens: 0, output_tokens: 0, cached_input_tokens: 0, cache_creation_input_tokens: 0, reasoning_output_tokens: 0, conversation_count: 0, total_cost_usd: "0" }, models: new Map() });
    const sa = bySource.get(src);
    sa.totals.total_tokens += row.total_tokens || 0;
    sa.totals.billable_total_tokens += row.billable_total_tokens ?? row.total_tokens ?? 0;
    sa.totals.input_tokens += row.input_tokens || 0;
    sa.totals.output_tokens += row.output_tokens || 0;
    sa.totals.cached_input_tokens += row.cached_input_tokens || 0;
    sa.totals.cache_creation_input_tokens += row.cache_creation_input_tokens || 0;
    sa.totals.reasoning_output_tokens += row.reasoning_output_tokens || 0;
    sa.totals.conversation_count += row.conversation_count || 0;
    if (!sa.models.has(mdl))
      sa.models.set(mdl, { model: mdl, model_id: mdl, pricing: getModelPricingInfo(mdl, { source: src }), totals: { total_tokens: 0, billable_total_tokens: 0, input_tokens: 0, output_tokens: 0, cached_input_tokens: 0, cache_creation_input_tokens: 0, reasoning_output_tokens: 0, conversation_count: 0, total_cost_usd: "0" } });
    const ma = sa.models.get(mdl);
    const reportedCost = ["grok", "cline"].includes(src) && Number(row.total_cost_usd) > 0;
    const costSource = reportedCost ? "provider_reported" : "model_pricing";
    ma.cost_source = ma.cost_source && ma.cost_source !== costSource ? "mixed" : costSource;
    ma.totals.total_tokens += row.total_tokens || 0;
    ma.totals.billable_total_tokens += row.billable_total_tokens ?? row.total_tokens ?? 0;
    ma.totals.input_tokens += row.input_tokens || 0;
    ma.totals.output_tokens += row.output_tokens || 0;
    ma.totals.cached_input_tokens += row.cached_input_tokens || 0;
    ma.totals.cache_creation_input_tokens += row.cache_creation_input_tokens || 0;
    ma.totals.reasoning_output_tokens += row.reasoning_output_tokens || 0;
    ma.totals.conversation_count += row.conversation_count || 0;
    // Price each row, exactly as aggregateByDay does for the hero (#653).
    ma.totals.total_cost_usd = Number(ma.totals.total_cost_usd || 0) + computeRowCost(row);
    const tierCosts = computeRowTierCosts(row);
    ma.totals.priority_cost_usd = Number(ma.totals.priority_cost_usd || 0) + tierCosts.priority;
    ma.totals.ultrafast_cost_usd = Number(ma.totals.ultrafast_cost_usd || 0) + tierCosts.ultrafast;
    for (const prefix of SPEED_TIER_SUBSET_PREFIXES) {
      for (const field of SPEED_TIER_SUBSET_TOKEN_FIELDS) {
        const key = `${prefix}${field}`;
        ma.totals[key] = (ma.totals[key] || 0) + (Number(row[key]) || 0);
      }
    }
  }
  if (pricingRevision !== getPricingRevision()) return null;

  const sources = Array.from(bySource.values()).map((s) => {
    s.models = Array.from(s.models.values())
      .map((m) => ({
        ...m,
        totals: { ...m.totals, total_cost_usd: Number(m.totals.total_cost_usd || 0).toFixed(6), priority_cost_usd: Number(m.totals.priority_cost_usd || 0).toFixed(6), ultrafast_cost_usd: Number(m.totals.ultrafast_cost_usd || 0).toFixed(6) },
      }))
      .sort((a, b) => b.totals.total_tokens - a.totals.total_tokens);
    const sourceCost = s.models.reduce((sum, m) => sum + Number(m.totals.total_cost_usd), 0);
    s.totals.total_cost_usd = sourceCost.toFixed(6);
    return s;
  });

  return {
    from, to, days: 0, scope, excluded_sources: excludedSources,
    ...(dataRevision ? { data_revision: dataRevision } : {}),
    sources,
    pricing: { model: "per-model", pricing_mode: "per_token_type", source: "litellm", effective_from: new Date().toISOString().slice(0, 10) },
  };
}

// ---------------------------------------------------------------------------
// Main handler factory
// ---------------------------------------------------------------------------

function createLocalApiHandler({ queuePath, serverVersion = null, trackerDataDir: isolatedTrackerDataDir = null, syncContext = null, credentialPlatform = process.platform, localHosts = null }) {
  // Avatar proxy state (ported from upstream terminal)
  const avatarProxyCache = new Map();
  const AVATAR_PROXY_TTL_MS = 60 * 60 * 1000; // 1h
  const AVATAR_PROXY_MAX_ENTRIES = 64;
  const qp = queuePath || resolveQueuePath();
  const hasExplicitLocalHosts = localHosts !== null && localHosts !== undefined;
  const explicitLocalHosts = hasExplicitLocalHosts ? parseLocalHosts(localHosts) : null;
  function getEffectiveLocalHostsSafe() {
    if (hasExplicitLocalHosts) return explicitLocalHosts;
    const envLocalHosts = process.env.TOKENTRACKER_LOCAL_HOSTS;
    if (typeof envLocalHosts === "string" && envLocalHosts.trim().length > 0) {
      return parseLocalHosts(envLocalHosts);
    }
    try {
      const raw = fs.readFileSync(runtimeConfigPath, "utf8");
      const parsed = JSON.parse(raw);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        return parseLocalHosts(parsed.localHosts);
      }
    } catch {
      /* missing or malformed config.json fails closed to [] */
    }
    return [];
  }
  const localUsage = createLocalUsageTransfer({ queuePath: qp, normalizeRow: normalizeQueueRow,
    identity: () => ({ id: getOrCreateMachineId(qp), name: getSystemDeviceName(), platform: process.platform }) });
  async function scopedQueueRows(queuePath, url) {
    const scope = getRequestedUsageScope(url);
    // time_window 已在 handler 入口校验（false → 400），这里只做行过滤。
    const inWindow = url.searchParams?.has("time_window") ? localTimeFilter(url) : null;
    // Decide the read path BEFORE touching the queue: the personal fork view
    // reads and merges the queue itself, so the async reader must not load
    // the same file a second time.
    const view = require('./fork-view');
    const remotes = await view.remote(trackerDataDir);
    const requested = await view.scope(trackerDataDir,url);
    const selected = url.searchParams.get("device_id") || "";
    // Only offline IDs select a snapshot; other IDs retain the local fallback.
    const device = selected.startsWith("local:") ? selected : "";
    const personal = process.env.TOKENTRACKER_PERSONAL === "1";
    const useForkView = !device && (personal || remotes.length || !['all','local',getOrCreateMachineId(qp)].includes(requested));
    let allRows;
    // Personal fork: every read carries the fingerprint of the files it was
    // read from, so a client can tell which responses describe the same sync
    // and re-read as soon as a later sync publishes new rows. Taken before the
    // read so the stamp never names files newer than the rows.
    let dataRevision = null;
    if (useForkView) {
      const scoped = await view.bucketsWithRevision(trackerDataDir,url);
      allRows = scoped.rows;
      dataRevision = scoped.revision;
    } else {
      if (personal) dataRevision = await view.revision(trackerDataDir);
      const ownRows = await readQueueData(queuePath);
      allRows = device ? await localUsage.view(ownRows, device) :
        requested === 'all' ? await localUsage.view(ownRows, '') : ownRows;
    }
    if (personal) allRows = await require("./fork-costs").capture(trackerDataDir,allRows);
    // ?profile=claude@work (or ?profile=claude for the native ~/.claude)
    // narrows every usage endpoint to that one source (#1137).
    const profileParam = url.searchParams.get("profile") || "";
    const profileRows = profileParam ? filterRowsByProfile(allRows, profileParam) : allRows;
    const unfiltered = filterRowsByUsageScope(profileRows, scope);
    const rows = typeof inWindow === "function" ? unfiltered.filter((row) => inWindow(row)) : unfiltered;
    return { scope, allRows: profileRows, rows, rollingRows: unfiltered, excludedSources: listExcludedSources(profileRows, scope), dataRevision };
  }
  // Personal fork only. Outside it no read is stamped and this publishes
  // nothing, so a client that polls it keeps its own timer cadence there.
  async function currentUsageRevision() {
    const view = require('./fork-view');
    if (process.env.TOKENTRACKER_PERSONAL !== "1" && !(await view.remote(trackerDataDir)).length) return null;
    return view.revision(trackerDataDir);
  }
  const normalizedServerVersion = typeof serverVersion === "string" ? serverVersion.trim() : "";

  const localAuthToken = crypto.randomBytes(24).toString("hex");
  const trackerDataDir = isolatedTrackerDataDir || path.dirname(qp);
  const { createLimitProfiles, ProfileError } = require("./limit-profiles");
  const limitProfiles = createLimitProfiles({ trackerDir: trackerDataDir });
  const runtimeConfigPath = path.join(path.dirname(qp), "config.json");
  const withConfigLock = (task) => require("./fs").withJsonFileLock(runtimeConfigPath, task);

  // Local-only runtime view: config.json next to the queue still carries the
  // local fields (debug, httpTimeoutMs, proxy, telemetry, machineId, ...).
  // The InsForge backend fields and their instance-fingerprint / relay-cookie
  // reset logic were removed together with the cloud; only a malformed local
  // config surfaces as configurationError.
  function getRuntime() {
    let config = {};
    let invalid = false;
    try { config = JSON.parse(fs.readFileSync(runtimeConfigPath, "utf8")); }
    catch (error) { invalid = error.code !== "ENOENT"; }
    if (!config || typeof config !== "object" || Array.isArray(config)) { config = {}; invalid = true; }
    const runtime = resolveRuntimeConfig({ config: config || {}, env: process.env });
    if (invalid) runtime.configurationError = "invalid_local_config";
    return runtime;
  }

  function isAuthorizedLocalMutation(req) {
    const headerToken = req?.headers?.["x-tokentracker-local-auth"];
    const cookieToken = parseCookieHeader(req?.headers?.cookie).get("tokentracker_local_auth");
    const token = typeof headerToken === "string" && headerToken.trim()
      ? headerToken.trim()
      : cookieToken || "";
    if (!token || token !== localAuthToken) return false;
    return hasAllowedLoopbackOrigin(req?.headers || {}, { localHosts: getEffectiveLocalHostsSafe() });
  }

  // --- WebDAV fork sync (docs/fork/SYNC_DESIGN.md) --------------------------
  const webdavConfigPath = path.join(trackerDataDir, "webdav", "config.json");
  function readWebdavConfigSync() {
    try {
      const parsed = JSON.parse(fs.readFileSync(webdavConfigPath, "utf8"));
      return parsed && typeof parsed === "object" ? parsed : null;
    } catch { return null; }
  }
  async function writeWebdavConfig(next) {
    fs.mkdirSync(path.dirname(webdavConfigPath), { recursive: true });
    fs.writeFileSync(webdavConfigPath, JSON.stringify(next, null, 2), { encoding: "utf8", mode: 0o600 });
  }
  let webdavSchedulerInstance = null;
  function getWebdavScheduler() {
    if (!webdavSchedulerInstance) {
      const { createWebdavScheduler } = require("./webdav/scheduler");
      const { loadWebdavPassword } = require("./webdav/credential-store");
      webdavSchedulerInstance = createWebdavScheduler({
        trackerDir: trackerDataDir,
        loadPassword: async ({ username, url }) => loadWebdavPassword({ username, url, trackerDir: trackerDataDir, platform: credentialPlatform }),
        getConfig: async () => readWebdavConfigSync(),
        machineIdProvider: async () => getOrCreateMachineId(qp),
      });
    }
    return webdavSchedulerInstance;
  }
  // --- Manual conversation sync (docs/fork/SYNC_DESIGN.md §12) --------------
  // Same lazy-singleton-per-trackerDir pattern; shares the WebDAV config and
  // credential store but never the statistics scheduler's lock.
  function getSessionSyncManager() {
    const { createSessionSyncManager } = require("./session-sync");
    const { loadWebdavPassword } = require("./webdav/credential-store");
    return createSessionSyncManager({
      trackerDir: trackerDataDir,
      loadPassword: async ({ username, url }) => loadWebdavPassword({ username, url, trackerDir: trackerDataDir, platform: credentialPlatform }),
      getConfig: async () => readWebdavConfigSync(),
      machineIdProvider: async () => getOrCreateMachineId(qp),
    });
  }
  async function webdavStatusSummary() {
    const scheduler = getWebdavScheduler();
    void scheduler; // scheduler instance created lazily; summary reads files only
    const config = readWebdavConfigSync();
    // The status poll only needs to know WHETHER a credential is stored.
    // Decrypting the password here spawned `security`/PowerShell on every
    // 15-second dashboard refresh; the existence query never reads the secret
    // and is bounded by a short cache (invalidated on save/clear).
    const { webdavCredentialExists } = require("./webdav/credential-store");
    const credentialPresent = Boolean(
      config?.username && await webdavCredentialExists({ username: config.username, url:config.url, trackerDir: trackerDataDir, platform: credentialPlatform }),
    );
    return {
      config: config ? {
        url: config.url || null,
        username: config.username || null,
        directory: config.directory || "tokentracker-fork",
        device_name: config.device_name || null,
        enabled: config.enabled !== false,
        sync_titles: config.sync_titles !== false,
        interval_minutes: Number(config.interval_minutes) || 5,
      } : null,
      credential_present: credentialPresent,
      machine_id: getOrCreateMachineId(qp),
    };
  }

  const handleLocalApi = async function handleLocalApi(req, res, url) {
    const p = url.pathname;
    const inWindow = url.searchParams?.has("time_window") ? localTimeFilter(url) : null;
    if (inWindow === false || (inWindow && url.searchParams.get("account") === "1")) {
      json(res, { code: "invalid_time_window" }, 400);
      return true;
    }
    if (p.startsWith('/proxy/ipcheck') || /^\/(api\/pets|functions\/tokentracker-(?:pets|skills|achievements|quality-per-dollar))/.test(p)) { json(res,{error:'Not Found'},404); return true; }
    if (p.startsWith('/api/fork/')) {
      if (!isAuthorizedLocalMutation(req)) {json(res,{code:'unauthorized'},401);return true;}
      try {
        const view = require('./fork-view');
        const durable = require('./fork-store');
        if(p==='/api/fork/view') {
          if(req.method==='PUT') {
            const body=JSON.parse((await readBodyLimited(req,4096)).toString());
            const known=await view.devices(trackerDataDir);
            if(!['all','local',...known.map(d=>d.id)].includes(body.device))throw new Error('unknown device');
            await durable.write(path.join(trackerDataDir,'fork-view.json'),{device:body.device});
          } else if(req.method!=='GET'){json(res,{code:'method_not_allowed'},405);return true;}
          const state=await durable.read(path.join(trackerDataDir,'webdav','state.json'),{});
          json(res,{device:await view.scope(trackerDataDir),devices:await view.devices(trackerDataDir),partial:Boolean(state.last_failure||state.partial),last_failure:state.last_failure||null});
        } else if(p==='/api/fork/report' && req.method==='GET') {
          // One shared load for the whole weekly/monthly report instead of
          // six parallel requests that each re-read and re-aggregate the
          // same history. Payloads are identical to the individual endpoints.
          const from=url.searchParams.get('from')||'';
          const to=url.searchParams.get('to')||'';
          const prevFrom=url.searchParams.get('previous_from')||'';
          const prevTo=url.searchParams.get('previous_to')||'';
          const timeZoneContext=getTimeZoneContext(url);
          const view=require('./fork-view');
          const personal=process.env.TOKENTRACKER_PERSONAL==='1';
          let summaryRows, scope, excludedSources, devicePayload, dataRevision=null;
          if(personal){
            const snapshot=await view.bucketSnapshot(trackerDataDir,url);
            dataRevision=snapshot.revision;
            const merged=await view.buckets(trackerDataDir,url,{snapshot});
            const allRows=await require('./fork-costs').capture(trackerDataDir,merged);
            scope=getRequestedUsageScope(url);
            excludedSources=listExcludedSources(allRows,scope);
            summaryRows=filterRowsByUsageScope(allRows,scope);
            const inRange=(row)=>{
              const day=rowDayKey(row,timeZoneContext);
              return day&&(!from||day>=from)&&(!to||day<=to);
            };
            devicePayload=await view.deviceUsage(trackerDataDir,inRange,{snapshot});
          } else {
            const scoped=await scopedQueueRows(qp,url);
            summaryRows=scoped.rows; scope=scoped.scope; excludedSources=scoped.excludedSources; dataRevision=scoped.dataRevision;
            const inRange=(row)=>{
              const day=rowDayKey(row,timeZoneContext);
              return day&&(!from||day>=from)&&(!to||day<=to);
            };
            devicePayload=await view.deviceUsage(trackerDataDir,inRange);
          }
          const allDaily=await aggregateByDay(summaryRows,timeZoneContext);
          const summary=buildUsageSummaryPayload({allDaily,from,to,scope,excludedSources,timeZoneContext,dataRevision});
          const previous=buildUsageSummaryPayload({allDaily,from:prevFrom,to:prevTo,scope,excludedSources,timeZoneContext,dataRevision});
          const breakdown=await buildModelBreakdownPayload({rows:summaryRows,from,to,timeZoneContext,scope,excludedSources,dataRevision});
          if(!breakdown) return handleLocalApi(req,res,url);
          const limitParam=Number(url.searchParams.get('limit'));
          const limit=Number.isFinite(limitParam)&&limitParam>0?Math.min(Math.floor(limitParam),PROJECT_USAGE_MAX_ENTRIES):PROJECT_USAGE_MAX_ENTRIES;
          const projects={generated_at:new Date().toISOString(),entries:await buildProjectUsageSummaryEntries(qp,url,limit)};
          // The decorated /functions endpoints spread these meta fields into
          // every payload; the aggregate matches so payloads stay identical
          // whichever path produced them. device-usage (/api/fork/*) is not
          // decorated, so its payload stays raw.
          const state=await require('./fork-store').read(path.join(trackerDataDir,'webdav','state.json'),{});
          const forkMeta={machine_id:getOrCreateMachineId(qp),device:await view.scope(trackerDataDir,url),partial:Boolean(state.last_failure||state.partial),failed_devices:Object.entries(state.imported||{}).filter(([,v])=>!v.ok).map(([k])=>k)};
          res.forkMeta=forkMeta;
          const withMeta=(payload)=>({...payload,...forkMeta});
          json(res,{scope,excluded_sources:excludedSources,summary:withMeta(summary),previous:withMeta(previous),daily:withMeta({from,to,scope,excluded_sources:excludedSources,data:allDaily.filter((d)=>d.day>=from&&d.day<=to),...(dataRevision?{data_revision:dataRevision}:{})}),breakdown:withMeta(breakdown),projects:withMeta(projects),devices:devicePayload});
          return true;
        } else if(p==='/api/fork/device-usage' && req.method==='GET') {
          const from=url.searchParams.get('from')||'';
          const to=url.searchParams.get('to')||'';
          const context=getTimeZoneContext(url);
          json(res,await view.deviceUsage(trackerDataDir,(row)=>{
            const day=rowDayKey(row,context);
            return day&&(!from||day>=from)&&(!to||day<=to);
          }));
        } else if(p==='/api/fork/prefs') {
          if(req.method==='POST') {
            const body=JSON.parse((await readBodyLimited(req,16384)).toString());
            const before=await view.preferences(trackerDataDir);
            await require('./fork-prefs').append(trackerDataDir,getOrCreateMachineId(qp),body,before.events);
          } else if(req.method!=='GET'){json(res,{code:'method_not_allowed'},405);return true;}
          const pref=await view.preferences(trackerDataDir);
          require('./pricing').setCustomPrices(pref.prices);
          json(res,pref);
        } else if(p==='/api/fork/reestimate' && req.method==='POST') {
          require('./pricing').setCustomPrices((await view.preferences(trackerDataDir)).prices);
          const rows = await view.buckets(trackerDataDir,url);
          await require('./fork-costs').capture(trackerDataDir,rows,{reestimate:true});
          json(res,{ok:true,rows:rows.length});
        } else if(p==='/api/fork/backup') {
          const backup=require('./fork-backup');
          if(req.method==='GET')json(res,await backup.exportBackup(trackerDataDir,{home:syncContext?.home}));
          else if(req.method==='POST') {
            const body=JSON.parse((await readBodyLimited(req,64*1024*1024)).toString());
            json(res,await backup.restoreBackup(trackerDataDir,body));
          } else json(res,{code:'method_not_allowed'},405);
        } else if(p==='/api/fork/pricing') {
          const pricing=require('./pricing');
          pricing.setCustomPrices((await view.preferences(trackerDataDir)).prices);
          if(req.method==='POST')await pricing.reloadPricing({cachePath:path.join(trackerDataDir,'pricing-cache.json')});
          else if(req.method!=='GET'){json(res,{code:'method_not_allowed'},405);return true;}
          const model=url.searchParams.get('model');
          json(res,{...pricing.getPricingStatus(),...(model?{model:pricing.getModelPricingInfo(model,{source:url.searchParams.get('source')})}:{})});
        } else {json(res,{error:'Not Found'},404);}
      } catch(e){json(res,{code:'fork_request_failed',error:e.message},400);}
      return true;
    }
    if(p.startsWith('/functions/tokentracker-usage-') || p.includes('project-usage') || p.includes('session')) {
      const view=require('./fork-view');
      require('./pricing').setCustomPrices((await view.preferences(trackerDataDir)).prices);
      const state=await require('./fork-store').read(path.join(trackerDataDir,'webdav','state.json'),{});
      res.forkMeta={machine_id:getOrCreateMachineId(qp),device:await view.scope(trackerDataDir,url),partial:Boolean(state.last_failure||state.partial),failed_devices:Object.entries(state.imported||{}).filter(([,v])=>!v.ok).map(([k])=>k)};
    }
    if (p === "/api/webdav/config") {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      try {
        if (req.method === "GET") {
          json(res, await webdavStatusSummary());
        } else if (req.method === "PUT") {
          const body = JSON.parse((await readBodyLimited(req, 64 * 1024)).toString("utf8"));
          const current = readWebdavConfigSync() || {};
          const next = {
            ...current,
            url: typeof body.url === "string" ? body.url.trim().replace(/\/+$/, "") : current.url || "",
            username: typeof body.username === "string" ? body.username.trim() : current.username || "",
            directory: typeof body.directory === "string" && body.directory.trim()
              ? body.directory.trim() : current.directory || "tokentracker-fork",
            device_name: typeof body.device_name === "string" ? body.device_name.trim() : current.device_name || null,
            sync_titles: typeof body.sync_titles === "boolean" ? body.sync_titles : current.sync_titles !== false,
            enabled: typeof body.enabled === "boolean" ? body.enabled : current.enabled !== false,
            interval_minutes: Number(body.interval_minutes) > 0 ? Number(body.interval_minutes) : current.interval_minutes || 5,
          };
          if (!require("./webdav/scheduler").normalizeConfig(next)) throw new Error("Invalid WebDAV configuration (HTTPS required)");
          if (typeof body.password === "string" && body.password.length > 0) {
            const { saveWebdavPassword, clearWebdavPassword } = require("./webdav/credential-store");
            if (body.password === "__clear__") {
              await clearWebdavPassword({ username: next.username, url:next.url, trackerDir: trackerDataDir, platform: credentialPlatform });
            } else {
              await saveWebdavPassword({ username: next.username, url:next.url, password: body.password, trackerDir: trackerDataDir, platform: credentialPlatform });
            }
          }
          if (!require('./webdav/scheduler').normalizeConfig(next)) throw new Error('Invalid WebDAV configuration (HTTPS required)');
          await writeWebdavConfig(next);
          await getWebdavScheduler().resetRetry();
          json(res, await webdavStatusSummary());
        } else json(res, { code: "method_not_allowed" }, 405);
      } catch (error) {
        json(res, { code: "webdav_config_failed", error: String(error?.message || error) }, 400);
      }
      return true;
    }
    if (p === "/api/webdav/test") {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      if (String(req.method).toUpperCase() !== "POST") { json(res, { code: "method_not_allowed" }, 405); return true; }
      try {
        const { WebDavClient } = require("./webdav/client");
        const { loadWebdavPassword } = require("./webdav/credential-store");
        const config = readWebdavConfigSync();
        if (!config?.url || !config?.username) { json(res, { ok: false, code: "not_configured" }, 400); return true; }
        const password = await loadWebdavPassword({ username: config.username, url:config.url, trackerDir: trackerDataDir, platform: credentialPlatform });
        if (!password) { json(res, { ok: false, code: "missing_credential" }, 400); return true; }
        const client = new WebDavClient({ baseUrl: config.url, username: config.username, password });
        const directory = (typeof config.directory === "string" && config.directory.trim()) || "tokentracker-fork";
        const ensured = await client.ensureCollection(`/${directory}/devices`);
        if (!ensured.ok) { json(res, { ok: false, code: "webdav_http", status: ensured.status }, 502); return true; }
        const capabilities = await client.probeCapabilities("/");
        json(res, { ok: true, dav_class: capabilities.davClass, allowed: capabilities.allowed });
      } catch (error) {
        json(res, { ok: false, code: error.code || "webdav_error", error: String(error?.message || error) }, 502);
      }
      return true;
    }
    if (p === "/api/webdav/sync-now") {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      if (String(req.method).toUpperCase() !== "POST") { json(res, { code: "method_not_allowed" }, 405); return true; }
      try {
        const result = await getWebdavScheduler().syncNow();
        json(res, result);
      } catch (error) {
        json(res, { ok: false, code: error.code || "webdav_error", error: String(error?.message || error) }, 500);
      }
      return true;
    }
    if (p === "/api/webdav/status") {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      try {
        const scheduler = getWebdavScheduler();
        const state = await scheduler.readState();
        // Imported-device display names for the sync page; ids alone read like
        // machine garbage. Non-fatal: a broken import store still returns status.
        let deviceNames = {};
        try {
          const known = await require('./fork-view').devices(trackerDataDir);
          deviceNames = Object.fromEntries(known.map((d) => [d.id, d.name || d.id]));
        } catch {}
        let traffic = null;
        try { traffic = await require('./webdav/traffic').read(trackerDataDir); } catch {}
        json(res, { ...(await webdavStatusSummary()), device_names: deviceNames, traffic, sync: {
          last_success_at: state.last_success_at || null,
          last_failure: state.last_failure || null,
          partial: Boolean(state.partial),
          backoff_until_ms: state.backoff_until_ms || 0,
          paused_auth: Boolean(state.paused_auth),
          docs: state.docs || {},
          imported: state.imported || {},
          notes: state.notes || [],
        } });
      } catch (error) {
        json(res, { code: "webdav_status_failed", error: String(error?.message || error) }, 500);
      }
      return true;
    }
    if (p.startsWith("/api/session-sync/")) {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      try {
        const manager = getSessionSyncManager();
        const method = String(req.method).toUpperCase();
        if (p === "/api/session-sync/local" && method === "GET") {
          json(res, await manager.listLocal());
        } else if (p === "/api/session-sync/upload" && method === "POST") {
          const body = JSON.parse((await readBodyLimited(req, 64 * 1024)).toString("utf8"));
          json(res, await manager.startUpload(body?.items));
        } else if (p === "/api/session-sync/remote-refresh" && method === "POST") {
          json(res, await manager.refreshRemote());
        } else if (p === "/api/session-sync/remote" && method === "GET") {
          json(res, await manager.remoteListing());
        } else if (p === "/api/session-sync/import" && method === "POST") {
          const body = JSON.parse((await readBodyLimited(req, 64 * 1024)).toString("utf8"));
          json(res, await manager.startImport(body?.items));
        } else if (p === "/api/session-sync/delete-remote" && method === "POST") {
          const body = JSON.parse((await readBodyLimited(req, 64 * 1024)).toString("utf8"));
          json(res, await manager.deleteRemote(body?.agent, body?.sessionId));
        } else if (p === "/api/session-sync/status" && method === "GET") {
          json(res, await manager.status());
        } else json(res, { code: "method_not_allowed" }, 405);
      } catch (error) {
        json(res, { ok: false, code: error?.code || "session_sync_error", error: String(error?.message || error) }, 500);
      }
      return true;
    }
    if (p === "/api/local-usage") {
      if (!isAuthorizedLocalMutation(req)) { json(res, { code: "unauthorized" }, 401); return true; }
      try {
        if (req.method === "GET") {
          const from = url.searchParams.get("from") || "";
          const to = url.searchParams.get("to") || "";
          const context = getTimeZoneContext(url);
          const inRange = (row) => {
            if (inWindow && !inWindow(row)) return false;
            const day = rowDayKey(row, context);
            return day && (!from || day >= from) && (!to || day <= to);
          };
          json(res, await localUsage.devices(await readQueueData(qp), inRange));
        } else if (req.method === "POST") {
          const body = JSON.parse((await readBodyLimited(req, LOCAL_USAGE_MAX_BYTES + 4096)).toString("utf8"));
          if (body.action === "export") json(res, { snapshot: await localUsage.exportSnapshot() });
          else if (body.action === "preview") json(res, await localUsage.preview(body.snapshot));
          else if (body.action === "import") json(res, await localUsage.importSnapshot(body.snapshot, body.token));
          else if (body.action === "remove") { await localUsage.remove(body.machine_id); json(res, { ok: true }); }
          else json(res, { code: "invalid_snapshot" }, 400);
        } else json(res, { code: "method_not_allowed" }, 405);
      } catch (error) {
        json(res, { code: error.code && error.status ? error.code : "transfer_failed" }, error.status || 400);
      }
      return true;
    }
    if (p.startsWith("/functions/tokentracker-usage-") && url.searchParams.get("device_id")?.startsWith("local:")) {
      try { await localUsage.view([], url.searchParams.get("device_id")); }
      catch (error) { json(res, { code: error.code || "transfer_failed" }, error.status || 500); return true; }
    }
    if (p === "/api/runtime-config.js") {
      if (String(req.method).toUpperCase() !== "GET") { json(res, { error: "Method Not Allowed" }, 405); return true; }
      // Cloud descriptor is permanently empty in this fork: the local
      // dashboard still loads this script, but there is no backend to point at.
      const effectiveLocalHosts = getEffectiveLocalHostsSafe();
      const descriptor = { baseUrl: null, anonKey: null, dashboardUrl: null, configurationError: null,
        ...(effectiveLocalHosts.length > 0 ? { localHosts: effectiveLocalHosts } : {}) };
      const value = JSON.stringify(descriptor).replace(/</g, "\\u003c").replace(/\u2028/g, "\\u2028").replace(/\u2029/g, "\\u2029");
      res.writeHead(200, { "Content-Type": "application/javascript; charset=utf-8", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" });
      res.end(`window.__TOKENTRACKER_RUNTIME_CONFIG__=${value};`);
      return true;
    }

    if (p === "/api/local-auth") {
      if (String(req.method || "GET").toUpperCase() !== "GET") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      res.writeHead(200, {
        "Content-Type": "application/json",
        "Cache-Control": "no-store",
      });
      res.end(JSON.stringify({
        token: localAuthToken,
        ...(normalizedServerVersion ? { serverVersion: normalizedServerVersion } : {}),
      }));
      return true;
    }

    // --- local Codex-compatible pet assets and package import ---
    const localPetAssetMatch = p.match(/^\/api\/pets\/local\/([a-z0-9-]+)\/spritesheet\.webp$/);
    if (localPetAssetMatch) {
      const method = String(req.method || "GET").toUpperCase();
      if (method !== "GET" && method !== "HEAD") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      const pet = require("./pet-packages").resolvePetAsset(localPetAssetMatch[1]);
      if (!pet) {
        json(res, { error: "Pet not found" }, 404);
        return true;
      }
      const stat = fs.statSync(pet.spritesheetPath);
      res.writeHead(200, {
        "Content-Type": "image/webp",
        "Content-Length": stat.size,
        "Cache-Control": "no-cache",
        "X-Content-Type-Options": "nosniff",
      });
      if (method === "HEAD") res.end();
      else {
        // An unhandled "error" event on the source stream would crash the process.
        const stream = fs.createReadStream(pet.spritesheetPath);
        stream.on("error", (error) => res.destroy(error));
        stream.pipe(res);
      }
      return true;
    }

    // Preview asset for a Codex pet that hasn't been imported yet (served from
    // ~/.codex/pets or straight out of the Codex.app bundle).
    const codexPetAssetMatch = p.match(/^\/api\/pets\/codex\/([a-z0-9-]+)\/spritesheet\.webp$/);
    if (codexPetAssetMatch) {
      const method = String(req.method || "GET").toUpperCase();
      if (method !== "GET" && method !== "HEAD") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      const asset = require("./pet-packages").readCodexImportableAsset(codexPetAssetMatch[1]);
      if (!asset) {
        json(res, { error: "Pet not found" }, 404);
        return true;
      }
      res.writeHead(200, {
        "Content-Type": "image/webp",
        "Content-Length": asset.buffer.length,
        "Cache-Control": "no-cache",
        "X-Content-Type-Options": "nosniff",
      });
      if (method === "HEAD") res.end();
      else res.end(asset.buffer);
      return true;
    }

    if (p === "/api/pets/import") {
      if (String(req.method || "GET").toUpperCase() !== "POST") {
        json(res, { ok: false, error: "Method Not Allowed" }, 405);
        return true;
      }
      if (!isAuthorizedLocalMutation(req)) {
        json(res, { ok: false, error: "Unauthorized" }, 401);
        return true;
      }
      const pets = require("./pet-packages");
      try {
        const body = await readBodyLimited(req, pets.MAX_PACKAGE_BYTES);
        json(res, { ok: true, pet: await pets.importPetZip(body) });
      } catch (error) {
        if (!res.headersSent) json(res, { ok: false, error: error?.message || "Pet import failed" }, 400);
      }
      return true;
    }

    // --- ip-check proxy: reverse-proxy ip.net.coffee (issue #81) ---
    // Lock-down: GET/HEAD only, restricted path prefixes, do not forward
    // browser credentials or fingerprintable headers. Without these limits
    // /proxy/ipcheck is an open reverse-proxy any local process can abuse
    // (exfiltrate dashboard cookies, anonymously POST through user IP).
    if (p.startsWith(`${IP_CHECK_PROXY_PREFIX}/`) || p === IP_CHECK_PROXY_PREFIX) {
      const method = String(req.method || "GET").toUpperCase();
      if (method !== "GET" && method !== "HEAD") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      const targetPath = p === IP_CHECK_PROXY_PREFIX
        ? "/"
        : p.slice(IP_CHECK_PROXY_PREFIX.length) || "/";
      const ALLOWED_PREFIXES = [
        "/api/geoip/",
        "/api/geoip-batch",
        "/api/iprisk/",
        "/api/dns/result/",
        "/claude/status.json",
        "/favicons/",
        "/ip/",
      ];
      if (!ALLOWED_PREFIXES.some((prefix) => targetPath.startsWith(prefix))) {
        json(res, { error: "Path not allowed" }, 403);
        return true;
      }
      const targetUrl = `${IP_CHECK_TARGET}${targetPath}${url.search || ""}`;
      try {
        // Whitelist forwarded headers — no cookies, no auth, no fingerprintable
        // identity. Only what the upstream needs to negotiate content. Do not
        // set `host` explicitly: undici derives it from the URL, and some
        // versions reject a manual host header on fetch() (same forbidden-
        // header family that has broken proxied POSTs in the past).
        const proxyHeaders = {
          accept: req.headers["accept"] || "*/*",
          "accept-language": req.headers["accept-language"] || "en",
          "accept-encoding": req.headers["accept-encoding"] || "gzip",
          "user-agent": "TokenTracker/IPCheck (https://www.tokentracker.cc)",
          referer: `${IP_CHECK_TARGET}${targetPath}`,
        };

        const proxyRes = await fetch(targetUrl, {
          method,
          headers: proxyHeaders,
          redirect: "manual",
        });

        const stripped = new Set([
          "transfer-encoding",
          "connection",
          "content-length",
          "content-encoding",
          "x-frame-options",
          "content-security-policy",
          "cross-origin-opener-policy",
          "cross-origin-embedder-policy",
          "cross-origin-resource-policy",
        ]);
        const responseHeaders = [...proxyRes.headers.entries()].filter(
          ([k]) => !stripped.has(k.toLowerCase()),
        );

        const resBody = Buffer.from(await proxyRes.arrayBuffer());
        res.writeHead(proxyRes.status, Object.fromEntries(responseHeaders));
        res.end(resBody);
      } catch (e) {
        json(res, { error: `IP check proxy error: ${e?.message || e}` }, 502);
      }
      return true;
    }

    // --- avatar proxy: fetch third-party avatars server-side ---
    // Why: WKWebView in TokenTrackerBar fails to load some users' Google /
    // GitHub avatars directly (network-stack / proxy / TLS quirks vary by
    // environment), even when the same URL renders fine in Safari. Proxying
    // through Node's fetch — which honors system proxy + cookies-of-none —
    // produces a same-origin <img> the WKWebView always accepts.
    // Lock-down: GET only; host allowlist of well-known avatar CDNs (no open
    // proxy); strip cookies/auth; small in-memory cache.
    if (p === "/api/avatar-proxy") {
      const method = String(req.method || "GET").toUpperCase();
      if (method !== "GET" && method !== "HEAD") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      const target = url.searchParams.get("url");
      if (!target) {
        json(res, { error: "Missing url" }, 400);
        return true;
      }
      let parsed;
      try {
        parsed = new URL(target);
      } catch {
        json(res, { error: "Invalid url" }, 400);
        return true;
      }
      if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
        json(res, { error: "Only http(s) allowed" }, 400);
        return true;
      }
      const AVATAR_HOST_ALLOWLIST = [
        "lh3.googleusercontent.com",
        "lh4.googleusercontent.com",
        "lh5.googleusercontent.com",
        "lh6.googleusercontent.com",
        "avatars.githubusercontent.com",
        "secure.gravatar.com",
        "www.gravatar.com",
        "gravatar.com",
        "cdn.discordapp.com",
        "pbs.twimg.com",
        "abs.twimg.com",
        "api.dicebear.com",
      ];
      const hostOk = AVATAR_HOST_ALLOWLIST.some(
        (h) => parsed.hostname === h || parsed.hostname.endsWith(`.${h}`),
      );
      if (!hostOk) {
        json(res, { error: "Host not allowed" }, 403);
        return true;
      }

      const cacheKey = parsed.toString();
      const now = Date.now();
      const cached = avatarProxyCache.get(cacheKey);
      if (cached && now - cached.fetchedAt < AVATAR_PROXY_TTL_MS) {
        res.writeHead(200, {
          "Content-Type": cached.contentType,
          "Cache-Control": "public, max-age=3600",
          "X-Avatar-Cache": "HIT",
        });
        res.end(method === "HEAD" ? undefined : cached.body);
        return true;
      }

      try {
        const upstream = await fetch(cacheKey, {
          method,
          redirect: "follow",
          headers: {
            accept: req.headers["accept"] || "image/*",
            "accept-language": req.headers["accept-language"] || "en",
            "user-agent": "TokenTracker/AvatarProxy (https://www.tokentracker.cc)",
          },
        });
        if (!upstream.ok) {
          json(res, { error: `Upstream ${upstream.status}` }, upstream.status);
          return true;
        }
        const contentType = upstream.headers.get("content-type") || "image/png";
        if (!contentType.toLowerCase().startsWith("image/")) {
          json(res, { error: "Not an image" }, 415);
          return true;
        }
        const body = Buffer.from(await upstream.arrayBuffer());
        if (body.length <= AVATAR_PROXY_MAX_BYTES) {
          // Simple LRU: drop oldest if over capacity.
          if (avatarProxyCache.size >= AVATAR_PROXY_MAX_ENTRIES) {
            const oldestKey = avatarProxyCache.keys().next().value;
            if (oldestKey) avatarProxyCache.delete(oldestKey);
          }
          avatarProxyCache.set(cacheKey, { body, contentType, fetchedAt: now });
        }
        res.writeHead(200, {
          "Content-Type": contentType,
          "Cache-Control": "public, max-age=3600",
          "X-Avatar-Cache": "MISS",
        });
        res.end(method === "HEAD" ? undefined : body);
      } catch (e) {
        json(res, { error: `Avatar proxy error: ${e?.message || e}` }, 502);
      }
      return true;
    }

    // --- local-sync (POST, local-only) ---
    // Dashboard "Sync Now" / background-refresh trigger. This fork removed the
    // cloud upload path, so the endpoint only kicks a LOCAL `tracker sync
    // --auto` scan and acknowledges immediately: fire-and-forget, no tokens,
    // no backend calls.
    if (p === "/functions/tokentracker-local-sync") {
      if (String(req.method || "GET").toUpperCase() !== "POST") {
        json(res, { ok: false, error: "Method Not Allowed" }, 405);
        return true;
      }
      if (!isAuthorizedLocalMutation(req)) {
        json(res, { ok: false, error: "Unauthorized" }, 401);
        return true;
      }
      let body = {};
      try {
        body = await readJsonBody(req);
      } catch {
        body = {};
      }
      // Keep the strict-boolean contract the dashboard relies on: background /
      // lightweight scans are explicit opt-ins, never truthy-string hints.
      const auto = body.auto === true;
      const background =
        auto && (body.background === true || body.lightweight === true);
      const allLocalSources = background && body.allLocalSources === true;
      // Personal fork: the answer still goes out at once, but it now carries
      // the stable notice codes for the last worker that did not run. Only
      // codes: child-process text stays in the local marker. When a notice is
      // pending, give the worker started here a moment to take over, so a
      // sync that recovered drops the notice on this very request.
      const healthBefore = await syncHealth.readLocalSyncHealth(trackerDataDir);
      // The native app fires this every five minutes in every background tier,
      // display-off included — on a machine without WebDAV it is the only
      // regular reason this process touches the network, so it is also a proxy
      // sync point (see syncProxyDispatcher). Strictly bookkeeping.
      try {
        const proxyEnv = require("./proxy-env");
        if (proxyEnv.isProxyDispatcherOwned()) {
          proxyEnv.syncProxyDispatcher({
            env: process.env,
            proxyConfig: proxyEnv.readPersistedProxyConfig({ configPath: path.join(path.dirname(qp), "config.json") }),
          });
        }
      } catch { /* proxy bookkeeping must never fail a sync */ }
      runSyncCommand(
        {},
        {
          trackerDataDir: isolatedTrackerDataDir,
          syncContext,
          auto: true,
          background,
          allLocalSources,
        },
      ).then(
        (result) => syncHealth.recordLocalSyncOutcome(trackerDataDir, syncHealth.outcomeFromResult(result)),
        (error) => syncHealth.recordLocalSyncOutcome(trackerDataDir, syncHealth.outcomeFromError(error)),
      ).catch((e) => {
        console.warn("[LocalAPI] local sync outcome was not recorded:", e?.message || e);
      });
      const localSyncNotices = healthBefore.codes.length
        ? (await syncHealth.waitForLocalSyncHealthChange(trackerDataDir, healthBefore.marker)).codes
        : healthBefore.codes;
      // The healthy answer keeps the shape every client already knows.
      const localSyncResponse = { ok: true, local_only: true };
      if (localSyncNotices.length) {
        localSyncResponse.sync_warnings = localSyncNotices;
        localSyncResponse.warnings = localSyncNotices;
      }
      json(res, localSyncResponse);
      return true;
    }

    // --- wrapped (year-end summary, à la Spotify Wrapped) ---
    if (p === "/functions/tokentracker-wrapped") {
      const yearParam = url.searchParams.get("year");
      const year = yearParam ? Number(yearParam) : null;
      const { rows, scope, excludedSources } = await scopedQueueRows(qp, url);
      const { aggregateWrapped } = require("./wrapped-aggregator");
      const summary = aggregateWrapped(rows, year ? { year } : {});
      json(res, { scope, excluded_sources: excludedSources, ...summary });
      return true;
    }

    // --- usage-revision (personal fork) ---
    // Stat-only fingerprint of the usage files. Dashboard and tray poll it to
    // re-read the aggregates right after a sync publishes rows, instead of each
    // showing "today" as of its own last refresh.
    if (p === "/functions/tokentracker-usage-revision") {
      json(res, { revision: await currentUsageRevision() });
      return true;
    }

    // --- usage-summary ---
    if (p === "/functions/tokentracker-usage-summary") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const timeZoneContext = getTimeZoneContext(url);
      const { rows, rollingRows, scope, excludedSources, dataRevision } = await scopedQueueRows(qp, url);
      const rollingBase = rollingRows || rows;
      const allDailyRolling = await aggregateByDay(rollingBase, timeZoneContext);
      const allDaily = rollingBase === rows ? allDailyRolling : await aggregateByDay(rows, timeZoneContext);
      json(res, buildUsageSummaryPayload({ allDaily, rollingDaily: allDailyRolling, from, to, scope, excludedSources, timeZoneContext, dataRevision }));
      return true;
    }

    // --- usage-daily ---
    if (p === "/functions/tokentracker-usage-daily") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const timeZoneContext = getTimeZoneContext(url);
      const { rows, scope, excludedSources, dataRevision } = await scopedQueueRows(qp, url);
      const daily = (await aggregateByDay(rows, timeZoneContext)).filter((d) => d.day >= from && d.day <= to);
      json(res, { from, to, scope, excluded_sources: excludedSources, data: daily, ...(dataRevision ? { data_revision: dataRevision } : {}) });
      return true;
    }

    // --- outcomes (opt-in quality-per-dollar / Effective Tokens; sidecar) ---
    // Reads the optional ~/.tokentracker/tracker/outcomes.jsonl sidecar and
    // joins it to the existing token/$ rows at READ time. Returns
    // available:false with empty arrays when the user hasn't opted in, so the
    // dashboard renders exactly as before. This path NEVER reads or writes
    // queue.jsonl's schema or the sync path (see GitHub #229).
    if (p === "/functions/tokentracker-outcomes") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const {
        readAllOutcomesData,
        computeQualityPerDollar,
      } = require("./outcomes-engine");
      // Refresh the independent metadata-only sidecars before joining. Any
      // scanner failure degrades to the existing manual outcomes file.
      try {
        const { buildSessionAnalytics } = require("./session-analytics");
        const { buildGitOutcomes } = require("./git-outcomes");
        const sessions = await buildSessionAnalytics();
        await buildGitOutcomes(sessions);
      } catch (error) {
        console.error("[outcomes] automatic Git attribution failed:", error?.message || error);
      }
      const outcomes = readAllOutcomesData();
      if (!outcomes.length) {
        json(res, { available: false, from, to, by_model: [], by_tool: [], totals: null });
        return true;
      }
      const { rows, scope, excludedSources } = await scopedQueueRows(qp, url);
      const result = computeQualityPerDollar(rows, outcomes, { from, to });
      json(res, { from, to, scope, excluded_sources: excludedSources, ...result });
      return true;
    }

    // --- metadata-only Claude/Codex session efficiency ---
    if (p === "/functions/tokentracker-session-insights") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const refresh = ["1", "true"].includes(url.searchParams.get("refresh"));
      const awaitInflight = ["1", "true"].includes(url.searchParams.get("await_inflight"));
      const wantsCsv = url.searchParams.get("format") === "csv";
      try {
        const { buildSessionAnalytics, summarizeSessions, sessionsToCsv } = require("./session-analytics");
        const sessions = await require("./fork-view").sessions(trackerDataDir, url, {home: syncContext?.home});
        const wantsCsv = url.searchParams.get("format") === "csv";
        const includeSessions = wantsCsv || ["1", "true"].includes(url.searchParams.get("include_sessions"));
        const result = summarizeSessions(sessions, { from, to, includeSessions, ...getTimeZoneContext(url) });
        if (wantsCsv) {
          const content = sessionsToCsv(result.sessions);
          res.statusCode = 200;
          res.setHeader("Content-Type", "text/csv; charset=utf-8");
          res.setHeader("Content-Disposition", "attachment; filename=tokentracker-sessions.csv");
          res.end(content);
          return true;
        }
        json(res, { from, to, ...result, ...(swrFlags || {}) });
      } catch (error) {
        json(res, { available: false, error: error?.message || "Session analytics failed" }, 500);
      }
      return true;
    }

    // --- metadata-only session browser (LOCAL ONLY) ---
    // Unlike session-insights this returns per-session rows that retain the
    // raw session_id + local project path so the dashboard can offer one-click
    // resume. It is intentionally served only from the local API and never
    // proxied to the cloud account view.
    if (p === "/functions/tokentracker-sessions") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const refresh = ["1", "true"].includes(url.searchParams.get("refresh"));
      const awaitInflight = ["1", "true"].includes(url.searchParams.get("await_inflight"));
      const limitParam = parseInt(url.searchParams.get("limit") || "0", 10);
      const limit = Number.isFinite(limitParam) && limitParam > 0 ? Math.min(limitParam, 2000) : 0;
      const includeBuckets = !["0", "false"].includes(String(url.searchParams.get("include_buckets") || "").toLowerCase());
      // The list page renders one model name plus a token/cost/performance
      // triple per model; the remaining per-model counters (~39 of 44 fields)
      // are not read by the dashboard, so the browser can opt out of them.
      const includeModelDetail = !["0", "false"].includes(String(url.searchParams.get("include_model_detail") || "").toLowerCase());
      // This payload contains local paths and resumable session identifiers.
      // The server is loopback-only; additionally prevent browser/proxy caches
      // from retaining the response after the page is closed.
      res.setHeader("Cache-Control", "no-store");
      res.setHeader("X-Content-Type-Options", "nosniff");
      try {
        const { listSessionsForBrowser } = require("./session-analytics");
        const view = require("./fork-view");
        const { sessionViewKey } = require("./fork-session-cache");
        const timeZoneContext = getTimeZoneContext(url);
        const includeHidden = ['1','true'].includes(url.searchParams.get('include_hidden'));
        // The cache key must not distinguish refresh=1 from a plain read:
        // a force-refreshed response is exactly the payload a subsequent
        // ordinary request should reuse. Canonicalize (sorted params, no
        // refresh) so semantically identical queries share one entry.
        const cacheOptions = () => {
          const params = new URLSearchParams(url.search);
          params.delete("refresh");
          params.sort();
          const canonicalSearch = params.toString();
          return { home: syncContext?.home || os.homedir(), from, to, limit, includeBuckets, includeModelDetail, includeHidden, search: canonicalSearch, pricing: getPricingRevision() };
        };
        const beforeKey = await sessionViewKey(trackerDataDir, cacheOptions());
        const cached = !refresh && beforeKey ? getCachedSessionsResponse(beforeKey) : null;
        if (cached) { await sendSessionsResponse(req, res, cached); return true; }
        const sessions = await view.sessions(trackerDataDir, url, { home: syncContext?.home, recheck: refresh });
        const afterBuildKey = await sessionViewKey(trackerDataDir, cacheOptions());
        const prefs = await view.preferences(trackerDataDir);
        const hidden = new Set(prefs.hidden);
        const visible = includeHidden ? sessions : sessions.filter(row => !hidden.has(row.session_hash));
        const result = listSessionsForBrowser(visible, { from, to, limit, includeBuckets, includeModelDetail, ...timeZoneContext });
        const origins = new Map(sessions.map(row => [row.session_hash, row]));
        result.sessions = result.sessions.map(row => {
          const origin = origins.get(row.session_hash);
          const remote = origin?.remote;
          return { ...row, device: origin?.device, device_name: origin?.device_name, hidden: hidden.has(row.session_hash), remote: Boolean(remote), ...(remote || origin?.restored ? { resume_command: null, project_ref: null } : {}) };
        });
        const body = Buffer.from(JSON.stringify({ from, to, ...result, ...(res.forkMeta || {}) }));
        const afterKey = await sessionViewKey(trackerDataDir, cacheOptions());
        const incomplete = Boolean(sessions.sidecarReadFailed || sessions.incompleteDirs?.length || sessions.skippedFiles || res.forkMeta?.partial);
        const entry = rememberSessionsResponse(!incomplete && afterKey === afterBuildKey ? afterKey : null, body);
        await sendSessionsResponse(req, res, entry);
      } catch (error) {
        // Node fs errors embed the absolute path ("EACCES ... open '/Users/…'").
        // Keep that out of the HTTP body and log it locally instead.
        console.warn("[local-api] session browser failed:", error?.message || error);
        json(res, { available: false, error: "Session browser failed" }, 500);
      }
      return true;
    }

    // --- fixed context overhead audit (counts and estimates only) ---
    if (p === "/functions/tokentracker-context-health") {
      const { computeContextHealth } = require("./context-health");
      json(res, computeContextHealth({ home: os.homedir(), cwd: process.cwd(), env: process.env }));
      return true;
    }

    // --- usage-heatmap ---
    if (p === "/functions/tokentracker-usage-heatmap") {
      const weeks = parseInt(url.searchParams.get("weeks") || "52", 10);
      const timeZoneContext = getTimeZoneContext(url);
      const { rows, scope, excludedSources } = await scopedQueueRows(qp, url);
      const daily = await aggregateByDay(rows, timeZoneContext);
      const todayParts = getZonedParts(new Date(), timeZoneContext);
      const todayStr = formatPartsDayKey(todayParts) || new Date().toISOString().slice(0, 10);
      const end = new Date(`${todayStr}T00:00:00Z`);
      const start = new Date(end);
      start.setUTCDate(start.getUTCDate() - weeks * 7 + 1);
      const from = start.toISOString().slice(0, 10);
      const to = end.toISOString().slice(0, 10);
      const byDay = new Map(daily.map((d) => [d.day, d]));

      const allValues = daily.map((d) => d.billable_total_tokens).filter((v) => v > 0);
      const maxValue = allValues.length > 0 ? Math.max(...allValues) : 0;
      const calcLevel = (v) => {
        if (v <= 0) return 0;
        if (maxValue === 0) return 1;
        const r = v / maxValue;
        if (r <= 0.25) return 1;
        if (r <= 0.5) return 2;
        if (r <= 0.75) return 3;
        return 4;
      };

      // Build cells and group into weeks (array of 7-cell arrays) for the dashboard
      const cells = [];
      const cursor = new Date(start);
      while (cursor <= end) {
        const day = cursor.toISOString().slice(0, 10);
        const data = byDay.get(day);
        const billable = data?.billable_total_tokens || 0;
        cells.push({ day, total_tokens: data?.total_tokens || 0, billable_total_tokens: billable, level: calcLevel(billable), models: data?.models || null });
        cursor.setUTCDate(cursor.getUTCDate() + 1);
      }
      const weeksArr = [];
      for (let i = 0; i < cells.length; i += 7) {
        weeksArr.push(cells.slice(i, i + 7));
      }

      let totalCostUsd = 0;
      for (const d of daily) {
        if (d.day >= from && d.day <= to) {
          totalCostUsd += d.total_cost_usd || 0;
        }
      }

      json(res, { 
        from, 
        to, 
        scope, 
        excluded_sources: excludedSources, 
        week_starts_on: "sun", 
        active_days: cells.filter((c) => c.billable_total_tokens > 0).length, 
        streak_days: 0, 
        weeks: weeksArr,
        total_cost_usd: totalCostUsd
      });
      return true;
    }

    // --- usage-model-breakdown ---
    if (p === "/functions/tokentracker-usage-model-breakdown") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const timeZoneContext = getTimeZoneContext(url);
      const { rows: scopedRows, scope, excludedSources, dataRevision } = await scopedQueueRows(qp, url);
      const payload = await buildModelBreakdownPayload({ rows: scopedRows, from, to, timeZoneContext, scope, excludedSources, dataRevision });
      if (!payload) return handleLocalApi(req, res, url);
      json(res, payload);
      return true;
    }

    // --- usage-category-breakdown (Claude + Codex + Grok) ---
    // Claude: splits historical Claude usage into seven semantic categories
    // mirroring Claude Code's /context view (approx).
    // Codex/Grok: tool-oriented breakdown, attributing per-turn token
    // totals to observed tool calls (heuristic).
    if (p === "/functions/tokentracker-usage-category-breakdown") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const requestedSource = (url.searchParams.get("source") || "claude").trim().toLowerCase();
      const selected = url.searchParams.get("device_id") || "";
      if (selected.startsWith("local:") ? selected !== `local:${getOrCreateMachineId(qp)}` : !selected && await localUsage.hasImports()) {
        json(res, { from, to, ...unsupportedCategoryPayload(requestedSource), reason: "local_history_only" });
        return true;
      }
      if (requestedSource === "claude") {
        try {
          const result = await computeClaudeCategoryBreakdown({ from, to, projectDir: process.cwd() });
          json(res, { from, to, ...result });
        } catch (e) {
          console.error("[LocalAPI] usage-category-breakdown:", e?.message || e);
          json(res, { from, to, ...unsupportedCategoryPayload("claude"), error: "compute_failed" }, 500);
        }
        return true;
      }

      if (requestedSource === "codex") {
        try {
          const timeZoneContext = getTimeZoneContext(url);
          const result = await computeCodexContextBreakdown({
            from,
            to,
            top: 50,
            timeZoneContext,
          });
          if (!Number(result?.totals?.total_tokens || 0)) {
            const fallback = buildCodexCategoryFallbackFromQueue(await readQueueData(qp), {
              from,
              to,
              timeZoneContext,
            });
            json(res, { from, to, ...fallback });
            return true;
          }
          json(res, { from, to, ...result });
        } catch (e) {
          console.error("[LocalAPI] usage-category-breakdown(codex):", e?.message || e);
          json(res, { from, to, ...unsupportedCategoryPayload("codex"), error: "compute_failed" }, 500);
        }
        return true;
      }

      if (requestedSource === "grok") {
        try {
          const timeZoneContext = getTimeZoneContext(url);
          const result = await computeGrokContextBreakdown({
            from,
            to,
            top: 50,
            timeZoneContext,
          });
          json(res, { from, to, ...result });
        } catch (e) {
          console.error("[LocalAPI] usage-category-breakdown(grok):", e?.message || e);
          json(res, { from, to, ...unsupportedCategoryPayload("grok"), error: "compute_failed" }, 500);
        }
        return true;
      }

      json(res, { from, to, ...unsupportedCategoryPayload(requestedSource) });
      return true;
    }

    if (p === "/functions/tokentracker-limit-profiles") {
      if (!isAuthorizedLocalMutation(req) || req.headers["sec-fetch-site"] === "cross-site") {
        json(res, { code: "unauthorized" }, 401);
        return true;
      }
      try {
        const profiles = () => ({
          profiles: limitProfiles.list(),
          traeCnEnabled: require("./trae-cn-config").isTraeCnUsageEnabled(process.env),
        });
        if (req.method === "GET") json(res, profiles());
        else if (req.method === "POST") {
          const input = await readJsonBody(req).catch(() => null);
          if (input?.action === "refresh") {
            const result = input.id === "trae-cn"
              ? await require("./trae-cn-limits").fetchTraeCnLimits()
              : await limitProfiles.refresh(input.id, input.force === true);
            json(res, result);
          } else if (["add", "remove", "rename"].includes(input?.action)) {
            limitProfiles.change(input.action, input);
            json(res, profiles());
          } else json(res, { code: "invalid_action" }, 400);
        } else json(res, { code: "method_not_allowed" }, 405);
      } catch (error) {
        if (error instanceof ProfileError) json(res, { code: error.message }, 400);
        else json(res, { code: "profiles_unavailable" }, 500);
      }
      return true;
    }

    // --- project-usage-summary ---
    if (p === "/functions/tokentracker-project-usage-summary") {
      const limitParam = Number(url.searchParams.get("limit"));
      const limit = Number.isFinite(limitParam) && limitParam > 0
        ? Math.min(Math.floor(limitParam), PROJECT_USAGE_MAX_ENTRIES)
        : PROJECT_USAGE_MAX_ENTRIES;
      json(res, { generated_at: new Date().toISOString(), entries: await buildProjectUsageSummaryEntries(qp, url, limit) });
      return true;
    }

    // --- project-usage-detail ---
    // Per-project drill-down for the Project Usage modal: daily series,
    // per-source breakdown, and aggregate stats. Everything comes from the
    // local project bucket log — no external requests, no git access.
    if (p === "/functions/tokentracker-project-usage-detail") {
      const projectKey = url.searchParams.get("project_key") || "";
      if (!projectKey) {
        json(res, { error: "missing_project_key" }, 400);
        return true;
      }
      const { from, to, timeZoneContext, dayInRange, projectRows } =
        await readProjectUsageContext(qp, url);

      const emptyMeasures = () => ({
        total_tokens: 0,
        billable_total_tokens: 0,
        input_tokens: 0,
        output_tokens: 0,
        cached_input_tokens: 0,
        cache_creation_input_tokens: 0,
        reasoning_output_tokens: 0,
        conversation_count: 0,
      });
      const addMeasures = (acc, row) => {
        acc.total_tokens += Number(row.total_tokens || 0);
        acc.billable_total_tokens += Number(
          row.billable_total_tokens ?? row.total_tokens ?? 0,
        );
        acc.input_tokens += Number(row.input_tokens || 0);
        acc.output_tokens += Number(row.output_tokens || 0);
        acc.cached_input_tokens += Number(row.cached_input_tokens || 0);
        acc.cache_creation_input_tokens += Number(row.cache_creation_input_tokens || 0);
        acc.reasoning_output_tokens += Number(row.reasoning_output_tokens || 0);
        acc.conversation_count += Number(row.conversation_count || 0);
      };

      let projectRef = "";
      const totals = emptyMeasures();
      const byDay = new Map();
      const bySource = new Map();
      let rangeTotalTokens = 0;
      let processed = 0;
      for (const row of projectRows) {
        if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
        const day = rowDayKey(row, timeZoneContext);
        if (!dayInRange(day) || (inWindow && !inWindow(row))) continue;
        rangeTotalTokens += Number(row.total_tokens || 0);
        if (row.project_key !== projectKey) continue;
        if (!projectRef && row.project_ref) projectRef = row.project_ref;
        addMeasures(totals, row);

        const src = row.source || "unknown";
        if (day) {
          // `models` keyed by source (project rows carry no model column) —
          // it feeds TrendMonitor's stacked-segment slot so the modal chart
          // colors by provider exactly like the dashboard's Usage Trend.
          if (!byDay.has(day)) byDay.set(day, { day, ...emptyMeasures(), models: {} });
          const dayAgg = byDay.get(day);
          addMeasures(dayAgg, row);
          dayAgg.models[src] = (dayAgg.models[src] || 0) + Number(row.total_tokens || 0);
        }

        if (!bySource.has(src)) {
          bySource.set(src, {
            source: src,
            total_tokens: 0,
            conversation_count: 0,
            dayKeys: new Set(),
          });
        }
        const srcAgg = bySource.get(src);
        srcAgg.total_tokens += Number(row.total_tokens || 0);
        srcAgg.conversation_count += Number(row.conversation_count || 0);
        if (day) srcAgg.dayKeys.add(day);
      }

      json(res, {
        generated_at: new Date().toISOString(),
        from,
        to,
        project_key: projectKey,
        project_ref: projectRef,
        totals,
        days_active: byDay.size,
        // All-project total over the same range so the client can render
        // "share of everything you tracked" without a second request.
        range_total_tokens: rangeTotalTokens,
        daily: Array.from(byDay.values()).sort((a, b) => compareCodeUnits(a.day, b.day)),
        sources: Array.from(bySource.values())
          .sort((a, b) => b.total_tokens - a.total_tokens)
          .map(({ dayKeys, ...src }) => ({ ...src, days_active: dayKeys.size })),
      });
      return true;
    }

    // --- outbound proxy preference (manual / system / off) ---
    // Persisted on config.json next to the queue. GET is unauthenticated so the
    // settings page can probe availability; POST requires local-auth.
    if (p === "/functions/tokentracker-proxy-config") {
      const {
        normalizeProxyConfig,
        parseProxyPayload,
      } = require("./proxy-settings");
      const {
        applyUndiciProxyIfNeeded,
        getLastProxyApplyError,
        resolveEffectiveProxySource,
        invalidateSystemProxyCache,
      } = require("./proxy-env");
      const { writeFileAtomic, chmod600IfPossible } = require("./fs");
      const configPath = path.join(path.dirname(qp), "config.json");
      const readConfig = () => {
        try {
          const parsed = JSON.parse(fs.readFileSync(configPath, "utf8"));
          return parsed && typeof parsed === "object" ? parsed : {};
        } catch {
          return {};
        }
      };
      const writeConfig = async (next) => {
        await writeFileAtomic(configPath, JSON.stringify(next, null, 2));
        await chmod600IfPossible(configPath);
      };
      const toResponse = (configObj) => {
        const normalized = normalizeProxyConfig(configObj?.proxy);
        const effective = resolveEffectiveProxySource({
          env: process.env,
          proxyConfig: configObj?.proxy,
        });
        return {
          mode: normalized.mode,
          protocol: normalized.protocol,
          host: normalized.host,
          port: normalized.port,
          effective: effective.source,
          applyError: getLastProxyApplyError(),
        };
      };
      const method = String(req.method || "GET").toUpperCase();
      if (method === "GET") {
        json(res, toResponse(readConfig()));
        return true;
      }
      if (method === "POST" || method === "PUT") {
        if (!isAuthorizedLocalMutation(req)) {
          json(res, { ok: false, error: "Unauthorized" }, 401);
          return true;
        }
        let body = {};
        try {
          body = await readJsonBody(req);
        } catch {
          json(res, { ok: false, error: "invalid JSON" }, 400);
          return true;
        }
        const parsed = parseProxyPayload(body);
        if (!parsed.ok) {
          json(res, { ok: false, error: parsed.error }, 400);
          return true;
        }
        let proxyConfig;
        try {
          // Read-modify-write under the shared config lock so a concurrent
          // instance save cannot interleave and silently revert either change.
          await withConfigLock(async () => {
            const current = readConfig();
            const prevProxy = current.proxy && typeof current.proxy === "object" && !Array.isArray(current.proxy)
              ? current.proxy
              : {};
            current.proxy = {
              ...prevProxy,
              mode: parsed.value.mode,
              protocol: parsed.value.protocol,
              host: parsed.value.host,
              port: parsed.value.port,
            };
            await writeConfig(current);
            proxyConfig = current.proxy;
          });
        } catch (error) {
          json(res, { ok: false, error: error?.message || "failed to save proxy config" }, 500);
          return true;
        }
        invalidateSystemProxyCache();
        const applyResult = applyUndiciProxyIfNeeded({ proxyConfig });
        json(res, {
          ok: applyResult?.ok !== false,
          unprotected: applyResult?.unprotected === true,
          ...toResponse({ proxy: proxyConfig }),
        });
        return true;
      }
      json(res, { error: "Method Not Allowed" }, 405);
      return true;
    }

    if (p === "/functions/tokentracker-proxy-test") {
      const { parseProxyPayload, buildProxyUrl } = require("./proxy-settings");
      const { runProxyConnectivityTest } = require("./proxy-env");
      if (String(req.method || "GET").toUpperCase() !== "POST") {
        json(res, { error: "Method Not Allowed" }, 405);
        return true;
      }
      if (!isAuthorizedLocalMutation(req)) {
        json(res, { ok: false, error: "Unauthorized" }, 401);
        return true;
      }
      let body = {};
      try {
        body = await readJsonBody(req);
      } catch {
        json(res, { ok: false, error: "invalid JSON" }, 400);
        return true;
      }
      const parsed = parseProxyPayload({ ...body, mode: "manual" });
      if (!parsed.ok) {
        json(res, { ok: false, error: parsed.error }, 400);
        return true;
      }
      const proxyUrl = buildProxyUrl({ ...parsed.value, mode: "manual" });
      const configPath = path.join(path.dirname(qp), "config.json");
      let config = {};
      try {
        config = JSON.parse(fs.readFileSync(configPath, "utf8")) || {};
      } catch {
        config = {};
      }
      const runtime = resolveRuntimeConfig({ config, env: process.env });
      const targetUrl = runtime.dashboardUrl || runtime.baseUrl;
      const result = await runProxyConnectivityTest({
        proxyUrl,
        targetUrl,
        timeoutMs: 5000,
      });
      json(res, result);
      return true;
    }

    // --- machine-id (stable per-machine device identity) ---
    // Local usage transfer between machines keys a device on the MACHINE, not
    // the browser — see getOrCreateMachineId above.
    if (p === "/functions/tokentracker-machine-id") {
      json(res, {
        machineId: await withConfigLock(() => getOrCreateMachineId(qp)),
        deviceName: getSystemDeviceName(),
      });
      return true;
    }

    // --- usage-hourly (stub for day-view) ---
    if (p === "/functions/tokentracker-usage-hourly") {
      const day = url.searchParams.get("day") || new Date().toISOString().slice(0, 10);
      const timeZoneContext = getTimeZoneContext(url);
      const { rows, scope, excludedSources } = await scopedQueueRows(qp, url);
      const data = await aggregateHourlyByDay(rows, day, timeZoneContext);
      json(res, { day, scope, excluded_sources: excludedSources, data });
      return true;
    }

    // --- usage-monthly (stub for trend view) ---
    if (p === "/functions/tokentracker-usage-monthly") {
      const from = url.searchParams.get("from") || "";
      const to = url.searchParams.get("to") || "";
      const timeZoneContext = getTimeZoneContext(url);
      const { rows, scope, excludedSources } = await scopedQueueRows(qp, url);
      const byMonth = new Map();
      let processed = 0;
      for (const row of rows) {
        if (++processed % AGGREGATION_BATCH_ROWS === 0) await yieldToRequests();
        if (!row.hour_start) continue;
        const day = rowDayKey(row, timeZoneContext);
        if (!day || day < from || day > to) continue;
        const month = day.slice(0, 7);
        if (!byMonth.has(month))
          byMonth.set(month, { month, total_tokens: 0, billable_total_tokens: 0, input_tokens: 0, output_tokens: 0, cached_input_tokens: 0, cache_creation_input_tokens: 0, reasoning_output_tokens: 0, conversation_count: 0 });
        const a = byMonth.get(month);
        a.total_tokens += row.total_tokens || 0;
        a.billable_total_tokens += row.billable_total_tokens ?? row.total_tokens ?? 0;
        a.input_tokens += row.input_tokens || 0;
        a.output_tokens += row.output_tokens || 0;
        a.cached_input_tokens += row.cached_input_tokens || 0;
        a.cache_creation_input_tokens += row.cache_creation_input_tokens || 0;
        a.reasoning_output_tokens += row.reasoning_output_tokens || 0;
        a.conversation_count += row.conversation_count || 0;

        if (!a.models) {
          a.models = {};
        }
        const model = row.model || "unknown";
        a.models[model] = (a.models[model] || 0) + (row.total_tokens || 0);
      }
      json(res, { from, to, scope, excluded_sources: excludedSources, data: Array.from(byMonth.values()).sort((a, b) => compareCodeUnits(a.month, b.month)) });
      return true;
    }

    // --- Codex-compatible pet manager ---
    if (p === "/functions/tokentracker-pets") {
      const method = String(req.method || "GET").toUpperCase();
      const pets = require("./pet-packages");
      try {
        if (method === "GET") {
          if (url.searchParams.get("scope") === "codex") {
            const importable = pets.listCodexImportablePets();
            json(res, { importable, codexDetected: importable.length > 0 });
            return true;
          }
          json(res, {
            pets: pets.listInstalledPets(),
            hiddenBuiltinIds: pets.readHiddenBuiltinIds(),
          });
          return true;
        }
        if (method === "POST") {
          if (!isAuthorizedLocalMutation(req)) {
            json(res, { ok: false, error: "Unauthorized" }, 401);
            return true;
          }
          const body = await readJsonBody(req);
          if (body?.action === "install_url") {
            json(res, { ok: true, pet: await pets.installFromCodexPets(body.url || body.id) });
            return true;
          }
          if (body?.action === "remove") {
            json(res, { ok: true, ...pets.removeInstalledPet(body.id) });
            return true;
          }
          if (body?.action === "import_codex") {
            json(res, { ok: true, ...pets.importFromCodex(body.ids) });
            return true;
          }
          json(res, { ok: false, error: "Unknown pets action" }, 400);
          return true;
        }
        json(res, { ok: false, error: "Method Not Allowed" }, 405);
      } catch (error) {
        json(res, { ok: false, error: error?.message || "Pet operation failed" }, 400);
      }
      return true;
    }

    // --- subscription manager (manual billing plans, issue #460) ---
    // User-entered renewal/expiry dates. Local-only store that lives next to
    // queue.jsonl; distinct from usage-limits window resets and the
    // auto-detected subscriptions in subscriptions.js.
    if (p === "/functions/tokentracker-subscription-manager") {
      const method = String(req.method || "GET").toUpperCase();
      const manager = require("./subscription-manager");
      const trackerDir = path.dirname(qp);
      try {
        if (method === "GET") {
          json(res, { subscriptions: await manager.listSubscriptions({ trackerDir }) });
          return true;
        }
        if (method === "POST") {
          if (!isAuthorizedLocalMutation(req)) {
            json(res, { ok: false, error: "Unauthorized" }, 401);
            return true;
          }
          const body = await readJsonBody(req);
          if (body?.action === "create") {
            json(res, {
              ok: true,
              subscription: await manager.createSubscription({
                trackerDir: trackerDataDir,
                fields: body.subscription || body,
              }),
            });
            return true;
          }
          if (body?.action === "update") {
            json(res, {
              ok: true,
              subscription: await manager.updateSubscription({
                trackerDir: trackerDataDir,
                id: body.id,
                fields: body.subscription || body,
              }),
            });
            return true;
          }
          if (body?.action === "delete") {
            json(res, {
              ok: true,
              ...(await manager.deleteSubscription({ trackerDir, id: body.id })),
            });
            return true;
          }
          json(res, { ok: false, error: "Unknown subscription-manager action" }, 400);
          return true;
        }
        json(res, { ok: false, error: "Method Not Allowed" }, 405);
      } catch (error) {
        json(res, { ok: false, error: error?.message || "Subscription operation failed" }, 400);
      }
      return true;
    }

    // --- skills manager ---
    if (p === "/functions/tokentracker-skills") {
      const method = String(req.method || "GET").toUpperCase();
      const skills = require("./skills-manager");
      try {
        if (method === "GET") {
          const mode = url.searchParams.get("mode") || "installed";
          if (mode === "installed") {
            json(res, { targets: skills.targetList(), skills: skills.listInstalledSkills() });
            return true;
          }
          if (mode === "repos") {
            json(res, { repos: skills.listRepos() });
            return true;
          }
          if (mode === "discover") {
            const force = url.searchParams.get("force") === "1";
            json(res, await skills.discoverSkills({ force }));
            return true;
          }
          if (mode === "search") {
            const data = await skills.searchSkillsSh(
              url.searchParams.get("q") || "",
              Number(url.searchParams.get("limit") || 20),
              Number(url.searchParams.get("offset") || 0),
            );
            json(res, data);
            return true;
          }
          if (mode === "popular") {
            const force = url.searchParams.get("force") === "1";
            json(res, await skills.fetchPopularSkillsSh({ force }));
            return true;
          }
          if (mode === "updates") {
            const force = url.searchParams.get("force") === "1";
            json(res, await skills.checkUpdates({ force }));
            return true;
          }
          if (mode === "activity") {
            const limit = Number(url.searchParams.get("limit") || 50);
            json(res, { activity: skills.readActivity(limit) });
            return true;
          }
          if (mode === "skill_usage") {
            const force = url.searchParams.get("force") === "1";
            const usage = await require("./skill-usage").scanSkillUsage({ force });
            await ensurePricingLoaded();
            // Join raw per-skill aggregates against installed skills so we can
            // separate user-installed skills (where "dead weight" = unused) from
            // Claude Code built-in tools (bash/agent/…), which dominate the logs
            // and are NOT uninstallable. Cost is priced per-model (source=claude).
            const installed = skills.listInstalledSkills();
            const skillDirectoryLeaf = (value) =>
              String(value || "").replace(/\\/g, "/").split("/").filter(Boolean).pop()?.trim().toLowerCase() || "";
            const leafCounts = new Map();
            for (const s of installed) {
              const leaf = skillDirectoryLeaf(s.directory);
              if (leaf) leafCounts.set(leaf, (leafCounts.get(leaf) || 0) + 1);
            }
            const installedByDirectory = new Map();
            const installedByLeaf = new Map();
            const nameCounts = new Map();
            const installedByName = new Map();
            for (const s of installed) {
              const dir = String(s.directory || "").trim().toLowerCase();
              if (dir) installedByDirectory.set(dir, s);
              const leaf = skillDirectoryLeaf(s.directory);
              if (leaf && leafCounts.get(leaf) === 1) installedByLeaf.set(leaf, s);
              const name = String(s.name || "").trim().toLowerCase();
              if (name) {
                nameCounts.set(name, (nameCounts.get(name) || 0) + 1);
                if (!installedByName.has(name)) installedByName.set(name, s);
              }
            }
            const findInstalledSkill = (value) => {
              const norm = String(value || "").trim().toLowerCase();
              if (!norm) return null;
              if (installedByDirectory.has(norm)) return installedByDirectory.get(norm);
              if (installedByLeaf.has(norm)) return installedByLeaf.get(norm);
              if (nameCounts.get(norm) === 1) return installedByName.get(norm);
              if (leafCounts.get(norm) > 1) return null;
              return null;
            };
            const usedSkillIds = new Set();
            const priced = usage.skills.map((entry) => {
              let cost = 0;
              for (const [model, tokens] of Object.entries(entry.models || {})) {
                cost += computeRowCost({ ...tokens, model, source: "claude" });
              }
              const match = findInstalledSkill(entry.skill);
              if (match?.id) usedSkillIds.add(match.id);
              return {
                skill: entry.skill,
                invocations: entry.invocations,
                lastUsedAt: entry.lastUsedAt,
                tokens: entry.tokens,
                cost,
                installed: Boolean(match),
                skillId: match?.id || null,
                directory: match?.directory || null,
              };
            });
            // Installed skills with zero invocations = dead-weight candidates.
            const unusedInstalled = installed
              .filter((s) => !s.readOnly && !usedSkillIds.has(s.id))
              .map((s) => ({ skillId: s.id, directory: s.directory, name: s.name }));
            json(res, {
              generatedAt: usage.generatedAt,
              scannedFiles: usage.scannedFiles,
              totalInvocations: usage.totalInvocations,
              cached: usage.cached,
              skills: priced,
              unusedInstalled,
            });
            return true;
          }
          json(res, { error: "Unknown skills mode" }, 400);
          return true;
        }

        if (method === "POST") {
          if (!isAuthorizedLocalMutation(req)) {
            json(res, { ok: false, error: "Unauthorized" }, 401);
            return true;
          }
          const body = await readJsonBody(req);
          const action = String(body?.action || "");
          if (action === "install") {
            json(res, { ok: true, skill: await skills.installSkill(body.skill, body.targets || ["claude", "codex"]) });
            return true;
          }
          if (action === "update_all") {
            // Partial success is normal, so this reports per-skill rather than failing.
            json(res, { ok: true, ...(await skills.updateSkills(Array.isArray(body.ids) ? body.ids : [])) });
            return true;
          }
          if (action === "uninstall") {
            json(res, { ok: true, ...(skills.uninstallSkill(body.id) || {}) });
            return true;
          }
          if (action === "restore") {
            json(res, { ok: true, skill: skills.restoreSkill(body.id) });
            return true;
          }
          if (action === "set_targets") {
            json(res, { ok: true, skill: skills.setSkillTargets(body.id, body.targets || []) });
            return true;
          }
          if (action === "import_local") {
            json(res, { ok: true, skill: skills.importLocalSkill(body.directory, body.targets || []) });
            return true;
          }
          if (action === "delete_local") {
            json(res, { ok: true, ...(skills.deleteLocalSkill(body.directory, body.targets || []) || {}) });
            return true;
          }
          if (action === "add_repo") {
            json(res, { ok: true, repo: skills.addRepo(body.repo) });
            return true;
          }
          if (action === "remove_repo") {
            json(res, { ok: true, ...(skills.removeRepo(body.owner, body.name) || {}) });
            return true;
          }
          json(res, { ok: false, error: "Unknown skills action" }, 400);
          return true;
        }

        json(res, { ok: false, error: "Method Not Allowed" }, 405);
      } catch (e) {
        json(res, { ok: false, error: e?.message || "Unknown skills error" }, 500);
      }
      return true;
    }

    // --- achievements (local badges) ---
    if (p === "/functions/tokentracker-achievements") {
      const timeZoneContext = getTimeZoneContext(url);
      const queueRows = await readQueueData(qp);
      const { projectRows } = await readProjectUsageContext(qp, url);
      json(res, {
        generated_at: new Date().toISOString(),
        achievements: computeLocalAchievements(queueRows, projectRows, { timeZoneContext }),
      });
      return true;
    }

    // --- provider API keys saved from the Limits panel ---
    // The key lives in a 0600 file next to the queue, never in the launch
    // environment: a global `launchctl setenv` reaches every launchd app on
    // macOS, which is exactly the cross-app leak in #837. GET only reports
    // whether a key exists and where it came from; it never echoes the secret.
    if (p === "/functions/tokentracker-provider-key") {
      const {
        envNameForProvider,
        isProviderId,
        normalizeApiKey,
        readStoredApiKey,
        writeStoredApiKey,
      } = require("./provider-api-key-store");
      const method = String(req.method || "GET").toUpperCase();
      if (method === "GET") {
        const provider = String(url.searchParams.get("provider") || "").trim();
        if (!isProviderId(provider)) {
          json(res, { error: "Unknown provider" }, 400);
          return true;
        }
        const envName = envNameForProvider(provider);
        const envValue = envName ? process.env[envName] : "";
        const hasEnvKey = typeof envValue === "string" && Boolean(envValue.trim());
        const hasStoredKey = Boolean(readStoredApiKey({ provider, trackerDir: trackerDataDir }));
        json(res, {
          provider,
          configured: hasEnvKey || hasStoredKey,
          source: hasEnvKey ? "env" : hasStoredKey ? "stored" : "none",
        });
        return true;
      }
      if (method === "POST" || method === "PUT") {
        if (!isAuthorizedLocalMutation(req)) {
          res.forkMeta = null;
          json(res, { ok: false, error: "Unauthorized" }, 401);
          return true;
        }
        let body;
        try {
          body = await readJsonBody(req);
        } catch {
          json(res, { ok: false, error: "Invalid JSON body" }, 400);
          return true;
        }
        const provider = typeof body?.provider === "string" ? body.provider.trim() : "";
        if (!isProviderId(provider)) {
          json(res, { ok: false, error: "Unknown provider" }, 400);
          return true;
        }
        if (!normalizeApiKey(body?.apiKey)) {
          json(res, { ok: false, error: "Invalid API key" }, 400);
          return true;
        }
        try {
          await writeStoredApiKey({ provider, trackerDir: trackerDataDir, apiKey: body.apiKey });
        } catch {
          json(res, { ok: false, error: "Could not save the API key" }, 500);
          return true;
        }
        // The in-memory aggregate would otherwise keep serving the previous
        // credential's row (or "not configured") until its TTL expires.
        try {
          const {
            resetUsageLimitsCache,
            resolveOpencodeGoLimitsCachePath,
            resolveZcodeLimitsCachePath,
          } = require("./usage-limits");
          resetUsageLimitsCache({ invalidateInFlight: true });
          if (provider === "opencode-go") {
            // The disk snapshot is the stale-bars fallback; it must not
            // outlive the key that produced it.
            await fs.promises.unlink(resolveOpencodeGoLimitsCachePath({ trackerDir: trackerDataDir })).catch(() => {});
          }
          if (provider === "zcode") {
            const { zcodeLimitsCachePath } = require("./zcode-limits");
            await fs.promises.unlink(resolveZcodeLimitsCachePath({ trackerDir: trackerDataDir })).catch(() => {});
            await fs.promises.unlink(zcodeLimitsCachePath({ trackerDir: trackerDataDir })).catch(() => {});
          }
        } catch {
          /* cache invalidation is best effort; the stored key is authoritative */
        }
        json(res, { ok: true, configured: true, source: "stored" });
        return true;
      }
      json(res, { error: "Method Not Allowed" }, 405);
      return true;
    }

    // --- usage-limits ---
    if (p === "/functions/tokentracker-usage-limits") {
      const { getUsageLimits, resetUsageLimitsCache, normalizeHiddenProviders } = require("./usage-limits");
      try {
        // Devin quota is opt-in (Settings > Usage & Limits > Providers). An
        // explicit devin=1 without local authentication is rejected before any
        // cache reset or provider work — silently downgrading it to a disabled
        // response would misreport an enabled client as a disabled provider.
        // Authorization is evaluated unconditionally so the check never depends
        // on the user-controlled opt-in flag itself.
        const localAuthorized = isAuthorizedLocalMutation(req);
        const devinParam = url.searchParams.get("devin");
        const devinEnabled = devinParam === "1" || devinParam === "true";
        // Provider visibility gate (#956): hidden=<csv> names provider rows to
        // skip entirely — no upstream call, no credential read. Like devin=1,
        // an explicit list is honored only together with the loopback auth
        // header (letting an unauthenticated caller scope the fetch would let
        // it pick exactly which credentials to leave alone). Unknown ids are
        // dropped by the normalizer, so the gate only ever narrows.
        const hiddenProviders = normalizeHiddenProviders(url.searchParams.get("hidden"));
        if ((devinEnabled || hiddenProviders) && !localAuthorized) {
          // The bare error contract: no fork device decoration here — an
          // unauthorized caller must not receive machine identity, and the
          // dashboard treats this exact body as the auth-failure signal.
          res.forkMeta = null;
          json(res, { error: "Unauthorized" }, 401);
          return true;
        }
        const refreshParam = url.searchParams.get("refresh");
        const forceRefresh = refreshParam === "1" || refreshParam === "true";
        if (forceRefresh) {
          resetUsageLimitsCache();
        }
        const data = await getUsageLimits({
          home: os.homedir(),
          trackerDir: trackerDataDir,
          env: process.env,
          platform: process.platform,
          // Punches through the Claude disk fresh-cache (but not the 429
          // cooldown) — an explicit user refresh should hit upstream.
          forceRefresh,
          devinEnabled,
          hiddenProviders,
        });
        const { publicUsageLimitsSnapshot } = require("./usage-limits");
        const snapshot = publicUsageLimitsSnapshot(data);
        json(res, snapshot);
      } catch (e) {
        json(res, { error: e?.message || "Unknown error" }, 500);
      }
      return true;
    }

    return false;
  }

  handleLocalApi.isAllowedRequestHost = (headers) =>
    isAllowedHostHeader(headers, { localHosts: getEffectiveLocalHostsSafe() });

  handleLocalApi.warmSessionsCache = async () => {
    try {
      const sessionAnalytics = require("./session-analytics");
      const { listSessionsForBrowser, resolveSessionSidecarPath } = sessionAnalytics;
      const defaultUrl = new URL("http://localhost/functions/tokentracker-sessions?include_buckets=0&include_model_detail=0");
      const timeZoneContext = getTimeZoneContext(defaultUrl);
      const cacheParams = {
        sidecarPath: resolveSessionSidecarPath(os.homedir()),
        from: "",
        to: "",
        limit: 0,
        includeBuckets: false,
        includeModelDetail: false,
        ...timeZoneContext,
      };
      // First warm sidecarReadCache from disk if available, then ensure the
      // incremental scan is fresh so subsequent page opens hit warm memory.
      const peek = typeof sessionAnalytics.peekCachedSessionAnalytics === "function"
        ? sessionAnalytics.peekCachedSessionAnalytics()
        : null;
      const sessions = peek && !peek.stale
        ? peek.rows
        : await sessionAnalytics.buildSessionAnalytics({ recheck: false });
      const result = listSessionsForBrowser(sessions, {
        from: "",
        to: "",
        limit: 0,
        includeBuckets: false,
        includeModelDetail: false,
        ...timeZoneContext,
      });
      const afterBuildCacheKey = sessionsResponseCacheKey(cacheParams);
      const body = JSON.stringify({ from: "", to: "", ...result });
      const afterSerializeCacheKey = sessionsResponseCacheKey(cacheParams);
      const cacheable = Boolean(afterBuildCacheKey) &&
        afterBuildCacheKey === afterSerializeCacheKey &&
        result.data_health.status !== "partial";
      if (cacheable) {
        const entry = rememberSessionsResponse(afterBuildCacheKey, Buffer.from(body));
        if (entry.raw.length > 32 * 1024 && !entry.br) {
          entry.br = brotliCompressAsync(entry.raw, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 5 } });
          entry.br.catch(() => { entry.br = null; });
        }
      }
    } catch {
      // Pre-warming is purely opportunistic; never disturb normal serving.
    }
  };

  return handleLocalApi;
}

module.exports = {
  localSyncWarnings,
  parseLocalHosts,
  normalizeLocalHostAlias,
  isLoopbackHostname,
  isAllowedHostHeader,
  hasAllowedLoopbackOrigin,
  createLocalApiHandler,
  resolveQueuePath,
  // Exported for cross-consumer tests (pricing + native contract lock).
  MODEL_PRICING,
  getModelPricing,
  computeRowCost,
  ensurePricingLoaded,
  // Shared legacy-row correction so every queue reader (main queue, project
  // queue, wrapped aggregator) reports the same numbers for the same data.
  normalizeQueueRow,
  // Machine-stable identity (config.json machineId) — used by local usage
  // transfer and the machine-id endpoint; the hostname is only a
  // human-readable label.
  getOrCreateMachineId,
  computeStableMachineId,
  getSystemDeviceName,
  // Local achievement compute — exported for test/local-achievements.test.js.
  computeLocalAchievements,
  LOCAL_BADGE_THRESHOLDS,
};
