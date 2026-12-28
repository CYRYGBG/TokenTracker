"use strict";

// Personal fork (2026-12-27): Antigravity publishes only the Gemini quota, and
// the local IDE probe must work on the module's own request path (no injected
// requestFn).
//
// Regression for 346714f1 (2026-12-18 upstream alignment): it dropped the
// node:http / node:https imports from usage-limits.js while requestLocalJson
// still used them. Every existing test injected a requestFn, so the suite stayed
// green while every production probe threw ReferenceError and the app fell back
// to the remote summary, which carries only the Claude/GPT group.

const assert = require("node:assert/strict");
const { describe, it, after } = require("node:test");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const http = require("node:http");
const https = require("node:https");
const os = require("node:os");
const path = require("node:path");

const {
  fetchAntigravityLimits,
  getUsageLimits,
  normalizeAntigravityResponse,
  probeAntigravityPortResult,
  resetUsageLimitsCache,
} = require("./helpers/usage-limits");
const {
  FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE,
  presentAntigravityQuota,
} = require("../src/lib/fork-antigravity-quota");
const { trackerRootDirName } = require("../src/lib/tracker-paths");

const SERVICE = "/exa.language_server_pb.LanguageServerService";
const IDE_PID = 4242;
const HUB_CSRF = "hub-csrf-token";
// Future instants, so a cache written by one test is still live in the next.
const GEMINI_WEEKLY_RESET = new Date(Date.now() + 3 * 86_400_000).toISOString();
const GEMINI_5H_RESET = new Date(Date.now() + 2 * 3_600_000).toISOString();

function quotaSummaryBody({
  geminiWeekly = 0.8056692,
  gemini5h = 0.5820897,
  claudeWeekly = 1,
  claude5h = 1,
} = {}) {
  // Shape observed on Antigravity 2.x: the local Connect-RPC wraps the groups
  // in `response`; the 3p buckets carry no reset time while they are unused.
  return {
    response: {
      groups: [
        {
          displayName: "Gemini Models",
          buckets: [
            { bucketId: "gemini-weekly", remainingFraction: geminiWeekly, resetTime: GEMINI_WEEKLY_RESET },
            { bucketId: "gemini-5h", remainingFraction: gemini5h, resetTime: GEMINI_5H_RESET },
          ],
        },
        {
          displayName: "Claude and GPT models",
          buckets: [
            { bucketId: "3p-weekly", remainingFraction: claudeWeekly },
            { bucketId: "3p-5h", remainingFraction: claude5h },
          ],
        },
      ],
    },
  };
}

// A stand-in for the running IDE's language server on its loopback hub port. It
// answers the real HTTP requests the app sends when no requestFn is injected.
// A handler returns the JSON body (200), or `{ status, raw }` for an error.
async function startFakeIde(handlers) {
  const seen = [];
  const server = http.createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => {
      raw += chunk;
    });
    req.on("end", () => {
      const endpoint = req.url.split("/").pop();
      const request = {
        endpoint,
        method: req.method,
        csrfToken: req.headers["x-codeium-csrf-token"],
        protocolVersion: req.headers["connect-protocol-version"],
        body: JSON.parse(raw),
      };
      seen.push(request);
      const reply = Object.hasOwn(handlers, endpoint) ? handlers[endpoint](request) : undefined;
      if (reply === undefined) {
        res.writeHead(404, { "Content-Type": "text/plain" });
        res.end("404 page not found");
        return;
      }
      if (Number.isInteger(reply.status)) {
        res.writeHead(reply.status, { "Content-Type": "text/plain" });
        res.end(reply.raw);
        return;
      }
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify(reply));
    });
  });
  // The app probes HTTPS first. A TLS ClientHello on this plain-HTTP port is a
  // client error, exactly as it is on the real hub port.
  server.on("clientError", (_error, socket) => socket.destroy());
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    port: server.address().port,
    seen,
    close: () => new Promise((resolve) => {
      server.closeAllConnections();
      server.close(() => resolve());
    }),
  };
}

// The hub discovery record the IDE leaves in ~/.gemini/antigravity/daemon.
function makeIdeHome(port) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "tokentracker-fork-antigravity-"));
  const daemonDir = path.join(home, ".gemini", "antigravity", "daemon");
  fs.mkdirSync(daemonDir, { recursive: true });
  fs.writeFileSync(
    path.join(daemonDir, `hub_${port}.json`),
    JSON.stringify({ pid: IDE_PID, httpPort: port, httpsPort: 0, csrfToken: HUB_CSRF }),
  );
  return home;
}

function removeHome(home) {
  fs.rmSync(home, { recursive: true, force: true });
}

function tempHome(label) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `tokentracker-fork-antigravity-${label}-`));
}

function writeAntigravityCache(home, entry) {
  const trackerDir = path.join(home, trackerRootDirName(), "tracker");
  fs.mkdirSync(trackerDir, { recursive: true });
  fs.writeFileSync(
    path.join(trackerDir, "usage-limits-cache.json"),
    JSON.stringify({ antigravity: { ...entry, cached_at: new Date().toISOString() } }, null, 2),
  );
}

const notInstalled = { status: 1, stdout: "", stderr: "" };
const noIdeCommandRunner = async () => notInstalled;

// Answers only the two commands the Antigravity scan issues (`ps`, then the
// lsof lookup); every other provider's probe reports "not installed". The
// process line carries no CSRF token: it must come from the hub record.
function ideCommandRunner(port) {
  const binaryProbe = process.platform === "win32" ? "where" : "which";
  const lsof = process.platform === "win32" ? "C:\\Windows\\System32\\lsof.exe" : "/usr/sbin/lsof";
  return async (command, args) => {
    if (command === "/bin/ps") {
      return {
        status: 0,
        stdout: `${IDE_PID} /Applications/Antigravity.app/Contents/MacOS/language_server_macos`
          + " --standalone --override_ide_name antigravity --subclient_type hub\n",
      };
    }
    if (command === binaryProbe) {
      return args?.[0] === "lsof" ? { status: 0, stdout: `${lsof}\n` } : notInstalled;
    }
    if (command === lsof) {
      return {
        status: 0,
        stdout: `lang ${IDE_PID} me 22u IPv4 0x123 0t0 TCP 127.0.0.1:${port} (LISTEN)\n`,
      };
    }
    return notInstalled;
  };
}

// The options the app passes: no requestFn, so the module's own http/https
// path is exercised. Every credential and remote channel is refused so a test
// can prove its result came from the local IDE alone.
function appOptions(home, commandRunner, { remoteCalls } = {}) {
  const refused = () => ({ ...notInstalled, error: null });
  return {
    home,
    platform: "linux",
    commandRunner,
    securityRunner: refused,
    secretToolRunner: refused,
    credentialRunner: refused,
    fetchImpl: async (url) => {
      if (remoteCalls) remoteCalls.push(new URL(String(url)).host);
      throw new Error("blocked: remote fetch");
    },
    // Generous for a loopback read; getUsageLimits keeps a timer of this length
    // alive, so a larger value would only slow the test process exit down.
    providerTimeoutMs: 2500,
  };
}

after(() => resetUsageLimitsCache());

describe("Antigravity local IDE probe on the module's own request path", () => {
  it("probes a plain-HTTP hub port without an injected requestFn", async () => {
    const ide = await startFakeIde({ GetStatus: () => ({ code: 0 }) });
    try {
      const result = await probeAntigravityPortResult(ide.port, HUB_CSRF, {
        timeoutMs: 3000,
        scheme: "http",
      });

      assert.deepEqual(result, { ok: true, responded: true });
      assert.equal(ide.seen.length, 1);
      const [request] = ide.seen;
      assert.equal(request.endpoint, "GetStatus");
      assert.equal(request.method, "POST");
      assert.equal(request.csrfToken, HUB_CSRF);
      assert.equal(request.protocolVersion, "1");
      assert.equal(request.body.metadata.ideName, "antigravity");
    } finally {
      await ide.close();
    }
  });

  it("stops at a CSRF rejection answered over plain HTTP", async () => {
    const ide = await startFakeIde({
      GetStatus: () => ({ status: 401, raw: "unauthorized" }),
    });
    try {
      const result = await probeAntigravityPortResult(ide.port, "wrong-token", {
        timeoutMs: 3000,
        scheme: "http",
      });

      assert.deepEqual(result, { ok: false, responded: true });
      assert.deepEqual(ide.seen.map((request) => request.endpoint), ["GetStatus"]);
      assert.equal(ide.seen[0].csrfToken, "wrong-token");
    } finally {
      await ide.close();
    }
  });

  it("walks the fallback endpoints past 404s on the real request path", async () => {
    const ide = await startFakeIde({ GetUserStatus: () => ({ userStatus: { planName: "Pro" } }) });
    try {
      const result = await probeAntigravityPortResult(ide.port, HUB_CSRF, {
        timeoutMs: 3000,
        scheme: "http",
      });

      assert.deepEqual(result, { ok: true, responded: true });
      assert.deepEqual(
        ide.seen.map((request) => request.endpoint),
        ["GetStatus", "GetUnleashData", "GetUserStatus"],
      );
    } finally {
      await ide.close();
    }
  });

  it("sends the HTTPS probe through node:https", async () => {
    const requests = [];
    const originalRequest = https.request;
    https.request = (options, callback) => {
      requests.push(options);
      const req = new EventEmitter();
      req.write = () => true;
      req.end = () => {
        setImmediate(() => {
          const res = new EventEmitter();
          res.statusCode = 200;
          callback(res);
          res.emit("data", "{}");
          res.emit("end");
        });
      };
      return req;
    };
    try {
      const result = await probeAntigravityPortResult(53313, HUB_CSRF, { timeoutMs: 3000 });

      assert.deepEqual(result, { ok: true, responded: true });
      assert.equal(requests.length, 1);
      assert.equal(requests[0].hostname, "127.0.0.1");
      assert.equal(requests[0].port, 53313);
      assert.equal(requests[0].rejectUnauthorized, false);
      assert.equal(requests[0].headers["X-Codeium-Csrf-Token"], HUB_CSRF);
      assert.equal(requests[0].path, `${SERVICE}/GetStatus`);
    } finally {
      https.request = originalRequest;
    }
  });

  it("reads the live four-window quota from a running IDE exactly as the app calls it", async () => {
    const ide = await startFakeIde({
      GetStatus: () => ({ code: 0 }),
      RetrieveUserQuotaSummary: quotaSummaryBody,
      GetUserStatus: () => ({
        userStatus: { planStatus: { planInfo: { planDisplayName: "Google AI Pro" } } },
      }),
    });
    const home = makeIdeHome(ide.port);
    try {
      const remoteCalls = [];
      const result = await fetchAntigravityLimits(appOptions(home, ideCommandRunner(ide.port), { remoteCalls }));

      // The engine keeps upstream's layout: 3p-* in primary/secondary and
      // gemini-* in tertiary/quaternary.
      assert.equal(result.configured, true);
      assert.equal(result.error, null);
      assert.equal(result.account_plan, "Google AI Pro");
      assert.equal(result.primary_window.used_percent, 0);
      assert.equal(result.secondary_window.used_percent, 0);
      assert.equal(result.tertiary_window.used_percent, 19);
      assert.equal(result.tertiary_window.reset_at, GEMINI_WEEKLY_RESET);
      assert.equal(result.quaternary_window.used_percent, 42);
      assert.equal(result.quaternary_window.reset_at, GEMINI_5H_RESET);
      assert.deepEqual(
        ide.seen.map((request) => request.endpoint),
        ["GetStatus", "RetrieveUserQuotaSummary", "GetUserStatus"],
      );
      assert.ok(ide.seen.every((request) => request.csrfToken === HUB_CSRF));
      assert.deepEqual(remoteCalls, []);
    } finally {
      removeHome(home);
      await ide.close();
    }
  });
});

describe("presentAntigravityQuota", () => {
  const upstreamLayout = {
    configured: true,
    error: null,
    account_email: null,
    account_plan: "Google AI Pro",
    primary_window: { used_percent: 0, reset_at: null },
    secondary_window: { used_percent: 0, reset_at: null },
    tertiary_window: { used_percent: 19, reset_at: GEMINI_WEEKLY_RESET },
    quaternary_window: { used_percent: 42, reset_at: GEMINI_5H_RESET },
  };

  it("publishes the Gemini windows as primary/secondary and drops the Claude windows", () => {
    const presented = presentAntigravityQuota(upstreamLayout);

    assert.deepEqual(presented, {
      configured: true,
      error: null,
      account_email: null,
      account_plan: "Google AI Pro",
      quota_scope: "gemini",
      primary_window: { used_percent: 19, reset_at: GEMINI_WEEKLY_RESET },
      secondary_window: { used_percent: 42, reset_at: GEMINI_5H_RESET },
    });
  });

  it("keeps the other fields (cached marker, plan, auth action) and never mutates its input", () => {
    const input = {
      ...upstreamLayout,
      cached: true,
      cached_at: "2026-12-27T10:00:00.000Z",
      auth_action_required: "reauth",
    };
    const snapshot = structuredClone(input);

    const presented = presentAntigravityQuota(input);

    assert.equal(presented.cached, true);
    assert.equal(presented.cached_at, "2026-12-27T10:00:00.000Z");
    assert.equal(presented.auth_action_required, "reauth");
    assert.deepEqual(input, snapshot);
    assert.notEqual(presented, input);
  });

  it("publishes whichever Gemini window exists when only one is reported", () => {
    const weeklyOnly = presentAntigravityQuota({ ...upstreamLayout, quaternary_window: null });
    assert.equal(weeklyOnly.primary_window.used_percent, 19);
    assert.equal("secondary_window" in weeklyOnly, false);

    const fiveHourOnly = presentAntigravityQuota({ ...upstreamLayout, tertiary_window: null });
    assert.equal("primary_window" in fiveHourOnly, false);
    assert.equal(fiveHourOnly.secondary_window.used_percent, 42);
  });

  it("never shows a Claude-only result as the quota", () => {
    // What the remote summary returns while the IDE is closed: only the 3p group.
    const presented = presentAntigravityQuota({
      configured: true,
      error: null,
      account_plan: "Google AI Pro",
      primary_window: { used_percent: 42, reset_at: "2027-01-03T00:00:00.000Z" },
      secondary_window: { used_percent: 18, reset_at: "2026-12-27T18:00:00.000Z" },
      tertiary_window: null,
      quaternary_window: null,
    });

    assert.deepEqual(presented, {
      configured: true,
      account_plan: "Google AI Pro",
      quota_scope: "gemini",
      error: FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE,
    });
  });

  it("keeps a more specific engine error and strips any window from an error state", () => {
    const presented = presentAntigravityQuota({
      configured: true,
      error: "Antigravity quota lookup timed out.",
      primary_window: { used_percent: 42, reset_at: null },
    });

    assert.deepEqual(presented, {
      configured: true,
      quota_scope: "gemini",
      error: "Antigravity quota lookup timed out.",
    });
  });

  it("leaves non-configured sentinels and malformed input untouched", () => {
    for (const sentinel of [
      { configured: false },
      { configured: false, limits_status: "disabled" },
      null,
      undefined,
      "antigravity",
      [{ configured: true }],
    ]) {
      assert.equal(presentAntigravityQuota(sentinel), sentinel);
    }
  });

  it("is idempotent", () => {
    const once = presentAntigravityQuota(upstreamLayout);
    assert.equal(presentAntigravityQuota(once), once);
  });
});

describe("getUsageLimits publishes Antigravity as the Gemini quota", () => {
  it("moves the live Gemini windows into primary/secondary and publishes no Claude window", async () => {
    resetUsageLimitsCache();
    const ide = await startFakeIde({
      GetStatus: () => ({ code: 0 }),
      RetrieveUserQuotaSummary: quotaSummaryBody,
      GetUserStatus: () => ({
        userStatus: { planStatus: { planInfo: { planDisplayName: "Google AI Pro" } } },
      }),
    });
    const home = makeIdeHome(ide.port);
    try {
      const remoteCalls = [];
      const result = await getUsageLimits(appOptions(home, ideCommandRunner(ide.port), { remoteCalls }));
      const antigravity = result.antigravity;

      assert.equal(antigravity.configured, true);
      assert.equal(antigravity.error, null);
      assert.equal(antigravity.account_plan, "Google AI Pro");
      assert.equal(antigravity.quota_scope, "gemini");
      assert.equal(antigravity.primary_window.used_percent, 19);
      assert.equal(antigravity.primary_window.reset_at, GEMINI_WEEKLY_RESET);
      assert.equal(antigravity.secondary_window.used_percent, 42);
      assert.equal(antigravity.secondary_window.reset_at, GEMINI_5H_RESET);
      assert.equal("tertiary_window" in antigravity, false);
      assert.equal("quaternary_window" in antigravity, false);
      // The apps read JSON: the only percentages in it are the Gemini ones.
      const percentages = [...JSON.stringify(antigravity).matchAll(/"used_percent":([\d.]+)/g)]
        .map((match) => Number(match[1]));
      assert.deepEqual(percentages.sort((a, b) => a - b), [19, 42]);
      assert.deepEqual(remoteCalls, []);

      // The engine's own disk cache stays in upstream's layout.
      const cached = JSON.parse(
        fs.readFileSync(path.join(home, trackerRootDirName(), "tracker", "usage-limits-cache.json"), "utf8"),
      );
      assert.equal(cached.antigravity.primary_window.used_percent, 0);
      assert.equal(cached.antigravity.tertiary_window.used_percent, 19);
      assert.equal("quota_scope" in cached.antigravity, false);
    } finally {
      removeHome(home);
      await ide.close();
      resetUsageLimitsCache();
    }
  });

  it("never publishes the remote Claude/GPT-only summary as the quota while the IDE is closed", async () => {
    resetUsageLimitsCache();
    const home = tempHome("remote");
    const credPath = path.join(home, ".gemini", "jetski-standalone-oauth-token");
    fs.mkdirSync(path.dirname(credPath), { recursive: true });
    fs.writeFileSync(credPath, JSON.stringify({
      token: {
        access_token: "ya29.agy-live",
        refresh_token: "1//agy-refresh",
        expiry: "2099-01-01T00:00:00Z",
        token_type: "Bearer",
      },
      auth_method: "consumer",
    }));
    const quotaHosts = [];
    const fetchImpl = async (url) => {
      const href = String(url);
      if (href.endsWith("loadCodeAssist")) {
        return { ok: true, status: 200, async json() { return { paidTier: { name: "Google AI Pro", id: "pro" } }; } };
      }
      if (href.endsWith("retrieveUserQuotaSummary")) {
        quotaHosts.push(new URL(href).host);
        return {
          ok: true,
          status: 200,
          async json() {
            return {
              groups: [
                {
                  displayName: "Claude and GPT models",
                  buckets: [
                    { bucketId: "3p-weekly", remainingFraction: 1 },
                    { bucketId: "3p-5h", remainingFraction: 1 },
                  ],
                },
              ],
            };
          },
        };
      }
      return { ok: false, status: 404, async json() { return {}; } };
    };
    try {
      const result = await getUsageLimits({ ...appOptions(home, noIdeCommandRunner), fetchImpl });
      const antigravity = result.antigravity;

      assert.deepEqual(quotaHosts, ["daily-cloudcode-pa.googleapis.com"]);
      assert.equal(antigravity.configured, true);
      assert.equal(antigravity.error, FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE);
      assert.equal(antigravity.account_plan, "Google AI Pro");
      assert.equal("primary_window" in antigravity, false);
      assert.equal("secondary_window" in antigravity, false);
      assert.equal(JSON.stringify(antigravity).includes("used_percent"), false);
    } finally {
      removeHome(home);
      resetUsageLimitsCache();
    }
  });

  it("serves a four-window last-good cache as the Gemini quota when nothing is live", async () => {
    resetUsageLimitsCache();
    const home = tempHome("cache");
    writeAntigravityCache(home, {
      account_email: null,
      account_plan: "Google AI Pro",
      primary_window: { used_percent: 0, reset_at: null },
      secondary_window: { used_percent: 0, reset_at: null },
      tertiary_window: { used_percent: 19, reset_at: GEMINI_WEEKLY_RESET },
      quaternary_window: { used_percent: 42, reset_at: GEMINI_5H_RESET },
    });
    try {
      const result = await getUsageLimits(appOptions(home, noIdeCommandRunner));
      const antigravity = result.antigravity;

      assert.equal(antigravity.configured, true);
      assert.equal(antigravity.error, null);
      assert.equal(antigravity.cached, true);
      assert.equal(antigravity.primary_window.used_percent, 19);
      assert.equal(antigravity.secondary_window.used_percent, 42);
      assert.equal("tertiary_window" in antigravity, false);
    } finally {
      removeHome(home);
      resetUsageLimitsCache();
    }
  });

  it("never serves the Claude-only cache written by the remote path as the quota", async () => {
    resetUsageLimitsCache();
    const home = tempHome("cache-claude-only");
    // What 1.5.20–1.5.23 left behind while the local probe was broken.
    writeAntigravityCache(home, {
      account_email: null,
      account_plan: "Google AI Pro",
      primary_window: { used_percent: 0, reset_at: null },
      secondary_window: { used_percent: 0, reset_at: null },
      tertiary_window: null,
      quaternary_window: null,
    });
    try {
      const result = await getUsageLimits(appOptions(home, noIdeCommandRunner));
      const antigravity = result.antigravity;

      assert.equal(antigravity.configured, true);
      assert.equal(antigravity.error, FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE);
      assert.equal("primary_window" in antigravity, false);
      assert.equal("secondary_window" in antigravity, false);
    } finally {
      removeHome(home);
      resetUsageLimitsCache();
    }
  });

  it("keeps the hidden-provider sentinel exact", async () => {
    resetUsageLimitsCache();
    const home = tempHome("hidden");
    try {
      const result = await getUsageLimits({
        ...appOptions(home, noIdeCommandRunner),
        hiddenProviders: ["antigravity"],
      });
      assert.deepEqual(result.antigravity, { configured: false });
    } finally {
      removeHome(home);
      resetUsageLimitsCache();
    }
  });
});

describe("Antigravity model families", () => {
  // GetUserStatus / fetchAvailableModels carry one remaining fraction per
  // model, so the windows are derived from model labels.
  const statusBody = (clientModelConfigs) => ({
    userStatus: {
      planStatus: { planInfo: { planDisplayName: "Google AI Pro" } },
      cascadeModelConfigData: { clientModelConfigs },
    },
  });
  const model = (label, modelId, remainingFraction) => ({
    label,
    modelOrAlias: { model: modelId },
    quotaInfo: { remainingFraction, resetTime: GEMINI_5H_RESET },
  });

  it("derives the Gemini windows from Gemini models only, whatever the generation is called", () => {
    const result = normalizeAntigravityResponse(statusBody([
      // Antigravity 2.x replaced the Pro/Flash names with element codenames.
      model("Gemini Neon (High)", "MODEL_PLACEHOLDER_M532", 0.625),
      model("Gemini Carbon (Medium)", "MODEL_PLACEHOLDER_M437", 0.25),
      model("Orchestrator (Neon)", "MODEL_PLACEHOLDER_M537", 0.875),
      model("Claude Opus 5.5 (High)", "MODEL_PLACEHOLDER_M402", 1),
      model("Claude Sonnet 5.5 (Medium)", "MODEL_PLACEHOLDER_M404", 0.75),
    ]));

    assert.equal(result.tertiary_window.used_percent, 75);
    assert.equal(result.quaternary_window.used_percent, 37.5);
    assert.equal(result.primary_window.used_percent, 25);
    assert.equal(result.secondary_window.used_percent, 0);

    const presented = presentAntigravityQuota({ configured: true, error: null, ...result });
    assert.equal(presented.primary_window.used_percent, 75);
    assert.equal(presented.secondary_window.used_percent, 37.5);
  });

  it("keeps the older Pro/Flash split working", () => {
    const result = normalizeAntigravityResponse(statusBody([
      model("Gemini 3 Pro (High)", "gemini-3-pro", 0.25),
      model("Gemini 3 Flash", "gemini-3-flash", 0.875),
      model("Claude Sonnet 4.5", "claude-sonnet-4-5", 0.5),
    ]));

    assert.equal(result.tertiary_window.used_percent, 75);
    assert.equal(result.quaternary_window.used_percent, 12.5);
    assert.equal(result.primary_window.used_percent, 50);
    assert.equal(result.secondary_window.used_percent, 50);
  });

  it("reports no Gemini window when the account lists no Gemini model", () => {
    const result = normalizeAntigravityResponse(statusBody([
      model("Claude Opus 5.5 (High)", "MODEL_PLACEHOLDER_M402", 1),
      model("Claude Sonnet 5.5 (Medium)", "MODEL_PLACEHOLDER_M404", 0.75),
    ]));

    assert.equal(result.tertiary_window, null);
    assert.equal(result.quaternary_window, null);
    assert.equal(result.primary_window.used_percent, 25);
  });
});
