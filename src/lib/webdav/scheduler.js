// WebDAV sync scheduler — runs inside the local serve process (never a
// separate daemon). Owns the sync cycle described in SYNC_DESIGN §5:
//
//   export (own device docs, only on content change)
//   → import (other devices' new segments)
//   → update state.json (last success / failure / backoff)
//
// Failure handling: network/5xx failures back off exponentially
// (1m → 5m → 15m → 60m cap); 401 pauses automatic retries but manual
// sync-now always works. Local collection and viewing never depend on this
// loop succeeding.

const fs = require("node:fs/promises");
const path = require("node:path");

const { WebDavClient } = require("./client");
const {
  serializeDocument,
  parseDocument,
  baseFileName,
  segmentFileName,
  parseDocFileName,
} = require("../sync-store/format");
const exporter = require("../sync-store/exporter");
const { createDeviceImportStore, mergeBucketsAcrossDevices } = require("../sync-store/importer");

const DEFAULT_INTERVAL_MINUTES = 5;
// Personal usage changes on a minutes scale; the change-detection means an
// unchanged cycle costs one PROPFIND per device, which keeps request volume
// well inside WebDAV providers' rate limits (e.g. jianguiyun's per-request
// quotas). 5 minutes balances freshness against that budget.
const BACKOFF_STEPS_MS = [60_000, 5 * 60_000, 15 * 60_000, 60 * 60_000];
const SEGMENTS_BEFORE_BASE = 20;
const BASES_TO_KEEP = 3;

function webdavDirFor(trackerDir) {
  return path.join(trackerDir, "webdav");
}

async function readJson(filePath, fallback) {
  try {
    return JSON.parse(await fs.readFile(filePath, "utf8"));
  } catch {
    return fallback;
  }
}

async function writeJsonAtomic(filePath, value) {
  await fs.mkdir(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp-${process.pid}-${Date.now()}`;
  await fs.writeFile(tmp, JSON.stringify(value, null, 2), { encoding: "utf8", mode: 0o600 });
  await fs.rename(tmp, filePath);
}

function normalizeConfig(raw) {
  if (!raw || typeof raw !== "object") return null;
  const url = typeof raw.url === "string" ? raw.url.trim() : "";
  const username = typeof raw.username === "string" ? raw.username.trim() : "";
  const directory = typeof raw.directory === "string" && raw.directory.trim()
    ? raw.directory.trim().replace(/^\/+|\/+$/g, "")
    : "tokentracker-fork";
  const deviceName = typeof raw.device_name === "string" && raw.device_name.trim()
    ? raw.device_name.trim()
    : null;
  const enabled = raw.enabled !== false;
  if (!/^https:\/\/|^http:\/\/localhost(:|$)|^http:\/\/127\.0\.0\.1(:|$)/.test(url)) {
    return null; // HTTPS required outside local test servers
  }
  if (!username) return null;
  return {
    url: url.replace(/\/+$/, ""),
    username,
    directory,
    deviceName,
    enabled,
    intervalMinutes: Number(raw.interval_minutes) > 0 ? Number(raw.interval_minutes) : DEFAULT_INTERVAL_MINUTES,
  };
}

// ---------------------------------------------------------------------------
// One sync cycle. Pure with respect to injected collaborators; persists only
// through the passed stores so tests can drive it against fixtures.
// ---------------------------------------------------------------------------

async function runSyncCycle({
  config,
  password,
  machineId,
  trackerDir,
  state, // current state object (mutated and returned)
  client, // optional injected WebDavClient
  fetchImpl,
  now = () => Date.now(),
}) {
  const normalized = normalizeConfig(config);
  if (!normalized) {
    return { ok: false, code: "INVALID_CONFIG", state };
  }
  if (!normalized.enabled) {
    return { ok: true, skipped: "disabled", state };
  }
  if (!password) {
    return { ok: false, code: "MISSING_CREDENTIAL", state };
  }

  const dav = client || new WebDavClient({
    baseUrl: normalized.url,
    username: normalized.username,
    password,
    fetchImpl,
  });
  const rootDir = normalized.directory;
  const deviceDir = `${rootDir}/devices/${machineId}`;
  const importsDir = path.join(webdavDirFor(trackerDir), "imports");
  const notes = [];

  // --- export -------------------------------------------------------------
  const queuePath = path.join(trackerDir, "queue.jsonl");
  const projectQueuePath = path.join(trackerDir, "project.queue.jsonl");

  await dav.ensureCollection(deviceDir);

  const remoteOwnFiles = await dav.list(deviceDir);
  if (!remoteOwnFiles.ok) {
    throw Object.assign(new Error(`export listing failed (${remoteOwnFiles.status})`), {
      code: remoteOwnFiles.status === 401 ? "WEBDAV_UNAUTHORIZED" : "WEBDAV_HTTP",
      status: remoteOwnFiles.status,
    });
  }
  const serverSeqs = { buckets: 0, projects: 0 };
  const remoteSegmentsSinceBase = { buckets: 0, projects: 0 };
  const remoteBases = { buckets: [], projects: [] };
  for (const entry of remoteOwnFiles.entries) {
    const parsed = parseDocFileName(entry.name);
    if (!parsed) continue;
    if (parsed.seq > (serverSeqs[parsed.kind] || 0)) serverSeqs[parsed.kind] = parsed.seq;
    if (parsed.variant === "seg") remoteSegmentsSinceBase[parsed.kind] += 1;
    else remoteBases[parsed.kind].push({ seq: parsed.seq, name: entry.name });
  }

  const exportPlan = [];
  for (const kind of ["buckets", "projects"]) {
    const rows = kind === "buckets"
      ? exporter.buildBucketsRows({ queuePath, machineId })
      : exporter.buildProjectsRows({ projectQueuePath, machineId });
    const hash = exporter.stableRowsHash(rows);
    const lastSeq = Math.max(Number(state.docs?.[kind]?.seq || 0), serverSeqs[kind]);
    const lastHash = state.docs?.[kind]?.hash;
    if (hash === lastHash && lastSeq > 0 && !state.force_base) {
      continue; // no change, no upload
    }
    const nextSeq = lastSeq + 1;
    // Re-base when the segment chain grows too long, after a device restore
    // (server seq ahead of local state), or on first export.
    const rebase = state.force_base || lastSeq === 0 || remoteSegmentsSinceBase[kind] >= SEGMENTS_BEFORE_BASE;
    const fileName = rebase ? baseFileName(kind, nextSeq) : segmentFileName(kind, nextSeq);
    exportPlan.push({
      kind,
      rows,
      hash,
      seq: nextSeq,
      rebase,
      fileName,
      sinceSeq: rebase ? null : lastSeq,
    });
  }

  for (const plan of exportPlan) {
    const content = serializeDocument({
      kind: plan.kind,
      device: machineId,
      seq: plan.seq,
      sinceSeq: plan.sinceSeq,
      rows: plan.rows,
    });
    const put = await dav.putAtomic(`${deviceDir}/${plan.fileName}`, content);
    if (!put.ok) {
      throw Object.assign(new Error(`upload ${plan.kind} failed (${put.status})`), {
        code: put.status === 401 ? "WEBDAV_UNAUTHORIZED" : "WEBDAV_UPLOAD_FAILED",
        status: put.status,
        retryAfterMs: put.retryAfterMs,
      });
    }
    state.docs = state.docs || {};
    state.docs[plan.kind] = { seq: plan.seq, hash: plan.hash, at: new Date(now()).toISOString() };
    notes.push(`exported ${plan.kind} seq ${plan.seq}${plan.rebase ? " (base)" : ""}`);

    // Bounded history housekeeping on our OWN files only: after publishing a
    // new base, older segments and surplus bases may go.
    if (plan.rebase) {
      const cleanable = [...remoteOwnFiles.entries]
        .map((entry) => ({ entry, parsed: parseDocFileName(entry.name) }))
        .filter(({ parsed }) => parsed && parsed.kind === plan.kind && parsed.seq < plan.seq)
        .sort((a, b) => a.parsed.seq - b.parsed.seq);
      const bases = cleanable.filter(({ parsed }) => parsed.variant === "base");
      const basesToRemove = new Set(
        bases.slice(0, Math.max(0, bases.length - (BASES_TO_KEEP - 1))).map(({ entry }) => entry.name),
      );
      for (const { entry, parsed } of cleanable) {
        if (parsed.variant === "seg" || basesToRemove.has(entry.name)) {
          await dav.delete(`${deviceDir}/${entry.name}`).catch(() => {});
        }
      }
    }
  }
  state.force_base = false;

  // device.json — device name/platform for the dashboard device list. Small
  // and mutable, so a plain PUT is fine; only append-critical documents need
  // the atomic part+MOVE publish.
  const deviceDoc = {
    format: 1,
    id: machineId,
    name: normalized.deviceName || machineId,
    platform: process.platform,
    app_version: readAppVersion(),
    updated_at: new Date(now()).toISOString(),
  };
  const devicePut = await dav.put(`${deviceDir}/device.json`, JSON.stringify(deviceDoc, null, 2) + "\n");
  if (!devicePut.ok) {
    throw Object.assign(new Error(`device.json upload failed (${devicePut.status})`), {
      code: devicePut.status === 401 ? "WEBDAV_UNAUTHORIZED" : "WEBDAV_UPLOAD_FAILED",
      status: devicePut.status,
      retryAfterMs: devicePut.retryAfterMs,
    });
  }

  // --- import -------------------------------------------------------------
  const devicesListing = await dav.list(`${rootDir}/devices`);
  if (!devicesListing.ok) {
    throw Object.assign(new Error(`device listing failed (${devicesListing.status})`), {
      code: devicesListing.status === 401 ? "WEBDAV_UNAUTHORIZED" : "WEBDAV_HTTP",
      status: devicesListing.status,
    });
  }
  const imported = {};
  const listedPath = joinCollectionPath(`${rootDir}/devices`);
  for (const entry of devicesListing.entries) {
    if (!entry.isCollection) continue;
    if (normalizeCollectionHref(entry.href) === listedPath) continue; // the listing's own row
    const remoteMachineId = entry.name;
    if (remoteMachineId === machineId) continue;
    const store = createDeviceImportStore({ importsDir, machineId: remoteMachineId });
    const highWater = await store.highWater();
    const docs = await dav.list(`${rootDir}/devices/${remoteMachineId}`);
    if (!docs.ok) {
      imported[remoteMachineId] = { ok: false, status: docs.status };
      notes.push(`import listing failed for ${remoteMachineId}`);
      continue;
    }
    const files = docs.entries
      .map((fileEntry) => ({ name: fileEntry.name, parsed: parseDocFileName(fileEntry.name) }))
      .filter(({ parsed }) => parsed)
      .sort((a, b) => a.parsed.seq - b.parsed.seq);
    // Only the highest base PER KIND matters; older bases of the same kind are
    // superseded (their rows ride the newest base).
    const highestBaseByKind = new Map();
    for (const file of files) {
      if (file.parsed.variant !== "base") continue;
      const current = highestBaseByKind.get(file.parsed.kind);
      if (!current || file.parsed.seq > current.parsed.seq) highestBaseByKind.set(file.parsed.kind, file);
    }
    let appliedAny = false;
    let failedAny = false;
    for (const file of files) {
      if (file.parsed.variant === "base" && highestBaseByKind.get(file.parsed.kind) !== file) continue;
      if (file.parsed.seq <= (highWater[file.parsed.kind] || 0)) continue;
      const got = await dav.get(`${rootDir}/devices/${remoteMachineId}/${file.name}`);
      if (!got.ok || got.notFound || got.body == null) {
        failedAny = true;
        continue;
      }
      try {
        const doc = parseDocument(got.body);
        await store.applyDocument(doc);
        appliedAny = true;
      } catch (error) {
        // Corrupt/half file: skip and report; the device's next export or the
        // base rebuild repairs it. Never abort the whole import.
        failedAny = true;
        notes.push(`skipped corrupt ${remoteMachineId}/${file.name}: ${error.reason || error.message}`);
      }
    }
    const info = await dav.get(`${rootDir}/devices/${remoteMachineId}/device.json`);
    if (info.ok && info.body) {
      try {
        await store.saveDeviceInfo(JSON.parse(info.body));
      } catch { /* non-fatal */ }
    }
    imported[remoteMachineId] = { ok: !failedAny, updated: appliedAny };
  }

  state.imported = imported;
  state.last_success_at = new Date(now()).toISOString();
  state.last_failure = null;
  state.backoff_step = 0;
  state.backoff_until_ms = 0;
  state.notes = notes.slice(-20);
  return { ok: true, exported: exportPlan.map((plan) => plan.kind), imported, state };
}

function normalizeCollectionHref(href) {
  return String(href || "").replace(/\/+$/, "");
}

function joinCollectionPath(p) {
  return normalizeCollectionHref(p);
}

function readAppVersion() {
  try {
    return require("../../../../package.json").version;
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------------------
// Long-running scheduler (used by the serve process).
// ---------------------------------------------------------------------------

function createWebdavScheduler({ trackerDir, loadPassword, getConfig, machineIdProvider, fetchImpl }) {
  let timer = null;
  let running = false;
  let runNowResolver = null;
  const statePath = path.join(webdavDirFor(trackerDir), "state.json");

  async function readState() {
    return readJson(statePath, { version: 1, docs: {}, imported: {}, notes: [] });
  }

  async function persistState(state) {
    await writeJsonAtomic(statePath, state);
  }

  async function cycle({ manual = false } = {}) {
    if (running) return { ok: true, skipped: "already-running" };
    running = true;
    try {
      const config = await getConfig();
      const normalized = normalizeConfig(config);
      if (!normalized) {
        const state = await readState();
        state.last_failure = { at: new Date().toISOString(), code: "INVALID_CONFIG" };
        await persistState(state);
        return { ok: false, code: "INVALID_CONFIG" };
      }
      if (!normalized.enabled && !manual) return { ok: true, skipped: "disabled" };
      const state = await readState();
      const machineId = await machineIdProvider();
      const password = await loadPassword({ username: normalized.username, trackerDir });
      const result = await runSyncCycle({
        config: normalized,
        password,
        machineId,
        trackerDir,
        state,
        fetchImpl,
      });
      await persistState(result.state || state);
      return result;
    } catch (error) {
      const state = await readState();
      const nowMs = Date.now();
      state.last_failure = {
        at: new Date(nowMs).toISOString(),
        code: error.code || "WEBDAV_ERROR",
        message: error.message,
      };
      if (error.code === "WEBDAV_UNAUTHORIZED") {
        // Auth failures pause automatic retries; manual sync still allowed.
        state.paused_auth = true;
      } else {
        state.paused_auth = false;
        state.backoff_step = Math.min((state.backoff_step || 0) + 1, BACKOFF_STEPS_MS.length);
        const waitMs = error.retryAfterMs != null && error.retryAfterMs > 0
          ? error.retryAfterMs
          : BACKOFF_STEPS_MS[state.backoff_step - 1];
        state.backoff_until_ms = nowMs + waitMs;
      }
      await persistState(state);
      return { ok: false, code: error.code || "WEBDAV_ERROR", error };
    } finally {
      running = false;
    }
  }

  function intervalMs(config) {
    return (normalizeConfig(config)?.intervalMinutes || DEFAULT_INTERVAL_MINUTES) * 60_000;
  }

  function start() {
    stop();
    let stopped = false;
    const tick = async () => {
      if (stopped) return;
      const config = await getConfig().catch(() => null);
      const state = await readState();
      const nowMs = Date.now();
      if (state.paused_auth) return schedule(config);
      if (Number(state.backoff_until_ms || 0) > nowMs) return schedule(config);
      await cycle();
      schedule(config);
    };
    const schedule = (config) => {
      if (stopped) return;
      timer = setTimeout(tick, intervalMs(config));
      timer.unref?.();
    };
    // First cycle soon after start (lets serve pick up early changes), then
    // on the configured cadence.
    timer = setTimeout(tick, 5_000);
    timer.unref?.();
    return () => {
      stopped = true;
      stop();
    };
  }

  function stop() {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
  }

  async function syncNow() {
    return cycle({ manual: true });
  }

  return { start, stop, syncNow, cycle, readState };
}

module.exports = {
  createWebdavScheduler,
  runSyncCycle,
  normalizeConfig,
  webdavDirFor,
  DEFAULT_INTERVAL_MINUTES,
};
