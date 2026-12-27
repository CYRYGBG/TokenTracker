"use strict";

// Personal fork: the local sync endpoint starts a `tracker sync` worker and
// answers at once, so nothing waited for that worker or remembered how it
// ended. On 2026-12-27 a worker that crashed before scanning (a stale
// NODE_OPTIONS preload pointing at a file deleted from /tmp) stopped all
// collection for 19 hours while the app looked healthy.
//
// This module is the one place that records the worker's outcome and turns it
// into notice codes:
//   - the record goes to sync.skip.json, the marker `cmdSync` already leaves
//     when it cannot take the lock. `tokentracker status` / `diagnostics` print
//     it, and the next sync that gets the lock deletes it;
//   - the dashboard and the native app only ever receive the stable codes
//     (`sync_warnings` / `warnings`). Child-process text can hold account
//     details or absolute paths and stays in the local marker, which is the
//     contract dashboard/src/lib/dashboard-refresh.ts already documents.

const crypto = require("node:crypto");
const fs = require("node:fs/promises");
const path = require("node:path");

const MARKER_FILENAME = "sync.skip.json";
const WORKER_FAILED_REASON = "worker_failed";
const DETAIL_MAX_CHARS = 300;
const DEFAULT_CHANGE_TIMEOUT_MS = 2500;
const DEFAULT_CHANGE_INTERVAL_MS = 100;
const DEFAULT_BUSY_ATTEMPTS = 5;
const DEFAULT_BUSY_DELAY_MS = 50;
// What Windows answers while another program has the file open at that moment
// (a reader polling the marker, an antivirus scan). It lets go within a moment;
// losing the record to that is what this module exists to prevent.
const BUSY_ERROR_CODES = new Set(["EPERM", "EACCES", "EBUSY"]);

const WARNING_CODES = Object.freeze(["local_sync_failed", "local_sync_skipped"]);

function markerPathFor(trackerDir) {
  return path.join(trackerDir, MARKER_FILENAME);
}

function isMarkerObject(value) {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

// The one line of a crash that says what went wrong. Node's uncaught-error
// output ends with a version banner, so "the last line" is the wrong pick.
function failureDetail(error) {
  const signal = typeof error?.signal === "string" ? error.signal : null;
  if (signal) return `sync worker was killed (${signal})`;
  const lines = String(error?.stderr || "")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  const headline = lines.find((line) => /^[A-Za-z.]*Error\b[^\n]*:\s*\S/.test(line));
  if (headline) return headline.slice(0, DETAIL_MAX_CHARS);
  const exitCode = Number.isInteger(error?.code) ? error.code : null;
  if (exitCode === null) {
    return `sync worker could not start (${error?.code || error?.message || "unknown error"})`;
  }
  const lastUseful = [...lines].reverse().find((line) => !/^Node\.js v/.test(line));
  return (lastUseful || `sync worker exited with code ${exitCode}`).slice(0, DETAIL_MAX_CHARS);
}

// `runSyncCommand` rejects with the child's exit code and output on the error.
function outcomeFromError(error) {
  return {
    failed: true,
    detail: failureDetail(error),
    exitCode: Number.isInteger(error?.code) ? error.code : null,
    signal: typeof error?.signal === "string" ? error.signal : null,
  };
}

// It resolves for exit code 0, including the lock skip it flags itself.
function outcomeFromResult(result) {
  if (!result?.sync_skipped) return { ok: true };
  const debris = /Sync skipped: lock_debris\b/.test(String(result.stderr || ""));
  // An ordinary lock contention is not a failure. A lock that could not be
  // reclaimed from a dead owner blocks every later scan, so that one is.
  return { skipped: debris ? "lock_debris" : "lock_busy" };
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function retryWhileHeld(operation, { busyAttempts = DEFAULT_BUSY_ATTEMPTS, busyDelayMs = DEFAULT_BUSY_DELAY_MS } = {}) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      return await operation();
    } catch (error) {
      if (attempt >= busyAttempts || !BUSY_ERROR_CODES.has(error?.code)) throw error;
      await sleep(busyDelayMs);
    }
  }
}

// Owner-only and atomic: the detail can name local paths, and a reader must
// never see a half-written marker. The temp name carries a UUID: two workers
// can end within the same moment, and one write must not take the other's
// temp file away.
async function writeMarker(file, marker, options) {
  const temp = `${file}.${process.pid}.${crypto.randomUUID()}.tmp`;
  try {
    await fs.writeFile(temp, `${JSON.stringify(marker)}\n`, { encoding: "utf8", mode: 0o600 });
    await retryWhileHeld(() => fs.rename(temp, file), options);
  } catch (error) {
    await fs.unlink(temp).catch(() => {});
    throw error;
  }
}

// A finished worker. A failed one is recorded; a clean one clears whatever was
// recorded before it; a lock skip keeps the marker the worker wrote itself.
async function recordLocalSyncOutcome(trackerDir, outcome, { now = () => new Date(), ...busy } = {}) {
  if (typeof trackerDir !== "string" || !trackerDir) return;
  const file = markerPathFor(trackerDir);
  if (outcome?.failed) {
    await writeMarker(file, {
      reason: WORKER_FAILED_REASON,
      detail: outcome.detail,
      at: now().toISOString(),
      exit_code: Number.isInteger(outcome.exitCode) ? outcome.exitCode : null,
      signal: outcome.signal || null,
    }, busy);
    return;
  }
  if (outcome?.skipped) return;
  await retryWhileHeld(() => fs.unlink(file).catch((error) => {
    if (error?.code !== "ENOENT") throw error;
  }), busy);
}

function warningCodesFor(marker) {
  if (!isMarkerObject(marker)) return [];
  if (marker.reason === WORKER_FAILED_REASON) return ["local_sync_failed"];
  if (marker.reason === "lock_debris") return ["local_sync_skipped"];
  return [];
}

// Never throws: an unreadable marker means "nothing to report".
async function readLocalSyncHealth(trackerDir) {
  let marker = null;
  try {
    const parsed = JSON.parse(await fs.readFile(markerPathFor(trackerDir), "utf8"));
    if (isMarkerObject(parsed)) marker = parsed;
  } catch {
    marker = null;
  }
  return { codes: warningCodesFor(marker), marker };
}

// Called right after a worker was started, when the previous one had left a
// notice behind. A worker that gets going clears or rewrites the marker within
// a moment, so waiting for that lets the answer describe the scan this request
// started: a recovered sync drops the notice now instead of on the next
// trigger. Nothing to wait for when the record carries no notice.
async function waitForLocalSyncHealthChange(
  trackerDir,
  snapshot,
  { timeoutMs = DEFAULT_CHANGE_TIMEOUT_MS, intervalMs = DEFAULT_CHANGE_INTERVAL_MS } = {},
) {
  const current = async () => readLocalSyncHealth(trackerDir);
  const differs = (state) => !state.marker
    || !isMarkerObject(snapshot)
    || state.marker.reason !== snapshot.reason
    || state.marker.at !== snapshot.at;
  if (!warningCodesFor(snapshot).length) {
    const state = await current();
    return { ...state, changed: differs(state) };
  }
  const startedAt = Date.now();
  for (;;) {
    const state = await current();
    if (differs(state)) return { ...state, changed: true };
    const remaining = timeoutMs - (Date.now() - startedAt);
    if (remaining <= 0) return { ...state, changed: false };
    await sleep(Math.max(1, Math.min(intervalMs, remaining)));
  }
}

module.exports = {
  MARKER_FILENAME,
  WARNING_CODES,
  warningCodesFor,
  outcomeFromError,
  outcomeFromResult,
  recordLocalSyncOutcome,
  readLocalSyncHealth,
  waitForLocalSyncHealthChange,
};
