"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");

const { runSql } = require("./helpers/sqlite-write");
const { createLocalApiHandler } = require("../src/lib/local-api");
const sessionAnalytics = require("../src/lib/session-analytics");
const { readZcodeDbMessages } = require("../src/lib/rollout");
const wsl = require("../src/lib/wsl-probe");

const AT_1 = "2026-11-13T08:00:00Z";
const AT_2 = "2026-11-13T09:00:00Z";

function vi(n) {
  let value = BigInt(n);
  const out = [];
  do {
    const byte = Number(value & 127n);
    value >>= 7n;
    out.push(byte | (value ? 128 : 0));
  } while (value);
  return Buffer.from(out);
}
function pbNumber(n, value) { return Buffer.concat([vi(n * 8), vi(value)]); }
function pbBytes(n, value) {
  const b = Buffer.isBuffer(value) ? value : Buffer.from(value);
  return Buffer.concat([vi(n * 8 + 2), vi(b.length), b]);
}
const pbStamp = (at = AT_1) => pbNumber(1, Math.floor(Date.parse(at) / 1000));

function makeGeneration(input = 100, response = "resp-a", at = AT_1) {
  return pbBytes(1, Buffer.concat([
    pbBytes(19, "claude-opus-4-6"),
    pbBytes(4, Buffer.concat([
      pbNumber(1, 1026),
      pbNumber(2, input),
      pbNumber(3, 30),
      pbNumber(4, 5),
      pbNumber(5, 200),
      pbNumber(9, 10),
      pbNumber(10, 20),
      pbBytes(11, response),
    ])),
    pbBytes(9, pbBytes(4, pbStamp(at))),
    pbBytes(20, Buffer.concat([pbBytes(1, "last_step_index"), pbBytes(2, "0")])),
  ]));
}

function createAntigravitySession(root, id, { withDb = true, input = 100, at = AT_1, responseId = `resp-${id}` } = {}) {
  const db = path.join(root, "conversations", `${id}.db`);
  if (withDb) {
    fs.mkdirSync(path.dirname(db), { recursive: true });
    const metadata = Buffer.concat([pbBytes(1, pbBytes(1, "file:///repo/project")), pbBytes(2, pbStamp(at))]);
    runSql(db, `CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
      CREATE TABLE steps (idx INTEGER PRIMARY KEY, metadata BLOB);
      CREATE TABLE trajectory_metadata_blob (id TEXT, data BLOB);
      INSERT INTO trajectory_metadata_blob VALUES ('metadata', X'${metadata.toString("hex")}');
      INSERT INTO gen_metadata VALUES (0, X'${makeGeneration(input, responseId, at).toString("hex")}');`);
  }
  const transcript = path.join(root, "brain", id, ".system_generated", "logs", "transcript.jsonl");
  fs.mkdirSync(path.dirname(transcript), { recursive: true });
  fs.writeFileSync(transcript, [
    { type: "USER_INPUT", step_index: 0, created_at: at, content: "hello world prompt" },
    { type: "PLANNER_RESPONSE", step_index: 1, created_at: at, content: "short answer text", thinking: "plan" },
  ].map(JSON.stringify).join("\n") + "\n");
  return { db, transcript };
}

async function callEndpoint(handler, endpoint) {
  const url = new URL(`http://localhost${endpoint}`);
  const chunks = [];
  const req = { method: "GET", url: url.pathname + url.search, headers: { host: "localhost" } };
  const res = {
    statusCode: 200,
    setHeader() {},
    writeHead(statusCode) { this.statusCode = statusCode; },
    write(chunk) { chunks.push(chunk); },
    end(body) { if (body) chunks.push(body); },
  };
  assert.equal(await handler(req, res, url), true);
  assert.equal(res.statusCode, 200);
  return JSON.parse(chunks.join(""));
}

test("transcript-only Antigravity session with reported DONE usage does not block later snapshots", async (t) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "tt-ag-transcript-reported-"));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const root = path.join(home, ".gemini", "antigravity");
  fs.mkdirSync(root, { recursive: true });
  fs.writeFileSync(path.join(root, "settings.json"), JSON.stringify({ model: "Claude Sonnet 4.6" }));

  const id1 = "dddd4444-4444-4444-8444-444444444444";
  const t1 = path.join(root, "brain", id1, ".system_generated", "logs", "transcript.jsonl");
  fs.mkdirSync(path.dirname(t1), { recursive: true });
  fs.writeFileSync(t1, [
    { type: "USER_INPUT", step_index: 0, created_at: AT_1, content: "hello" },
    { type: "PLANNER_RESPONSE", step_index: 1, status: "DONE", created_at: AT_1, input_tokens: 180, output_tokens: 40, content: "done" },
  ].map(JSON.stringify).join("\n") + "\n");

  const initial = await sessionAnalytics.buildSessionAnalytics({ home, force: true });
  assert.equal(initial.length, 1);
  assert.equal(initial[0].usage_precision, "reported");
  assert.equal(initial[0].total_tokens, 220);

  const sidecarPath = sessionAnalytics.resolveSessionSidecarPath(home);
  const metaPath = `${sidecarPath}.meta.json`;
  const initialMeta = JSON.parse(fs.readFileSync(metaPath, "utf8"));
  assert.deepEqual(initialMeta.antigravity_observed_databases, []);

  // Add an unrelated Claude session and recheck: must NOT fail expecting a never-observed .db.
  const claudeFile = path.join(home, ".claude", "projects", "demo", "c1.jsonl");
  fs.mkdirSync(path.dirname(claudeFile), { recursive: true });
  fs.writeFileSync(claudeFile, [
    {
      type: "user",
      sessionId: "claude-s1",
      cwd: "/repo/demo",
      timestamp: AT_1,
      message: { role: "user", content: "hi" },
    },
    {
      type: "assistant",
      sessionId: "claude-s1",
      cwd: "/repo/demo",
      timestamp: AT_1,
      message: {
        id: "msg-1",
        role: "assistant",
        model: "claude-sonnet-4-6",
        usage: { input_tokens: 50, output_tokens: 25 },
      },
    },
  ].map(JSON.stringify).join("\n") + "\n");

  const afterClaude = await sessionAnalytics.buildSessionAnalytics({ home, recheck: true });
  assert.equal(afterClaude.skippedFiles, 0);
  assert.equal(fs.existsSync(`${metaPath}.antigravity-incomplete`), false);
  assert.equal(afterClaude.length, 2);
  const peekAfterClaude = sessionAnalytics.peekCachedSessionAnalytics({ home });
  assert.equal(peekAfterClaude.stale, false);

  // Add a second Antigravity session and verify it appears cleanly on recheck.
  createAntigravitySession(root, "eeee5555-5555-4555-8555-555555555555", { withDb: true, input: 120, at: AT_2 });
  const afterSecondAg = await sessionAnalytics.buildSessionAnalytics({ home, recheck: true });
  assert.equal(afterSecondAg.skippedFiles, 0);
  assert.equal(fs.existsSync(`${metaPath}.antigravity-incomplete`), false);
  assert.equal(afterSecondAg.length, 3);
  assert.equal(afterSecondAg.filter((r) => r.source === "antigravity").length, 2);
});

test("Antigravity incremental scan preserves full-scan path precedence across Windows both-mode mirrors", async (t) => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), "tt-ag-both-mode-"));
  t.after(() => fs.rmSync(base, { recursive: true, force: true }));
  const nativeHome = path.join(base, "a-native");
  const wslHome = path.join(base, "z-wsl");
  const nativeGemini = path.join(nativeHome, ".gemini", "antigravity");
  const wslGemini = path.join(wslHome, ".gemini", "antigravity");
  fs.mkdirSync(nativeGemini, { recursive: true });
  fs.mkdirSync(wslGemini, { recursive: true });

  const sharedId = "ffff6666-6666-4666-8666-666666666666";
  // Cache the later-sorting WSL mirror first with input=500.
  createAntigravitySession(wslGemini, sharedId, { withDb: true, input: 500, responseId: "resp-wsl" });

  const origHome = os.homedir;
  const origPlatformDesc = Object.getOwnPropertyDescriptor(process, "platform");
  const origEnv = {
    TOKENTRACKER_WSL_MODE: process.env.TOKENTRACKER_WSL_MODE,
    GEMINI_HOME: process.env.GEMINI_HOME,
    APPDATA: process.env.APPDATA,
    LOCALAPPDATA: process.env.LOCALAPPDATA,
  };
  os.homedir = () => nativeHome;
  Object.defineProperty(process, "platform", { value: "win32", configurable: true });
  process.env.TOKENTRACKER_WSL_MODE = "both";
  delete process.env.GEMINI_HOME;
  process.env.APPDATA = path.join(nativeHome, "AppData", "Roaming");
  process.env.LOCALAPPDATA = path.join(nativeHome, "AppData", "Local");
  t.mock.method(wsl, "discoverWslHome", (sub) => (sub === ".gemini" ? path.join(wslHome, ".gemini") : null));

  try {
    const initial = await sessionAnalytics.buildSessionAnalytics({ home: nativeHome, force: true });
    assert.equal(initial.length, 1);
    assert.equal(initial[0].tokens.input_tokens, 500);

    // Now the earlier-sorting native mirror appears with the same variant+id and input=100.
    createAntigravitySession(nativeGemini, sharedId, { withDb: true, input: 100, responseId: "resp-native" });

    const recheck1 = await sessionAnalytics.buildSessionAnalytics({ home: nativeHome, recheck: true });
    assert.equal(recheck1.length, 1);
    assert.equal(recheck1[0].tokens.input_tokens, 100);

    const recheck2 = await sessionAnalytics.buildSessionAnalytics({ home: nativeHome, recheck: true });
    assert.equal(recheck2.length, 1);
    assert.equal(recheck2[0].tokens.input_tokens, 100);

    const forced = await sessionAnalytics.buildSessionAnalytics({ home: nativeHome, force: true });
    assert.equal(forced.length, 1);
    assert.equal(forced[0].tokens.input_tokens, 100);
  } finally {
    os.homedir = origHome;
    if (origPlatformDesc) Object.defineProperty(process, "platform", origPlatformDesc);
    for (const [k, v] of Object.entries(origEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
});

test("ZCode SQL pushdown with usageOnly and beforeUpdatedAt matches full legacy read exactly", async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "tt-zcode-pushdown-"));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const dbPath = path.join(tmp, "db.sqlite");

  const tLegacy = Date.UTC(2026, 8, 1, 10, 0, 0);
  const tNative = Date.UTC(2026, 8, 2, 10, 0, 0);
  const tAfterNative = Date.UTC(2026, 8, 3, 10, 0, 0);

  runSql(dbPath, `
    CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
    CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
    CREATE TABLE model_usage (
      id TEXT PRIMARY KEY, logical_request_id TEXT, attempt_index INTEGER,
      session_id TEXT, provider_id TEXT, model_id TEXT, status TEXT,
      started_at INTEGER, duration_ms INTEGER, time_to_first_token_ms INTEGER, query_source TEXT,
      input_tokens INTEGER, output_tokens INTEGER, reasoning_tokens INTEGER,
      cache_creation_input_tokens INTEGER, cache_read_input_tokens INTEGER
    );
    INSERT INTO session VALUES ('s-legacy', NULL, '/repo/legacy', 'Legacy', ${tLegacy}, ${tLegacy});
    INSERT INTO session VALUES ('s-native', NULL, '/repo/native', 'Native', ${tNative}, ${tAfterNative});
    INSERT INTO message VALUES (
      'm-old-1', 's-legacy', ${tLegacy}, ${tLegacy},
      '${JSON.stringify({
        id: "m-old-1",
        sessionID: "s-legacy",
        role: "assistant",
        providerID: "builtin:zai-start-plan",
        modelID: "glm-4.7",
        time: { created: tLegacy, completed: tLegacy },
        path: { cwd: "/repo/legacy" },
        tokens: { input: 500, output: 120, reasoning: 20, cache: { read: 100, write: 50 } },
        extraLargeToolOutput: "x".repeat(2048),
      })}'
    );
    INSERT INTO message VALUES (
      'm-post-boundary', 's-native', ${tAfterNative}, ${tAfterNative},
      '${JSON.stringify({
        id: "m-post-boundary",
        sessionID: "s-native",
        role: "assistant",
        providerID: "builtin:zai-start-plan",
        modelID: "glm-4.7",
        time: { created: tAfterNative, completed: tAfterNative },
        tokens: { input: 9999, output: 999, reasoning: 0, cache: { read: 0, write: 0 } },
      })}'
    );
    INSERT INTO model_usage VALUES (
      'mu-1', 'req-1', 0, 's-native', 'builtin:zai-start-plan', 'glm-4.7', 'completed',
      ${tNative}, 2000, 300, 'chat', 800, 160, 40, 20, 200
    );
  `);

  const fullMessages = readZcodeDbMessages(dbPath, { readOnly: true }, { propagateReadFailure: true, usageOnly: false });
  const projectedMessages = readZcodeDbMessages(dbPath, { readOnly: true }, { propagateReadFailure: true, usageOnly: true });

  assert.equal(projectedMessages.length, fullMessages.length);
  assert.equal(projectedMessages.length, 2);
  assert.deepEqual(
    projectedMessages.map((m) => ({ id: m.id, sessionID: m.sessionID, tokens: m.data.tokens, modelID: m.data.modelID, cwd: m.data.path?.cwd })),
    fullMessages.map((m) => ({ id: m.id, sessionID: m.sessionID, tokens: m.data.tokens, modelID: m.data.modelID, cwd: m.data.path?.cwd })),
  );

  const scanned = await sessionAnalytics.scanZcodeSessions([dbPath]);
  assert.equal(scanned.length, 2);
  const legacySession = scanned.find((r) => r.session_id === "s-legacy");
  const nativeSession = scanned.find((r) => r.session_id === "s-native");
  assert.equal(legacySession.total_tokens, 620);
  assert.equal(nativeSession.total_tokens, 960);

  // Also verify TEXT-stored time_updated values (both epoch-ms and epoch-second strings)
  // are cast numerically in SQL rather than dropped by SQLite TEXT > INTEGER comparisons.
  const textDbPath = path.join(tmp, "db-text.sqlite");
  const tLegacySec = Math.floor((tLegacy + 60_000) / 1000);
  runSql(textDbPath, `
    CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated TEXT);
    CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated TEXT, data TEXT);
    CREATE TABLE model_usage (
      id TEXT PRIMARY KEY, logical_request_id TEXT, attempt_index INTEGER,
      session_id TEXT, provider_id TEXT, model_id TEXT, status TEXT,
      started_at INTEGER, duration_ms INTEGER, time_to_first_token_ms INTEGER, query_source TEXT,
      input_tokens INTEGER, output_tokens INTEGER, reasoning_tokens INTEGER,
      cache_creation_input_tokens INTEGER, cache_read_input_tokens INTEGER
    );
    INSERT INTO session VALUES ('s-legacy-ms', NULL, '/repo/legacy', 'Legacy MS', ${tLegacy}, '${tLegacy}');
    INSERT INTO session VALUES ('s-legacy-sec', NULL, '/repo/legacy-sec', 'Legacy Sec', ${tLegacy + 60_000}, '${tLegacySec}');
    INSERT INTO session VALUES ('s-native', NULL, '/repo/native', 'Native', ${tNative}, '${tAfterNative}');
    INSERT INTO message VALUES (
      'm-text-ms', 's-legacy-ms', ${tLegacy}, '${tLegacy}',
      '${JSON.stringify({
        id: "m-text-ms",
        sessionID: "s-legacy-ms",
        role: "assistant",
        providerID: "builtin:zai-start-plan",
        modelID: "glm-4.7",
        time: { created: tLegacy, completed: tLegacy },
        tokens: { input: 500, output: 100, reasoning: 0, cache: { read: 0, write: 0 } },
      })}'
    );
    INSERT INTO message VALUES (
      'm-text-sec', 's-legacy-sec', ${tLegacy + 60_000}, '${tLegacySec}',
      '${JSON.stringify({
        id: "m-text-sec",
        sessionID: "s-legacy-sec",
        role: "assistant",
        providerID: "builtin:zai-start-plan",
        modelID: "glm-4.7",
        time: { created: tLegacy + 60_000, completed: tLegacy + 60_000 },
        tokens: { input: 200, output: 50, reasoning: 0, cache: { read: 0, write: 0 } },
      })}'
    );
    INSERT INTO message VALUES (
      'm-text-post', 's-native', ${tAfterNative}, '${tAfterNative}',
      '${JSON.stringify({
        id: "m-text-post",
        sessionID: "s-native",
        role: "assistant",
        providerID: "builtin:zai-start-plan",
        modelID: "glm-4.7",
        time: { created: tAfterNative, completed: tAfterNative },
        tokens: { input: 9999, output: 999, reasoning: 0, cache: { read: 0, write: 0 } },
      })}'
    );
    INSERT INTO model_usage VALUES (
      'mu-text-1', 'req-text-1', 0, 's-native', 'builtin:zai-start-plan', 'glm-4.7', 'completed',
      ${tNative}, 2000, 300, 'chat', 800, 160, 40, 20, 200
    );
  `);

  const textFull = readZcodeDbMessages(textDbPath, { readOnly: true }, { propagateReadFailure: true, usageOnly: false });
  const textProjected = readZcodeDbMessages(textDbPath, { readOnly: true }, { propagateReadFailure: true, usageOnly: true });
  assert.equal(textProjected.length, 3);
  assert.equal(textFull.length, 3);
  assert.deepEqual(
    textProjected.map((m) => ({ id: m.id, tokens: m.data.tokens })),
    textFull.map((m) => ({ id: m.id, tokens: m.data.tokens })),
  );
  const textScanned = await sessionAnalytics.scanZcodeSessions([textDbPath]);
  assert.equal(textScanned.find((r) => r.session_id === "s-legacy-ms").total_tokens, 600);
  assert.equal(textScanned.find((r) => r.session_id === "s-legacy-sec").total_tokens, 250);
  assert.equal(textScanned.find((r) => r.session_id === "s-native").total_tokens, 960);
});
