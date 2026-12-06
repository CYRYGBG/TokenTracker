// The dashboard headline, its provider cards and the native tray/popover all
// show "today" from separate reads. Each read carries the fingerprint of the
// usage files it was computed from (data_revision), and a stat-only endpoint
// publishes the current fingerprint, so a client re-reads right after a sync
// publishes rows instead of at its own refresh cadence.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const http = require("node:http");
const { createLocalApiHandler } = require("../src/lib/local-api");
const view = require("../src/lib/fork-view");

const DAY = "2026-12-06";
const QUERY = `from=${DAY}&to=${DAY}&device_id=all&tz=Asia/Shanghai&tz_offset_minutes=480`;

async function withServer(run, { personal = true } = {}) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "tt-fork-revision-"));
  const handler = createLocalApiHandler({
    queuePath: path.join(dir, "queue.jsonl"),
    trackerDataDir: dir,
  });
  const server = http.createServer((req, res) => {
    handler(req, res, new URL(req.url || "/", "http://127.0.0.1")).catch((error) => {
      res.writeHead(500, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: String(error && error.message) }));
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const base = `http://127.0.0.1:${server.address().port}`;
  const previousPersonal = process.env.TOKENTRACKER_PERSONAL;
  if (personal) process.env.TOKENTRACKER_PERSONAL = "1";
  else delete process.env.TOKENTRACKER_PERSONAL;
  try {
    await run({ dir, base });
  } finally {
    if (previousPersonal === undefined) delete process.env.TOKENTRACKER_PERSONAL;
    else process.env.TOKENTRACKER_PERSONAL = previousPersonal;
    await new Promise((resolve) => server.close(resolve));
    await fs.rm(dir, { recursive: true, force: true });
  }
}

function bucketRow(total) {
  return {
    source: "zcode", model: "glm", hour_start: `${DAY}T03:00:00.000Z`,
    input_tokens: total, output_tokens: 0, cached_input_tokens: 0,
    cache_creation_input_tokens: 0, reasoning_output_tokens: 0,
    total_tokens: total, billable_total_tokens: total, conversation_count: 1,
  };
}
async function publish(dir, rows, file = "queue.jsonl") {
  const target = path.join(dir, file);
  await fs.mkdir(path.dirname(target), { recursive: true });
  await fs.appendFile(target, rows.map((row) => JSON.stringify(row)).join("\n") + "\n");
}
// queue.jsonl is "latest row per (source, model, hour) wins", so a later
// append for the same bucket rewrites the total rather than adding to it.
async function get(base, endpoint) {
  const response = await fetch(`${base}${endpoint}`);
  assert.equal(response.status, 200, `${endpoint} -> ${response.status}`);
  return response.json();
}
async function reads(base) {
  const [revision, summary, daily, breakdown] = await Promise.all([
    get(base, "/functions/tokentracker-usage-revision"),
    get(base, `/functions/tokentracker-usage-summary?${QUERY}&rolling=1`),
    get(base, `/functions/tokentracker-usage-daily?${QUERY}`),
    get(base, `/functions/tokentracker-usage-model-breakdown?${QUERY}`),
  ]);
  const modelTokens = breakdown.sources
    .flatMap((source) => source.models)
    .reduce((sum, model) => sum + model.totals.total_tokens, 0);
  return {
    revision: revision.revision,
    summaryRevision: summary.data_revision,
    dailyRevision: daily.data_revision,
    breakdownRevision: breakdown.data_revision,
    summaryTokens: summary.totals.total_tokens,
    dailyTokens: daily.data.reduce((sum, row) => sum + row.total_tokens, 0),
    modelTokens,
  };
}

test("usage reads and the revision endpoint describe the same sync", async () => {
  await withServer(async ({ dir, base }) => {
    await publish(dir, [bucketRow(5)]);
    const before = await reads(base);
    assert.equal(before.revision, before.summaryRevision);
    assert.equal(before.revision, before.dailyRevision);
    assert.equal(before.revision, before.breakdownRevision);
    assert.deepEqual(
      [before.summaryTokens, before.dailyTokens, before.modelTokens],
      [5, 5, 5],
    );

    // A sync publishes rows: the endpoint moves, and every read taken with it
    // carries the new fingerprint.
    await publish(dir, [bucketRow(9)]);
    const after = await reads(base);
    assert.notEqual(after.revision, before.revision);
    assert.equal(after.revision, after.summaryRevision);
    assert.equal(after.revision, after.dailyRevision);
    assert.equal(after.revision, after.breakdownRevision);
    assert.deepEqual(
      [after.summaryTokens, after.dailyTokens, after.modelTokens],
      [9, 9, 9],
    );

    // Nothing published: the fingerprint holds still, so a polling client
    // does not re-read.
    assert.equal((await reads(base)).revision, after.revision);
  });
});

test("the fingerprint covers every file the bucket read path consumes", async () => {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "tt-fork-revision-files-"));
  try {
    await fs.mkdir(path.join(dir, "webdav", "imports", "device-a"), { recursive: true });
    await publish(dir, [bucketRow(1)]);
    const put = async (file, content) => {
      await fs.mkdir(path.dirname(path.join(dir, file)), { recursive: true });
      await fs.writeFile(path.join(dir, file), content);
    };
    // The queue is published by appends; the other files are optional and
    // appear once a history snapshot or a device import exists.
    const cases = [
      { file: "queue.jsonl", publish: () => publish(dir, [bucketRow(2)]) },
      { file: "fork-history/wire-buckets.json", publish: () => put("fork-history/wire-buckets.json", JSON.stringify({ rows: [] })), optional: true },
      { file: "webdav/imports/device-a/buckets.json", publish: () => put("webdav/imports/device-a/buckets.json", JSON.stringify({ rows: [] })), optional: true },
      { file: "webdav/imports/device-a/buckets.json.journal", publish: () => put("webdav/imports/device-a/buckets.json.journal", ""), optional: true },
    ];
    for (const { file, publish: write, optional } of cases) {
      const before = await view.revision(dir);
      await write();
      const changed = await view.revision(dir);
      assert.notEqual(changed, before, `${file} must move the fingerprint`);
      assert.equal(await view.revision(dir), changed, `${file} unchanged must hold the fingerprint`);
      if (!optional) continue;
      await fs.rm(path.join(dir, file), { force: true });
      assert.equal(await view.revision(dir), before, `${file} removed restores the fingerprint`);
    }
  } finally {
    await fs.rm(dir, { recursive: true, force: true });
  }
});

test("the revision endpoint publishes nothing but the fingerprint", async () => {
  await withServer(async ({ base }) => {
    const payload = await get(base, "/functions/tokentracker-usage-revision");
    assert.match(String(payload.revision), /^[0-9a-f]{20}$/);
    // Every fork-view response carries the device-scope metadata the dashboard
    // reads; beyond that there is no usage, cost or file content here.
    assert.deepEqual(
      Object.keys(payload).filter((key) => !["machine_id", "device", "partial", "failed_devices"].includes(key)),
      ["revision"],
    );
  });
});

test("the compat read path publishes no fingerprint and stamps nothing", async () => {
  await withServer(async ({ dir, base }) => {
    await publish(dir, [bucketRow(5)]);
    const payload = await get(base, "/functions/tokentracker-usage-revision");
    assert.equal(payload.revision, null);
    const summary = await get(base, `/functions/tokentracker-usage-summary?${QUERY}&rolling=1`);
    assert.equal(summary.data_revision, undefined);
    assert.equal(summary.totals.total_tokens, 5);
  }, { personal: false });
});

test("the offline snapshot view is stamped like every other personal read", async () => {
  // An offline device selects its own snapshot instead of the merged view. In
  // the personal fork that read must still say which sync it describes: a
  // client polling the fingerprint would otherwise take every unstamped read
  // for an unknown one and re-read it forever.
  await withServer(async ({ dir, base }) => {
    await publish(dir, [bucketRow(5)]);
    const { machine_id: machineId } = await get(base, `/functions/tokentracker-usage-summary?${QUERY}&rolling=1`);
    const offlineQuery = QUERY.replace("device_id=all", `device_id=local:${machineId}`);
    const before = await get(base, "/functions/tokentracker-usage-revision");
    const summary = await get(base, `/functions/tokentracker-usage-summary?${offlineQuery}&rolling=1`);
    assert.equal(summary.data_revision, before.revision);
    assert.equal(summary.totals.total_tokens, 5);

    await publish(dir, [bucketRow(9)]);
    const after = await get(base, "/functions/tokentracker-usage-revision");
    assert.notEqual(after.revision, before.revision);
    const moved = await get(base, `/functions/tokentracker-usage-summary?${offlineQuery}&rolling=1`);
    assert.equal(moved.data_revision, after.revision);
  });
});
