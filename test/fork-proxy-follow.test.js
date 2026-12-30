"use strict";

// personal-v1.5.25 — the serve process must keep following the system proxy.
//
// Incident (2026-12-28): the app started at 12:47, while its proxy app was still
// launching (core not up until 12:57), so bin/tracker.js found no system proxy
// and the process connected direct. The user switched the proxy app from TUN to
// system-proxy mode at 17:10; every other program picked that up, this process
// did not. chatgpt.com is reset direct on that network, so the Codex quota read
// failed every round for 18 hours, the panel served the previous day's cache,
// and the 5h window — expired — vanished from the panel.
//
// These tests pin the repair: a process that already owns its dispatcher re-reads
// the system proxy before each quota round and each WebDAV cycle, and swaps the
// dispatcher when it no longer matches.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

const proxyEnv = require("../src/lib/proxy-env");
const { createWebdavScheduler } = require("../src/lib/webdav/scheduler");
const { createWebDavTestServer } = require("./helpers/webdav-server");
const { USAGE_LIMITS_PROVIDER_IDS, getUsageLimits, resetUsageLimitsCache } = require("./helpers/usage-limits");

const PROXY_ON = "  HTTPSEnable : 1\n  HTTPSProxy : 127.0.0.1\n  HTTPSPort : 7897\n";
const PROXY_OFF = "  HTTPSEnable : 0\n";
const URL_7897 = "http://127.0.0.1:7897";

// Stands in for `scutil --proxy`; reassign `.text` to change what the system advertises.
function scutilReader(text) {
  const calls = [];
  const runner = (command, args) => {
    calls.push([command, ...args]);
    return { status: 0, stdout: runner.text };
  };
  runner.text = text;
  runner.calls = calls;
  return runner;
}

// Recording stand-ins for undici's globals: same constructor contract, no sockets.
function recordingParts() {
  class FakeProxyAgent {
    constructor(url) { this.proxyUrl = String(url); }
    dispatch() { return true; }
    close() { return Promise.resolve(); }
  }
  class FakeAgent {
    constructor() { this.proxyUrl = null; }
    dispatch() { return true; }
    close() { return Promise.resolve(); }
  }
  const installed = [];
  return {
    installed,
    ProxyAgent: FakeProxyAgent,
    Agent: FakeAgent,
    setGlobalDispatcher(dispatcher) { installed.push(dispatcher); },
  };
}

const lastProxyUrl = (parts) => parts.installed.at(-1)?.proxyUrl;

test("syncProxyDispatcher is a no-op in a process that never applied a proxy", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_ON);
  const result = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.deepEqual(result, { checked: false, changed: false });
  assert.equal(scutil.calls.length, 0, "no `scutil` child before the process owns its dispatcher");
  assert.equal(parts.installed.length, 0, "the global dispatcher is never swapped under library code");
});

test("a process that started before the proxy existed picks the proxy up on the next sync", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_OFF);
  const startup = proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(startup, null);
  assert.equal(proxyEnv.getAppliedProxyUrl(), null);
  assert.equal(parts.installed.length, 0, "startup with no proxy leaves Node's direct dispatcher alone");

  scutil.text = PROXY_ON;
  const result = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(result.checked, true);
  assert.equal(result.changed, true);
  assert.equal(result.from, null);
  assert.equal(result.to, URL_7897);
  assert.equal(result.source, "system");
  assert.equal(parts.installed.length, 1);
  assert.equal(lastProxyUrl(parts), URL_7897);
  assert.equal(proxyEnv.getAppliedProxyUrl(), URL_7897);
});

test("an unchanged proxy is left alone, and a changed port swaps the dispatcher", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_ON);
  proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(parts.installed.length, 1);

  const same = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.deepEqual(same, { checked: true, changed: false, source: "system", proxyUrl: URL_7897 });
  assert.equal(parts.installed.length, 1, "no swap while the proxy is the same");

  scutil.text = PROXY_ON.replace("7897", "7899");
  const moved = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(moved.changed, true);
  assert.equal(moved.from, URL_7897);
  assert.equal(moved.to, "http://127.0.0.1:7899");
  assert.equal(parts.installed.length, 2);
  assert.equal(lastProxyUrl(parts), "http://127.0.0.1:7899");
});

test("turning the system proxy off returns the process to a direct connection", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_ON);
  proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  scutil.text = PROXY_OFF;
  const result = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(result.changed, true);
  assert.equal(result.from, URL_7897);
  assert.equal(result.to, null);
  assert.equal(parts.installed.length, 2);
  assert.equal(lastProxyUrl(parts), null, "the proxy dispatcher is replaced by a direct agent");
  assert.equal(proxyEnv.getAppliedProxyUrl(), null);

  const again = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(again.changed, false, "still direct: nothing to swap");
});

test("every sync asks the system again instead of trusting the settings page's short probe cache", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_OFF);
  proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  const probesAtStart = scutil.calls.length;

  proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  // A cached negative reading would hide a proxy that appears right after the
  // process started — exactly the login-order race that caused this.
  assert.equal(scutil.calls.length, probesAtStart + 2);
  assert.equal(proxyEnv.getAppliedProxyUrl(), null);

  // Same in the other direction, with no time for the cache to expire: the
  // proxy is switched off (or moves port) between two rounds milliseconds apart.
  scutil.text = PROXY_ON;
  const pickedUp = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.equal(pickedUp.changed, true);
  scutil.text = PROXY_ON.replace("7897", "7899");
  const moved = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.deepEqual([moved.changed, moved.from, moved.to], [true, URL_7897, "http://127.0.0.1:7899"]);
  scutil.text = PROXY_OFF;
  const dropped = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, ...parts });
  assert.deepEqual([dropped.changed, dropped.from, dropped.to], [true, "http://127.0.0.1:7899", null]);
  assert.equal(scutil.calls.length, probesAtStart + 5);
});

test("sync never overrides a manual proxy or proxy mode off with the system proxy", () => {
  proxyEnv.resetProxyApplyStateForTests();
  const parts = recordingParts();
  const scutil = scutilReader(PROXY_ON);
  const manual = { mode: "manual", protocol: "http", host: "10.0.0.9", port: 8118 };

  const applied = proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, proxyConfig: manual, ...parts });
  assert.equal(applied.ok, true);
  assert.equal(lastProxyUrl(parts), "http://10.0.0.9:8118");
  const manualSync = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, proxyConfig: manual, ...parts });
  assert.deepEqual(manualSync, { checked: false, changed: false, source: "manual" });
  assert.equal(proxyEnv.getAppliedProxyUrl(), "http://10.0.0.9:8118");

  const off = proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner: scutil, proxyConfig: { mode: "off" }, ...parts });
  assert.equal(off, null);
  const offSync = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner: scutil, proxyConfig: { mode: "off" }, ...parts });
  assert.deepEqual(offSync, { checked: false, changed: false, source: "off" });
  assert.equal(proxyEnv.getAppliedProxyUrl(), null);

  // Proxy env vars are fixed for the life of the process; they are not re-read.
  const envSync = proxyEnv.syncProxyDispatcher({
    env: { HTTPS_PROXY: "http://10.0.0.10:8118" },
    platform: "darwin",
    commandRunner: scutil,
    ...parts,
  });
  assert.deepEqual(envSync, { checked: false, changed: false, source: "env" });
});

function listen(server) {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => resolve(server.address().port));
  });
}

function close(server) {
  return new Promise((resolve) => {
    server.closeAllConnections?.();
    server.close(() => resolve());
  });
}

test("the real global fetch follows the system proxy after a direct start, and goes direct again when it is off", async (t) => {
  const undici = require("undici");
  const seen = { proxy: [], direct: [] };
  const target = http.createServer((req, res) => {
    seen.direct.push(req.url);
    res.end(`direct:${req.url}`);
  });
  // A plain forward proxy for http:// origins: undici's ProxyAgent sends the
  // absolute request-target, so no DNS or CONNECT is needed to tell the paths apart.
  const proxy = http.createServer((req, res) => {
    seen.proxy.push(req.url);
    res.end("via-proxy");
  });
  const [targetPort, proxyPort] = await Promise.all([listen(target), listen(proxy)]);
  t.after(async () => {
    proxyEnv.resetProxyApplyStateForTests();
    undici.setGlobalDispatcher(new undici.Agent());
    await Promise.all([close(proxy), close(target)]);
  });

  let systemProxyAdvertised = false;
  const commandRunner = () => ({
    status: 0,
    stdout: systemProxyAdvertised ? PROXY_ON.replace("7897", String(proxyPort)) : PROXY_OFF,
  });
  const parts = {
    setGlobalDispatcher: undici.setGlobalDispatcher,
    ProxyAgent: undici.ProxyAgent,
    Agent: undici.Agent,
  };
  const read = async (url) => {
    const res = await fetch(url, { signal: AbortSignal.timeout(5000) });
    return res.text();
  };

  proxyEnv.resetProxyApplyStateForTests();
  proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "darwin", commandRunner, ...parts });
  assert.equal(proxyEnv.getAppliedProxyUrl(), null);
  assert.equal(await read(`http://127.0.0.1:${targetPort}/before`), "direct:/before");
  assert.deepEqual(seen.proxy, [], "a direct start sends nothing through the proxy");

  // The proxy app comes up after us (login-order race) or is switched on later.
  systemProxyAdvertised = true;
  const pickedUp = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner, ...parts });
  assert.equal(pickedUp.changed, true);
  assert.equal(pickedUp.to, `http://127.0.0.1:${proxyPort}`);
  // `.invalid` cannot resolve: only a request that goes through the proxy answers.
  assert.equal(await read("http://tt-proxy-follow.invalid/hello"), "via-proxy");
  assert.deepEqual(seen.proxy, ["http://tt-proxy-follow.invalid/hello"]);

  // Proxy switched off again (TUN ↔ system-proxy): back to a direct connection.
  systemProxyAdvertised = false;
  const dropped = proxyEnv.syncProxyDispatcher({ env: {}, platform: "darwin", commandRunner, ...parts });
  assert.equal(dropped.changed, true);
  assert.equal(dropped.to, null);
  assert.equal(await read(`http://127.0.0.1:${targetPort}/after`), "direct:/after");
  assert.equal(seen.proxy.length, 1, "nothing else goes through the proxy once it is off");
});

test("each uncached quota round syncs the outbound proxy first; cached rounds do not, and a sync failure never fails the round", async (t) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "tt-proxy-round-"));
  t.after(() => {
    resetUsageLimitsCache({ invalidateInFlight: true });
    fs.rmSync(home, { recursive: true, force: true });
  });
  resetUsageLimitsCache({ invalidateInFlight: true });
  const calls = [];
  const round = (proxySync) => ({
    home,
    trackerDir: home,
    env: {},
    platform: "linux",
    hiddenProviders: USAGE_LIMITS_PROVIDER_IDS,
    proxySync,
    fetchImpl: async () => ({ status: 500 }),
  });

  const first = await getUsageLimits(round(async (input) => {
    calls.push(input);
    return { checked: false, changed: false };
  }));
  assert.equal(calls.length, 1, "one sync per uncached round");
  assert.equal(calls[0].proxyConfig, undefined, "no saved proxy preference → the tracker dir's own (empty) config");
  assert.ok(first && typeof first === "object");

  await getUsageLimits(round(async (input) => { calls.push(input); return { checked: false, changed: false }; }));
  assert.equal(calls.length, 1, "a round served from the two-minute cache does no proxy work");

  resetUsageLimitsCache({ invalidateInFlight: true });
  const afterFailure = await getUsageLimits(round(() => {
    throw new Error("scutil exploded");
  }));
  assert.ok(afterFailure && typeof afterFailure === "object", "a failing sync is swallowed");
  assert.equal(afterFailure.codex.configured, false);
});

test("concurrent callers share one round: one proxy sync, one fetch round (#1200 atomicity)", async (t) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "tt-proxy-concurrent-"));
  t.after(() => {
    resetUsageLimitsCache({ invalidateInFlight: true });
    fs.rmSync(home, { recursive: true, force: true });
  });
  const dir = path.join(home, ".codex");
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, "auth.json"), JSON.stringify({
    tokens: { access_token: "fixture", account_id: "account-fixture" },
  }));
  resetUsageLimitsCache({ invalidateInFlight: true });
  const syncCalls = [];
  let whamFetches = 0;
  // One live provider (Codex), a deferred fetch: the two callers overlap
  // inside getUsageLimits before either reaches the fetch. The proxy step
  // between the join decision and the in-flight registration must stay
  // synchronous, or both callers fetch.
  let releaseFetch;
  const gate = new Promise((resolve) => { releaseFetch = resolve; });
  const options = () => ({
    home,
    trackerDir: home,
    env: {},
    platform: "linux",
    hiddenProviders: USAGE_LIMITS_PROVIDER_IDS.filter((id) => id !== "codex"),
    proxySync: (input) => { syncCalls.push(input); return { checked: false, changed: false }; },
    async fetchImpl(url) {
      if (url.endsWith("/wham/usage")) whamFetches += 1;
      await gate;
      return {
        status: 200,
        json: async () => ({
          plan_type: "plus",
          rate_limit: { primary_window: { used_percent: 5, limit_window_seconds: 18000, reset_at: Math.floor(Date.now() / 1000) + 3600 } },
        }),
      };
    },
  });
  const first = getUsageLimits(options());
  const second = getUsageLimits(options());
  releaseFetch();
  const [a, b] = await Promise.all([first, second]);
  assert.equal(a.codex.primary_window.used_percent, 5);
  assert.equal(b.codex.primary_window.used_percent, 5, "the joined caller gets the same round's data");
  assert.equal(syncCalls.length, 1, "the joined caller must not repeat the proxy sync");
  assert.equal(whamFetches, 1, "the joined caller must not start a second fetch round");
});

test("a WebDAV sync cycle through the global dispatcher syncs the proxy first; an injected fetch is left alone", async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tt-proxy-webdav-"));
  const dav = createWebDavTestServer();
  await dav.listen();
  const realSync = proxyEnv.syncProxyDispatcher;
  const calls = [];
  proxyEnv.syncProxyDispatcher = async (input) => {
    calls.push(input);
    return { checked: false, changed: false };
  };
  // Stand in for bin/tracker.js's startup decision: no proxy, dispatcher owned.
  const parts = recordingParts();
  proxyEnv.applyUndiciProxyIfNeeded({ env: {}, platform: "linux", ...parts });
  assert.equal(proxyEnv.isProxyDispatcherOwned(), true);
  t.after(async () => {
    proxyEnv.syncProxyDispatcher = realSync;
    proxyEnv.resetProxyApplyStateForTests();
    await dav.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const scheduler = createWebdavScheduler({
    trackerDir: dir,
    getConfig: async () => ({ url: dav.baseUrl(), username: "user", enabled: true }),
    loadPassword: async () => "app-password",
    machineIdProvider: async () => "fixture-mac",
  });
  t.after(() => scheduler.stop());
  assert.equal((await scheduler.syncNow()).ok, true);
  assert.equal(calls.length, 1, "the cycle re-reads the system proxy before its first request");
  assert.equal(calls[0].proxyConfig, undefined, "the cycle reads the proxy preference from its own tracker dir");

  // A test that injects fetchImpl does not use the global dispatcher.
  const injectedDir = fs.mkdtempSync(path.join(os.tmpdir(), "tt-proxy-webdav-injected-"));
  t.after(() => fs.rmSync(injectedDir, { recursive: true, force: true }));
  const injected = createWebdavScheduler({
    trackerDir: injectedDir,
    getConfig: async () => ({ url: dav.baseUrl(), username: "user", enabled: true }),
    loadPassword: async () => "app-password",
    machineIdProvider: async () => "fixture-mac",
    fetchImpl: async (...args) => fetch(...args),
  });
  t.after(() => injected.stop());
  assert.equal((await injected.syncNow()).ok, true);
  assert.equal(calls.length, 1, "an injected fetch never triggers the global-dispatcher sync");
});
