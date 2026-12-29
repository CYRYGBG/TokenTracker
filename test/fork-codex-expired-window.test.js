"use strict";

// personal-v1.5.25 — a quota window that expired while live reads fail must be
// reported, not silently dropped.
//
// The Codex 5h window outlives its own reset long before the weekly one does.
// While the live read kept failing (see fork-proxy-follow.test.js), the server
// served the previous day's cache: the weekly bar survived and the 5h row simply
// vanished, which read as "the plan has no 5h quota" / "the app lost it". The
// cached percentage itself must still not be served — the window rolled over,
// so the old number would be a fabrication.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

const { createLimitsCache } = require("../src/lib/limits-cache");
const { USAGE_LIMITS_PROVIDER_IDS, getUsageLimits, resetUsageLimitsCache } = require("./helpers/usage-limits");

const HOUR_MS = 60 * 60 * 1000;

// Unsigned JWT carrying the plan claim the Codex CLI's token carries; the row's
// plan label is read from here, not from the usage response.
function fakeCodexJwt(planType) {
  const encode = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  return `${encode({ alg: "none", typ: "JWT" })}.${encode({
    "https://api.openai.com/auth": { chatgpt_plan_type: planType },
  })}.`;
}

function tmpHome(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function codexCache(home, extra = {}) {
  return createLimitsCache({
    file: "codex-usage-limits-cache.json",
    key: "codex",
    identityField: "account_key",
    identityRequired: true,
    windowKeys: ["primary_window", "secondary_window"],
    resetTimeMode: "unix-seconds",
    ...extra,
  });
}

const sessionWindow = (resetAtSec, usedPercent = 50) => ({
  used_percent: usedPercent, limit_window_seconds: 18000, reset_at: resetAtSec,
});
const weeklyWindow = (resetAtSec, usedPercent = 16) => ({
  used_percent: usedPercent, limit_window_seconds: 604800, reset_at: resetAtSec,
});

test("a cache read names the windows it dropped as expired, and only when asked", (t) => {
  const home = tmpHome("tt-codex-expired-cache-");
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const t0 = Date.now();
  const identity = "account-fixture";
  const windows = {
    primary_window: sessionWindow(Math.floor((t0 + 10 * 60 * 1000) / 1000)),
    secondary_window: weeklyWindow(Math.floor((t0 + 3 * 24 * HOUR_MS) / 1000)),
  };

  const plain = codexCache(home);
  const reporting = codexCache(home, { reportExpiredWindows: true });
  reporting.write({ configured: true, account_key: identity, ...windows }, { home, nowMs: t0, identity });

  const fresh = reporting.read({ home, nowMs: t0 + 60_000, identity });
  assert.equal(fresh.stale, true, "a disk-cache read is stale by definition");
  assert.equal(fresh.primary_window.used_percent, 50);
  assert.equal(Object.hasOwn(fresh, "expired_windows"), false, "nothing dropped → no field at all");

  const later = t0 + 2 * HOUR_MS;
  const expired = reporting.read({ home, nowMs: later, identity });
  assert.equal(expired.primary_window, null, "the rolled-over percentage is never served");
  assert.deepEqual(expired.expired_windows, ["primary_window"]);
  assert.equal(expired.secondary_window.used_percent, 16, "the weekly window survives");

  // Providers that did not opt in keep their exact previous payload shape.
  const untouched = plain.read({ home, nowMs: later, identity });
  assert.equal(untouched.primary_window, null);
  assert.equal(Object.hasOwn(untouched, "expired_windows"), false);

  // The field is derived on read, never persisted.
  const onDisk = JSON.parse(fs.readFileSync(reporting.path({ home }), "utf8"));
  assert.equal(Object.hasOwn(onDisk.codex, "expired_windows"), false);
  assert.equal(onDisk.codex.primary_window.used_percent, 50);
});

test("a Codex row served from an old cache after a failed live read says which window expired, and clears it once live reads recover", async (t) => {
  const home = tmpHome("tt-codex-expired-round-");
  t.after(() => {
    resetUsageLimitsCache({ invalidateInFlight: true });
    fs.rmSync(home, { recursive: true, force: true });
  });
  const dir = path.join(home, ".codex");
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, "auth.json"), JSON.stringify({
    tokens: { access_token: fakeCodexJwt("plus"), account_id: "account-fixture" },
  }));
  resetUsageLimitsCache({ invalidateInFlight: true });

  const t0 = Date.now();
  const liveBody = (sessionUsed) => ({
    plan_type: "plus",
    rate_limit: {
      primary_window: sessionWindow(Math.floor((t0 + 600 * 1000) / 1000), sessionUsed),
      secondary_window: weeklyWindow(Math.floor((t0 + 3 * 24 * HOUR_MS) / 1000)),
    },
  });
  const okFetch = (sessionUsed) => async (url) => {
    if (url.endsWith("/wham/usage")) return { status: 200, json: async () => liveBody(sessionUsed) };
    return { status: 404, json: async () => ({}) };
  };
  // What a direct connection to chatgpt.com looks like on the incident network.
  const resetFetch = async () => {
    throw Object.assign(new TypeError("fetch failed"), {
      cause: Object.assign(new Error("read ECONNRESET"), { code: "ECONNRESET" }),
    });
  };
  const poll = (fetchImpl, nowMs) => getUsageLimits({
    home,
    env: {},
    platform: "linux",
    hiddenProviders: USAGE_LIMITS_PROVIDER_IDS.filter((id) => id !== "codex"),
    fetchImpl,
    nowMs,
  }).then((result) => result.codex);

  const live = await poll(okFetch(50), t0);
  assert.equal(live.stale, false);
  assert.equal(live.plan_type, "plus");
  assert.equal(live.plan_label, "Plus");
  assert.equal(live.primary_window.used_percent, 50);
  assert.equal(live.secondary_window.used_percent, 16);
  assert.equal(Object.hasOwn(live, "expired_windows"), false);

  // Two hours later the 5h window has rolled over and the live read is failing.
  // (The aggregate has a two-minute in-memory cache keyed on the wall clock, so
  // each simulated instant starts a fresh round, as minutes of polling would.)
  resetUsageLimitsCache({ invalidateInFlight: true });
  const during = await poll(resetFetch, t0 + 2 * HOUR_MS);
  assert.equal(during.configured, true);
  assert.equal(during.error, null, "a stale read is not an error row — the weekly bar is still true");
  assert.equal(during.stale, true);
  assert.equal(during.primary_window, null, "never the rolled-over percentage");
  assert.deepEqual(during.expired_windows, ["primary_window"], "…but the panel is told the 5h window exists");
  assert.equal(during.secondary_window.used_percent, 16);
  assert.equal(during.plan_type, "plus", "plan identity rides on the cache");
  assert.equal(during.plan_label, "Plus");

  // Still failing right after the weekly window's own reset would be too late to
  // matter (the 7-day cache age gate refuses the row first); a recovered live
  // read replaces the whole row and takes the marker with it.
  resetUsageLimitsCache({ invalidateInFlight: true });
  const recovered = await poll(okFetch(7), t0 + 2 * HOUR_MS + 60_000);
  assert.equal(recovered.stale, false);
  assert.equal(recovered.primary_window.used_percent, 7, "the fresh 5h reading is back");
  assert.equal(Object.hasOwn(recovered, "expired_windows"), false);
});
