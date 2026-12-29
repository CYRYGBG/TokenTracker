const assert = require("node:assert/strict");
const os = require("node:os");
const path = require("node:path");
const fs = require("node:fs/promises");
const { test } = require("node:test");

// Local-only cases of upstream d6895fe0 (issue #1336): background syncs scan
// archived_sessions/ through a stat-cached directory inventory. Upstream keeps
// them in test/sync-background.test.js next to official-cloud drain cases this
// fork does not have, so the local cases live here. The last test is the Codex
// counterpart of upstream's Acode move-and-archive case.
const { cmdSync } = require("../src/commands/sync");

function tokenCountLine({ ts, totalTokens }) {
  const usage = {
    input_tokens: totalTokens,
    cached_input_tokens: 0,
    output_tokens: 0,
    reasoning_output_tokens: 0,
    total_tokens: totalTokens,
  };
  return JSON.stringify({
    type: "event_msg",
    timestamp: ts,
    payload: { type: "token_count", info: { last_token_usage: usage, total_token_usage: usage } },
  });
}

function tokenCountDeltaLine({ ts, lastTokens, totalTokens }) {
  const mk = (n) => ({
    input_tokens: n,
    cached_input_tokens: 0,
    output_tokens: 0,
    reasoning_output_tokens: 0,
    total_tokens: n,
  });
  return JSON.stringify({
    type: "event_msg",
    timestamp: ts,
    payload: {
      type: "token_count",
      info: { last_token_usage: mk(lastTokens), total_token_usage: mk(totalTokens) },
    },
  });
}

async function writeCodexRollout(codexHome, date, uuid, totalTokens) {
  const [year, month, day] = date.split("-");
  const dir = path.join(codexHome, "sessions", year, month, day);
  await fs.mkdir(dir, { recursive: true });
  const filePath = path.join(dir, `rollout-${date}T00-00-00-${uuid}.jsonl`);
  await fs.writeFile(filePath, tokenCountLine({ ts: `${date}T00:00:00.000Z`, totalTokens }) + "\n", "utf8");
  return filePath;
}

async function writeArchivedCodexRollout(codexHome, date, uuid, totalTokens) {
  const dir = path.join(codexHome, "archived_sessions", "nested", uuid);
  await fs.mkdir(dir, { recursive: true });
  const filePath = path.join(dir, `rollout-${date}T00-00-00-${uuid}.jsonl`);
  await fs.writeFile(filePath, tokenCountLine({ ts: `${date}T00:00:00.000Z`, totalTokens }) + "\n", "utf8");
  return filePath;
}

function acodeBody(date, totalTokens) {
  return [
    JSON.stringify({
      type: "turn_context",
      timestamp: `${date}T00:00:00.000Z`,
      payload: { model: "xopglm52" },
    }),
    tokenCountLine({ ts: `${date}T00:00:01.000Z`, totalTokens }),
  ].join("\n") + "\n";
}

async function writeAcodeRollout(acodeHome, date, uuid, totalTokens) {
  const [year, month, day] = date.split("-");
  const dir = path.join(acodeHome, "sessions", year, month, day);
  await fs.mkdir(dir, { recursive: true });
  const filePath = path.join(dir, `rollout-${date}T00-00-00-${uuid}.jsonl`);
  await fs.writeFile(filePath, acodeBody(date, totalTokens), "utf8");
  return filePath;
}

async function writeArchivedAcodeRollout(acodeHome, date, uuid, totalTokens) {
  const dir = path.join(acodeHome, "archived_sessions");
  await fs.mkdir(dir, { recursive: true });
  const filePath = path.join(dir, `rollout-${date}T00-00-00-${uuid}.jsonl`);
  await fs.writeFile(filePath, acodeBody(date, totalTokens), "utf8");
  return filePath;
}

async function withTempSyncEnv(fn) {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "tokentracker-archive-inventory-"));
  const saved = {};
  const keys = [
    "TZ", "HOME", "USERPROFILE", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "CODE_HOME",
    "TOKENTRACKER_ACODE_HOME", "GEMINI_HOME", "OPENCODE_HOME", "XDG_DATA_HOME",
    "TOKENTRACKER_DEVICE_TOKEN", "TOKENTRACKER_OPENCLAW_HOME", "TOKENTRACKER_OPENCLAW_AGENT_ID",
    "TOKENTRACKER_OPENCLAW_PREV_SESSION_ID", "TOKENTRACKER_OPENCLAW_SESSION_KEY",
    "TOKENTRACKER_INSFORGE_BASE_URL", "DSH_HOME", "TOKENTRACKER_DSH_HOME",
  ];
  for (const key of keys) saved[key] = process.env[key];
  try {
    process.env.HOME = home;
    process.env.USERPROFILE = home;
    process.env.CODEX_HOME = path.join(home, ".codex");
    delete process.env.CLAUDE_CONFIG_DIR;
    process.env.CODE_HOME = path.join(home, ".code");
    process.env.TOKENTRACKER_ACODE_HOME = path.join(home, ".acode");
    process.env.GEMINI_HOME = path.join(home, ".gemini");
    process.env.OPENCODE_HOME = path.join(home, ".opencode");
    process.env.XDG_DATA_HOME = path.join(home, ".local", "share");
    process.env.TOKENTRACKER_OPENCLAW_HOME = path.join(home, ".openclaw");
    delete process.env.TOKENTRACKER_OPENCLAW_AGENT_ID;
    delete process.env.TOKENTRACKER_OPENCLAW_PREV_SESSION_ID;
    delete process.env.TOKENTRACKER_OPENCLAW_SESSION_KEY;
    delete process.env.TOKENTRACKER_DEVICE_TOKEN;
    delete process.env.TOKENTRACKER_INSFORGE_BASE_URL;
    delete process.env.DSH_HOME;
    delete process.env.TOKENTRACKER_DSH_HOME;
    return await fn(home);
  } finally {
    for (const key of keys) {
      if (saved[key] === undefined) delete process.env[key];
      else process.env[key] = saved[key];
    }
    await fs.rm(home, { recursive: true, force: true });
  }
}

async function countReaddir(fn, predicate = () => true) {
  const realReaddir = fs.readdir;
  let count = 0;
  fs.readdir = async function countedReaddir(target, ...args) {
    if (predicate(String(target))) count += 1;
    return realReaddir.call(this, target, ...args);
  };
  try {
    await fn();
    return count;
  } finally {
    fs.readdir = realReaddir;
  }
}

async function readQueue(home) {
  return fs.readFile(path.join(home, ".tokentracker", "tracker", "queue.jsonl"), "utf8");
}

async function readCursors(home) {
  return JSON.parse(await fs.readFile(path.join(home, ".tokentracker", "tracker", "cursors.json"), "utf8"));
}

function latestTotalsByBucket(queueText, source) {
  const byKey = new Map();
  for (const line of queueText.trim().split("\n").filter(Boolean)) {
    const row = JSON.parse(line);
    if (row.source !== source) continue;
    byKey.set(`${row.source}|${row.model}|${row.hour_start}`, row.total_tokens);
  }
  let sum = 0;
  for (const value of byKey.values()) sum += Number(value || 0);
  return { byKey, sum };
}

const under = (root) => (target) => target === root || target.startsWith(`${root}${path.sep}`);

test("background auto sync scans Codex archives and caches unchanged archive directories", async () => {
  await withTempSyncEnv(async (home) => {
    const codexHome = process.env.CODEX_HOME;
    await writeCodexRollout(codexHome, "2026-06-30", "019f16bd-1000-7000-8000-aaaaaaaaaaaa", 31);
    await writeArchivedCodexRollout(codexHome, "2026-06-30", "019f16bd-1001-7000-8000-aaaaaaaaaaaa", 47);

    const archiveRoot = path.join(codexHome, "archived_sessions");
    const firstArchiveReads = await countReaddir(
      () => cmdSync(["--auto", "--background"]),
      under(archiveRoot),
    );

    assert.ok(firstArchiveReads > 0);
    const firstQueue = await readQueue(home);
    assert.match(firstQueue, /"source":"codex"/);
    assert.match(firstQueue, /"total_tokens":78/);

    const secondArchiveReads = await countReaddir(
      () => cmdSync(["--auto", "--background"]),
      under(archiveRoot),
    );
    assert.equal(secondArchiveReads, 0);
    assert.equal(await readQueue(home), firstQueue);
  });
});

test("background auto sync includes live and archived Acode sessions with stat-cached inventory", async () => {
  await withTempSyncEnv(async (home) => {
    const acodeHome = process.env.TOKENTRACKER_ACODE_HOME;
    await writeAcodeRollout(acodeHome, "2026-06-30", "019f16bd-1100-7000-8000-aaaaaaaaaaaa", 43);
    await writeArchivedAcodeRollout(acodeHome, "2026-06-30", "019f16bd-1101-7000-8000-aaaaaaaaaaaa", 47);

    const archiveRoot = path.join(acodeHome, "archived_sessions");
    const firstArchiveReads = await countReaddir(
      () => cmdSync(["--auto", "--background"]),
      under(archiveRoot),
    );
    assert.ok(firstArchiveReads > 0);

    const firstQueue = await readQueue(home);
    const rows = firstQueue.trim().split("\n").map(JSON.parse);
    const acodeRows = rows.filter((row) => row.source === "acode");
    assert.equal(acodeRows.length, 1);
    assert.equal(acodeRows[0].model, "xopglm52");
    assert.equal(acodeRows[0].total_tokens, 90);

    const cursors = await readCursors(home);
    assert.equal(cursors.acodeArchiveInventoryCache?.version, 1);
    assert.ok(cursors.acodeArchiveInventoryCache?.dirs?.[archiveRoot]);

    const secondArchiveReads = await countReaddir(
      () => cmdSync(["--auto", "--background"]),
      under(archiveRoot),
    );
    assert.equal(secondArchiveReads, 0);
    assert.equal(await readQueue(home), firstQueue);
  });
});

test("v2 background sync initializes codexArchiveInventoryCache once on upgrade and stays no-op afterward (issue #1336)", async () => {
  await withTempSyncEnv(async (home) => {
    const { STORE_DIRNAME, openCursorStore } = require("../src/lib/cursor-store");
    const codexHome = process.env.CODEX_HOME;
    const trackerDir = path.join(home, ".tokentracker", "tracker");
    const cursorsPath = path.join(trackerDir, "cursors.json");
    const archiveRoot = path.join(codexHome, "archived_sessions");
    await fs.mkdir(archiveRoot, { recursive: true });
    await fs.mkdir(trackerDir, { recursive: true });

    // An existing v2 install from before codexArchiveInventoryCache: the cold
    // scan audit is fresh (codexColdAuditDue === false) and archived_sessions/
    // already exists on disk (empty).
    const nowMs = Date.now();
    await fs.writeFile(
      cursorsPath,
      JSON.stringify({
        version: 1,
        files: {},
        codexHashes: [],
        codexColdScanAudit: {
          version: 1,
          lastFullScanAtMs: nowMs - 60_000,
          lastFullScanAt: new Date(nowMs - 60_000).toISOString(),
          syncsSinceFullScan: 1,
          lastSkippedFiles: 0,
          updatedAt: new Date(nowMs - 60_000).toISOString(),
        },
        migrations: {
          codex_usage_lineage_2026_07_v2: new Date(nowMs - 60_000).toISOString(),
        },
      }) + "\n",
      "utf8",
    );
    const seedStore = await openCursorStore({ trackerDir, cursorsPath, forceV2: true });
    await seedStore.commit();

    // First background sync after upgrade: initializes codexArchiveInventoryCache.
    const firstDiagnostics = {};
    const firstReads = await countReaddir(
      () => cmdSync(["--auto", "--background"], { diagnostics: firstDiagnostics }),
      under(archiveRoot),
    );
    assert.equal(firstReads, 1);
    assert.equal(firstDiagnostics.cursor_commits, 1);

    const manifestPath = path.join(trackerDir, STORE_DIRNAME, "manifest.json");
    const manifestAfterInit = await fs.readFile(manifestPath, "utf8");
    const persistedCore = JSON.parse(await fs.readFile(firstDiagnostics.cursor_path, "utf8"));
    assert.equal(persistedCore.codexArchiveInventoryCache?.version, 1);
    assert.ok(persistedCore.codexArchiveInventoryCache?.dirs?.[archiveRoot]);

    // Second unchanged background sync: 0 readdir on the archive tree.
    const secondDiagnostics = {};
    const secondReads = await countReaddir(
      () => cmdSync(["--auto", "--background"], { diagnostics: secondDiagnostics }),
      under(archiveRoot),
    );
    assert.equal(secondReads, 0);
    assert.equal(secondDiagnostics.cursor_commits, 0);
    assert.equal(secondDiagnostics.cursor_bytes, 0);
    assert.equal(await fs.readFile(manifestPath, "utf8"), manifestAfterInit);
  });
});

test("background sync captures Acode sessions moved or archived between syncs without double counting (issue #1336)", async () => {
  await withTempSyncEnv(async (home) => {
    const acodeHome = process.env.TOKENTRACKER_ACODE_HOME;
    const uuidA = "019f16bd-ac0d-7000-8000-aaaaaaaaaaaa";
    const liveDirA = path.join(acodeHome, "sessions", "2026", "06", "30");
    await fs.mkdir(liveDirA, { recursive: true });
    const fileNameA = `rollout-2026-06-30T10-00-00-${uuidA}.jsonl`;
    const livePathA = path.join(liveDirA, fileNameA);
    const modelLine = JSON.stringify({
      type: "turn_context",
      timestamp: "2026-06-30T10:00:00.000Z",
      payload: { model: "xopglm52" },
    });
    await fs.writeFile(
      livePathA,
      `${modelLine}\n${tokenCountDeltaLine({ ts: "2026-06-30T10:01:00.000Z", lastTokens: 1000, totalTokens: 1000 })}\n`,
      "utf8",
    );

    await cmdSync(["--auto", "--background"]);
    assert.equal(latestTotalsByBucket(await readQueue(home), "acode").sum, 1000);

    // Move Session A to archived_sessions/ with +5,000 new tokens, and archive
    // a new Session B (2,000 tokens) directly into archived_sessions/.
    const archiveRoot = path.join(acodeHome, "archived_sessions");
    await fs.mkdir(archiveRoot, { recursive: true });
    await fs.appendFile(
      livePathA,
      `${tokenCountDeltaLine({ ts: "2026-06-30T10:05:00.000Z", lastTokens: 5000, totalTokens: 6000 })}\n`,
      "utf8",
    );
    const archivedPathA = path.join(archiveRoot, fileNameA);
    await fs.rename(livePathA, archivedPathA);

    const uuidB = "019f16bd-ac0d-7000-8000-bbbbbbbbbbbb";
    const archivedPathB = path.join(archiveRoot, `rollout-2026-04-01T08-00-00-${uuidB}.jsonl`);
    await fs.writeFile(
      archivedPathB,
      [
        JSON.stringify({
          type: "turn_context",
          timestamp: "2026-04-01T08:00:00.000Z",
          payload: { model: "xopglm52" },
        }),
        tokenCountDeltaLine({ ts: "2026-04-01T08:05:00.000Z", lastTokens: 2000, totalTokens: 2000 }),
      ].join("\n") + "\n",
      "utf8",
    );

    const oldMtime = new Date("2025-02-01T00:00:00.000Z");
    await fs.utimes(archivedPathA, oldMtime, oldMtime);
    await fs.utimes(archivedPathB, oldMtime, oldMtime);
    const futureDirTime = new Date(Date.now() + 2000);
    await fs.utimes(archiveRoot, futureDirTime, futureDirTime);

    await cmdSync(["--auto", "--background"]);
    const queueAfterSync2 = await readQueue(home);
    const acodeTotals = latestTotalsByBucket(queueAfterSync2, "acode");
    assert.equal(acodeTotals.byKey.get("acode|xopglm52|2026-06-30T10:00:00.000Z"), 6000);
    assert.equal(acodeTotals.byKey.get("acode|xopglm52|2026-04-01T08:00:00.000Z"), 2000);
    assert.equal(acodeTotals.sum, 8000);

    // Consecutive unchanged background syncs: 0 readdir on archived_sessions/, idempotent.
    for (let run = 0; run < 2; run += 1) {
      const reads = await countReaddir(() => cmdSync(["--auto", "--background"]), under(archiveRoot));
      assert.equal(reads, 0);
      assert.equal(await readQueue(home), queueAfterSync2);
    }
  });
});

// Fork addition: the Codex counterpart of the case above. Codex is the tool
// this fork's background sync exists for, and the fix's dedup branch in
// parseRolloutIncremental keys on the archived_sessions/ path segment.
test("background sync captures Codex sessions moved or archived between syncs without double counting (issue #1336)", async () => {
  await withTempSyncEnv(async (home) => {
    const codexHome = process.env.CODEX_HOME;
    const uuidA = "019f16bd-c0de-7000-8000-aaaaaaaaaaaa";
    const liveDirA = path.join(codexHome, "sessions", "2026", "06", "30");
    await fs.mkdir(liveDirA, { recursive: true });
    const fileNameA = `rollout-2026-06-30T10-00-00-${uuidA}.jsonl`;
    const livePathA = path.join(liveDirA, fileNameA);
    await fs.writeFile(
      livePathA,
      `${tokenCountDeltaLine({ ts: "2026-06-30T10:01:00.000Z", lastTokens: 1000, totalTokens: 1000 })}\n`,
      "utf8",
    );

    await cmdSync(["--auto", "--background"]);
    assert.equal(latestTotalsByBucket(await readQueue(home), "codex").sum, 1000);

    // Session A grows by 5,000 tokens and is then moved into the archive; a new
    // Session B lands in the archive directly.
    const archiveRoot = path.join(codexHome, "archived_sessions");
    await fs.mkdir(archiveRoot, { recursive: true });
    await fs.appendFile(
      livePathA,
      `${tokenCountDeltaLine({ ts: "2026-06-30T10:05:00.000Z", lastTokens: 5000, totalTokens: 6000 })}\n`,
      "utf8",
    );
    const archivedPathA = path.join(archiveRoot, fileNameA);
    await fs.rename(livePathA, archivedPathA);

    const uuidB = "019f16bd-c0de-7000-8000-bbbbbbbbbbbb";
    await fs.writeFile(
      path.join(archiveRoot, `rollout-2026-04-01T08-00-00-${uuidB}.jsonl`),
      `${tokenCountDeltaLine({ ts: "2026-04-01T08:05:00.000Z", lastTokens: 2000, totalTokens: 2000 })}\n`,
      "utf8",
    );

    const oldMtime = new Date("2025-02-01T00:00:00.000Z");
    await fs.utimes(archivedPathA, oldMtime, oldMtime);

    await cmdSync(["--auto", "--background"]);
    const queueAfterSync2 = await readQueue(home);
    const codexTotals = latestTotalsByBucket(queueAfterSync2, "codex");
    assert.equal(codexTotals.byKey.get("codex|unknown|2026-06-30T10:00:00.000Z"), 6000);
    assert.equal(codexTotals.byKey.get("codex|unknown|2026-04-01T08:00:00.000Z"), 2000);
    assert.equal(codexTotals.sum, 8000);

    for (let run = 0; run < 2; run += 1) {
      const reads = await countReaddir(() => cmdSync(["--auto", "--background"]), under(archiveRoot));
      assert.equal(reads, 0);
      assert.equal(await readQueue(home), queueAfterSync2);
    }
  });
});

test("background sync scans scanRoots.codex archived_sessions and bypasses cache when 24h audit is due (issue #1336)", async () => {
  await withTempSyncEnv(async (home) => {
    const trackerDir = path.join(home, ".tokentracker", "tracker");
    const extraCodexRoot = path.join(home, "extra-codex-profile");
    const extraArchiveRoot = path.join(extraCodexRoot, "archived_sessions");
    await fs.mkdir(trackerDir, { recursive: true });
    await fs.mkdir(extraArchiveRoot, { recursive: true });
    await fs.writeFile(
      path.join(trackerDir, "config.json"),
      JSON.stringify({ scanRoots: { codex: [extraCodexRoot] } }) + "\n",
      "utf8",
    );

    const uuid = "019f16bd-e77a-7000-8000-cccccccccccc";
    await fs.writeFile(
      path.join(extraArchiveRoot, `rollout-2026-05-15T12-00-00-${uuid}.jsonl`),
      `${tokenCountDeltaLine({ ts: "2026-05-15T12:05:00.000Z", lastTokens: 1234, totalTokens: 1234 })}\n`,
      "utf8",
    );

    await cmdSync(["--auto", "--background"]);
    const firstQueue = await readQueue(home);
    assert.equal(latestTotalsByBucket(firstQueue, "codex").sum, 1234);

    // Unchanged repeat background sync uses the cached inventory (0 readdir).
    const cachedReads = await countReaddir(() => cmdSync(["--auto", "--background"]), under(extraArchiveRoot));
    assert.equal(cachedReads, 0);
    assert.equal(await readQueue(home), firstQueue);

    // Expire codexColdScanAudit (>24h ago): the daily safety net bypasses the
    // archive directory cache without duplicating tokens.
    const cursorsPath = path.join(trackerDir, "cursors.json");
    const cursors = JSON.parse(await fs.readFile(cursorsPath, "utf8"));
    cursors.codexColdScanAudit.lastFullScanAtMs = Date.now() - 25 * 60 * 60 * 1000;
    await fs.writeFile(cursorsPath, JSON.stringify(cursors) + "\n", "utf8");

    const auditReads = await countReaddir(() => cmdSync(["--auto", "--background"]), under(extraArchiveRoot));
    assert.ok(auditReads > 0, "24h codexColdAuditDue safety net must bypass archive inventory cache");
    assert.equal(await readQueue(home), firstQueue, "24h audit rescan must remain idempotent");
  });
});
