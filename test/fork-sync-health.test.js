"use strict";
// Personal fork: the local sync endpoint acknowledges immediately and the
// worker it starts runs on its own. Until 2026-12-27 nothing recorded what
// became of that worker, so one that crashed before scanning (a stale
// NODE_OPTIONS preload pointing at a deleted /tmp file) stopped collection for
// 19 hours behind a healthy-looking UI. These tests pin the record and the
// stable notice codes derived from it. Child-process text stays in the local
// marker for `tokentracker status` / `diagnostics`; the dashboard and the
// native app only ever receive the codes.
const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

const repoRoot = path.join(__dirname, "..");
const health = require("../src/lib/fork-sync-health");

const MARKER = "sync.skip.json";

function tempTrackerDir(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tokentracker-test-sync-health-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function markerPath(dir) {
  return path.join(dir, MARKER);
}

function readMarker(dir) {
  return JSON.parse(fs.readFileSync(markerPath(dir), "utf8"));
}

// Polling helper: the marker may not exist yet.
function markerReason(dir) {
  return fs.existsSync(markerPath(dir)) ? readMarker(dir).reason : null;
}

// What runSyncCommand rejects with: the child's exit code and output are
// attached to the error.
function workerCrash(stderr, extra = {}) {
  return Object.assign(new Error(stderr), { code: 1, signal: null, stdout: "", stderr, ...extra });
}

const PRELOAD_CRASH = [
  "node:internal/modules/cjs/loader:1089",
  "  throw err;",
  "  ^",
  "",
  "Error: Cannot find module '/tmp/tt-release-1522/tools/deny-doubao-keychain.cjs'",
  "Require stack:",
  "- internal/preload",
  "    at Function._resolveFilename (node:internal/modules/cjs/loader:1383:15)",
  "  code: 'MODULE_NOT_FOUND',",
  "}",
  "Node.js v22.22.2",
].join("\n");

test("a worker that failed to run is recorded where status and diagnostics already look", async (t) => {
  const trackerDir = tempTrackerDir(t);
  const at = new Date("2026-12-27T00:12:03.000Z");

  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash(PRELOAD_CRASH)), { now: () => at });

  const marker = readMarker(trackerDir);
  assert.equal(marker.reason, "worker_failed");
  assert.equal(marker.at, at.toISOString());
  assert.equal(marker.exit_code, 1);
  // The line that says what went wrong, not Node's version banner.
  assert.equal(
    marker.detail,
    "Error: Cannot find module '/tmp/tt-release-1522/tools/deny-doubao-keychain.cjs'",
  );
  // Windows has no permission bits: the user's profile ACL keeps it private.
  if (process.platform !== "win32") {
    assert.equal(fs.statSync(markerPath(trackerDir)).mode & 0o777, 0o600, "the marker holds local paths: owner-only");
  }
});

test("two workers that end at the same moment are both recorded, and no temp file is left behind", async (t) => {
  const trackerDir = tempTrackerDir(t);

  const first = health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash("Error: first\n")));
  const second = health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash("Error: second\n")));
  await Promise.all([first, second]);

  assert.equal(readMarker(trackerDir).reason, "worker_failed");
  assert.ok(["Error: first", "Error: second"].includes(readMarker(trackerDir).detail));
  assert.deepEqual(fs.readdirSync(trackerDir), [MARKER]);
});

// What Windows answers when another program has the marker open at that
// moment: a reader polling it, an antivirus scan. It lets go within a moment.
function withBusyFS(t, method, code, busyCalls) {
  const fsp = require("node:fs/promises");
  const real = fsp[method];
  let calls = 0;
  fsp[method] = async (...args) => {
    calls += 1;
    if (calls <= busyCalls) throw Object.assign(new Error(`${method} is busy`), { code });
    return real(...args);
  };
  t.after(() => {
    fsp[method] = real;
  });
  return () => calls;
}

test("a marker another program holds for a moment does not cost the record", async (t) => {
  const trackerDir = tempTrackerDir(t);
  const options = { busyAttempts: 4, busyDelayMs: 1 };
  const renames = withBusyFS(t, "rename", "EPERM", 2);

  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash("Error: held\n")), options);
  assert.equal(readMarker(trackerDir).detail, "Error: held");
  assert.equal(renames(), 3, "two refusals, then the rename goes through");
  assert.deepEqual(fs.readdirSync(trackerDir), [MARKER], "the refused temp file is not left behind either way");

  // A scan that ran while the same thing happens to the delete.
  const unlinks = withBusyFS(t, "unlink", "EBUSY", 2);
  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromResult({ code: 0 }), options);
  assert.equal(fs.existsSync(markerPath(trackerDir)), false);
  assert.equal(unlinks(), 3);
});

test("a marker that stays held is given up on loudly, not silently", async (t) => {
  const trackerDir = tempTrackerDir(t);
  const options = { busyAttempts: 3, busyDelayMs: 1 };
  const renames = withBusyFS(t, "rename", "EACCES", Number.POSITIVE_INFINITY);

  await assert.rejects(
    health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash("Error: held\n")), options),
    { code: "EACCES" },
  );
  assert.equal(renames(), 3, "bounded: the attempts the caller asked for");
  assert.deepEqual(fs.readdirSync(trackerDir), [], "no half-written record, no temp file");

  // Anything else is not retried: a directory that is gone stays gone.
  const removed = tempTrackerDir(t);
  fs.rmSync(removed, { recursive: true });
  await assert.rejects(
    health.recordLocalSyncOutcome(removed, health.outcomeFromError(workerCrash("Error: x\n")), options),
    { code: "ENOENT" },
  );
  assert.equal(fs.existsSync(removed), false, "a vanished tracker directory is not recreated");
});

test("a worker that could not be spawned and one killed by a signal are failures too", async (t) => {
  const trackerDir = tempTrackerDir(t);

  await health.recordLocalSyncOutcome(
    trackerDir,
    health.outcomeFromError(Object.assign(new Error("spawn node ENOENT"), { code: "ENOENT" })),
  );
  assert.equal(readMarker(trackerDir).reason, "worker_failed");
  assert.equal(readMarker(trackerDir).detail, "sync worker could not start (ENOENT)");
  assert.equal(readMarker(trackerDir).exit_code, null);

  await health.recordLocalSyncOutcome(
    trackerDir,
    health.outcomeFromError(Object.assign(new Error(""), { code: null, signal: "SIGKILL", stderr: "" })),
  );
  assert.equal(readMarker(trackerDir).signal, "SIGKILL");
  assert.equal(readMarker(trackerDir).detail, "sync worker was killed (SIGKILL)");
});

test("a clean worker clears the record; a lock skip leaves the worker's own marker alone", async (t) => {
  const trackerDir = tempTrackerDir(t);
  fs.writeFileSync(markerPath(trackerDir), JSON.stringify({ reason: "lock_busy", detail: "held by pid 1 (running)", at: "x" }));

  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromResult({ code: 0, sync_skipped: true, stderr: "Sync skipped: lock_busy — sync lock held by pid 1 (running)\n" }));
  assert.equal(readMarker(trackerDir).reason, "lock_busy", "an ordinary lock contention is not a failure and keeps its own record");

  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromResult({ code: 0, stdout: "", stderr: "" }));
  assert.equal(fs.existsSync(markerPath(trackerDir)), false, "a scan that ran clears whatever was recorded before it");

  await assert.doesNotReject(() =>
    health.recordLocalSyncOutcome(trackerDir, health.outcomeFromResult({ code: 0 })),
    "clearing an absent record is not an error",
  );
});

test("only a total failure becomes a notice code; lock contention and foreign markers do not", () => {
  assert.deepEqual(health.warningCodesFor({ reason: "worker_failed" }), ["local_sync_failed"]);
  assert.deepEqual(health.warningCodesFor({ reason: "lock_debris" }), ["local_sync_skipped"]);
  assert.deepEqual(health.warningCodesFor({ reason: "lock_busy" }), []);
  assert.deepEqual(health.warningCodesFor({ reason: "something_else" }), []);
  assert.deepEqual(health.warningCodesFor(null), []);
  assert.deepEqual(health.warningCodesFor("worker_failed"), []);
  for (const code of health.WARNING_CODES) assert.ok(health.warningCodesFor({ reason: code }).length === 0);
});

test("the response side reads the record without ever throwing", async (t) => {
  const trackerDir = tempTrackerDir(t);

  assert.deepEqual(await health.readLocalSyncHealth(trackerDir), { codes: [], marker: null });

  fs.writeFileSync(markerPath(trackerDir), "{ not json");
  assert.deepEqual(await health.readLocalSyncHealth(trackerDir), { codes: [], marker: null });

  fs.writeFileSync(markerPath(trackerDir), JSON.stringify({ reason: "worker_failed", detail: "Error: x", at: "2026-12-27T00:12:03.000Z" }));
  const failing = await health.readLocalSyncHealth(trackerDir);
  assert.deepEqual(failing.codes, ["local_sync_failed"]);
  assert.equal(failing.marker.at, "2026-12-27T00:12:03.000Z");
});

test("a request that finds a failure waits only until the new worker takes over", async (t) => {
  const trackerDir = tempTrackerDir(t);
  const failed = await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash(PRELOAD_CRASH)));
  const before = await health.readLocalSyncHealth(trackerDir);
  assert.equal(failed, undefined);

  // Recovered: the worker that just started clears the record.
  const clearing = setTimeout(() => fs.unlinkSync(markerPath(trackerDir)), 120);
  t.after(() => clearTimeout(clearing));
  const recovered = await health.waitForLocalSyncHealthChange(trackerDir, before.marker, { timeoutMs: 3000, intervalMs: 20 });
  assert.deepEqual(recovered.codes, []);
  assert.equal(recovered.changed, true);

  // Still failing: the record is rewritten with the same outcome, which is a change.
  await health.recordLocalSyncOutcome(trackerDir, health.outcomeFromError(workerCrash(PRELOAD_CRASH)));
  const again = await health.readLocalSyncHealth(trackerDir);
  const rewriting = setTimeout(() => {
    fs.writeFileSync(markerPath(trackerDir), JSON.stringify({ reason: "worker_failed", detail: "Error: again", at: new Date(Date.now() + 1000).toISOString() }));
  }, 120);
  t.after(() => clearTimeout(rewriting));
  const stillFailing = await health.waitForLocalSyncHealthChange(trackerDir, again.marker, { timeoutMs: 3000, intervalMs: 20 });
  assert.deepEqual(stillFailing.codes, ["local_sync_failed"]);
  assert.equal(stillFailing.changed, true);

  // Nothing happens at all: the caller gets the unchanged state at the deadline.
  const stuck = await health.waitForLocalSyncHealthChange(trackerDir, stillFailing.marker, { timeoutMs: 150, intervalMs: 20 });
  assert.deepEqual(stuck.codes, ["local_sync_failed"]);
  assert.equal(stuck.changed, false);
});

test("nothing to wait for when the record does not carry a notice", async (t) => {
  const trackerDir = tempTrackerDir(t);
  fs.writeFileSync(markerPath(trackerDir), JSON.stringify({ reason: "lock_busy", detail: "held", at: "x" }));
  const before = await health.readLocalSyncHealth(trackerDir);
  assert.deepEqual(before.codes, []);
  const started = Date.now();
  const same = await health.waitForLocalSyncHealthChange(trackerDir, before.marker, { timeoutMs: 3000, intervalMs: 20 });
  assert.equal(Date.now() - started < 500, true);
  assert.equal(same.changed, false);
});

// The endpoint, driven like local-api-security.test.js drives it: the worker
// spawn is replaced, so a worker that crashes before scanning can be staged.
function loadLocalApiWithSpawn(fakeSpawn) {
  const childProcess = require("node:child_process");
  const originalSpawn = childProcess.spawn;
  childProcess.spawn = fakeSpawn;
  delete require.cache[require.resolve("../src/lib/local-api")];
  return {
    mod: require("../src/lib/local-api"),
    restore() {
      childProcess.spawn = originalSpawn;
      delete require.cache[require.resolve("../src/lib/local-api")];
    },
  };
}

function createRequest(method, body, token) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = token ? { "x-tokentracker-local-auth": token } : {};
  process.nextTick(() => {
    if (body != null) req.emit("data", Buffer.from(body));
    req.emit("end");
  });
  return req;
}

function createResponse() {
  return {
    statusCode: null,
    setHeader() {},
    writeHead(statusCode) { this.statusCode = statusCode; },
    end(chunk) { this.body = chunk ? Buffer.from(chunk) : Buffer.alloc(0); },
  };
}

async function call(handler, urlPath, body, token) {
  const res = createResponse();
  const handled = await handler(createRequest(body == null ? "GET" : "POST", body, token), res, new URL(`http://127.0.0.1${urlPath}`));
  assert.equal(handled, true);
  return { status: res.statusCode, body: res.body.length ? JSON.parse(res.body.toString("utf8")) : null };
}

// One stand-in worker per spawn. What the worker does is fixed when it is
// started; its exit arrives on a later tick, as the real worker's would.
function workerSpawn(currentAct) {
  return () => {
    const act = currentAct();
    const child = new EventEmitter();
    child.stdout = new EventEmitter();
    child.stderr = new EventEmitter();
    child.kill = () => {};
    process.nextTick(() => act(child));
    return child;
  };
}

const exitOk = (child) => child.emit("close", 0);
const crashAtPreload = (child) => {
  child.stderr.emit("data", PRELOAD_CRASH);
  child.emit("close", 1);
};
// What cmdSync does when it cannot take the lock: write its own marker, exit 0.
const skipForLock = (trackerDir, reason, detail) => (child) => {
  fs.writeFileSync(markerPath(trackerDir), JSON.stringify({ reason, detail, at: new Date().toISOString() }));
  child.stderr.emit("data", `Sync skipped: ${reason} — ${detail}\n`);
  child.emit("close", 0);
};
// What cmdSync does first when it does get the lock: clear the marker.
const takeOverAndRun = (trackerDir) => (child) => {
  fs.rmSync(markerPath(trackerDir), { force: true });
  child.emit("close", 0);
};

async function until(predicate, message) {
  for (let i = 0; i < 400; i += 1) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  assert.fail(message);
}

const BACKGROUND_SYNC = JSON.stringify({ auto: true, background: true, allLocalSources: true });

test("the endpoint answers at once, and the next answer reports a worker that never scanned", async (t) => {
  const trackerDir = tempTrackerDir(t);
  let act = exitOk;
  const { mod, restore } = loadLocalApiWithSpawn(workerSpawn(() => act));
  t.after(restore);
  const handler = mod.createLocalApiHandler({ queuePath: path.join(trackerDir, "queue.jsonl") });
  const { body: auth } = await call(handler, "/api/local-auth", null);
  const post = () => call(handler, "/functions/tokentracker-local-sync", BACKGROUND_SYNC, auth.token);

  // Healthy: the answer every client already knows, and nothing is written.
  let answer = await post();
  assert.equal(answer.status, 200);
  assert.deepEqual(answer.body, { ok: true, local_only: true });
  assert.equal(fs.existsSync(markerPath(trackerDir)), false);

  // The worker crashes before scanning. Its own request was already answered.
  act = crashAtPreload;
  answer = await post();
  assert.deepEqual(answer.body, { ok: true, local_only: true }, "the answer is never held back for the worker");
  await until(() => fs.existsSync(markerPath(trackerDir)), "the crash must be recorded");
  assert.equal(readMarker(trackerDir).reason, "worker_failed");

  // Still crashing: the failure is reported, by code only.
  answer = await post();
  assert.deepEqual(answer.body, {
    ok: true,
    local_only: true,
    sync_warnings: ["local_sync_failed"],
    warnings: ["local_sync_failed"],
  });
  assert.equal(JSON.stringify(answer.body).includes("deny-doubao-keychain"), false, "no child-process text in the answer");
  assert.equal(readMarker(trackerDir).reason, "worker_failed");

  // Recovered: the worker this request starts takes over, and this very
  // answer stops reporting the failure instead of waiting for the next trigger.
  act = takeOverAndRun(trackerDir);
  const startedAt = Date.now();
  answer = await post();
  assert.ok(Date.now() - startedAt < 1500, `recovery must not wait out the whole grace period (${Date.now() - startedAt} ms)`);
  assert.deepEqual(answer.body, { ok: true, local_only: true });
  assert.equal(fs.existsSync(markerPath(trackerDir)), false);
});

test("a lock the worker could not reclaim is reported; ordinary lock contention is not", async (t) => {
  const trackerDir = tempTrackerDir(t);
  let act = exitOk;
  const { mod, restore } = loadLocalApiWithSpawn(workerSpawn(() => act));
  t.after(restore);
  const handler = mod.createLocalApiHandler({ queuePath: path.join(trackerDir, "queue.jsonl") });
  const { body: auth } = await call(handler, "/api/local-auth", null);
  const post = () => call(handler, "/functions/tokentracker-local-sync", BACKGROUND_SYNC, auth.token);

  act = skipForLock(trackerDir, "lock_debris", "sync lock has no owner record");
  assert.deepEqual((await post()).body, { ok: true, local_only: true });
  await until(() => markerReason(trackerDir) === "lock_debris", "the worker's own marker stays");
  assert.deepEqual((await post()).body, {
    ok: true,
    local_only: true,
    sync_warnings: ["local_sync_skipped"],
    warnings: ["local_sync_skipped"],
  });

  act = skipForLock(trackerDir, "lock_busy", "sync lock held by pid 1 (running)");
  // The request that starts this worker already sees the record it replaces.
  assert.deepEqual((await post()).body, { ok: true, local_only: true });
  await until(() => markerReason(trackerDir) === "lock_busy", "the worker's own marker stays");
  assert.deepEqual((await post()).body, { ok: true, local_only: true }, "another sync holding the lock is not a failure");

  act = exitOk;
  assert.deepEqual((await post()).body, { ok: true, local_only: true });
  await until(() => !fs.existsSync(markerPath(trackerDir)), "a scan that ran clears the record");
});

test("the surfaces that show notices know the new codes", () => {
  const read = (relPath) => fs.readFileSync(path.join(repoRoot, relPath), "utf8");
  const refresh = read("dashboard/src/lib/dashboard-refresh.ts");
  const page = read("dashboard/src/pages/DashboardPage.jsx");
  const view = read("TokenTrackerBar/TokenTrackerBar/Views/DashboardView.swift");

  for (const code of health.WARNING_CODES) {
    assert.ok(refresh.includes(`"${code}"`), `dashboard-refresh.ts must keep ${code}`);
    assert.ok(page.includes(`syncWarnings.includes("${code}")`), `DashboardPage.jsx must render ${code}`);
    assert.ok(page.includes(`copy("dashboard.sync.${code}")`), `DashboardPage.jsx must use registered copy for ${code}`);
    assert.ok(view.includes(`syncWarnings.contains("${code}")`), `the native popover must render ${code}`);
  }
  assert.match(refresh, /Never show child-process diagnostics/);
  assert.match(view, /Strings\.localSyncFailed/);
  assert.match(view, /Strings\.localSyncSkipped/);
});
