// A session scan that skipped one unreadable file must not freeze every other
// session in the fork's long-term history: rows that were read in full may
// still grow, while an incomplete scan never revises a durable record downward.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const view = require("../src/lib/fork-view");

const usage = (n) => ({ input_tokens: n, cached_input_tokens: 0, output_tokens: 0, reasoning_output_tokens: 0, total_tokens: n });
const stamp = (ms) => new Date(Date.UTC(2026, 6, 2, 0, 0, 0, ms)).toISOString();
const record = (ms, total) => ({ timestamp: stamp(ms), type: "event_msg", payload: { type: "token_count", info: { last_token_usage: usage(total), total_token_usage: usage(total) } } });
const context = (ms, model) => ({ timestamp: stamp(ms), type: "turn_context", payload: { model, current_date: "2026-07-02" } });
const ID_A = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ID_B = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const ID_C = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

// A closing message that carries no usage: it only moves the session's end.
const trailing = (ms) => ({ timestamp: stamp(ms), type: "event_msg", payload: { type: "agent_message", message: "done" } });
async function writeRollout(home, id, total, extra = []) {
  const file = path.join(home, ".codex/sessions/2026/07/02", `rollout-2026-07-02T00-00-00-${id}.jsonl`);
  await fs.mkdir(path.dirname(file), { recursive: true });
  const records = [{ timestamp: "2026-07-02T00:00:00.000Z", type: "session_meta", payload: { id } }, context(1, "model-a"), record(2, total), ...extra];
  await fs.writeFile(file, records.map((x) => JSON.stringify(x) + "\n").join(""));
  return file;
}
// Bytes that are not a zstd frame: the archive reader refuses it, so the scan
// counts one skipped Codex unit for as long as the file exists.
function unreadableArchive(home) {
  return path.join(home, ".codex/archived_sessions", `rollout-2026-07-02T00-00-00-${ID_C}.jsonl.zst`);
}
async function fixture(t) {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "tt-history-incomplete-"));
  t.after(() => fs.rm(home, { recursive: true, force: true }));
  const tracker = path.join(home, ".tokentracker-personal", "tracker");
  await fs.mkdir(tracker, { recursive: true });
  const build = async () => Object.fromEntries((await view.collectSessions(tracker, { home, force: true })).map((row) => [row.session_id, row]));
  return { home, build };
}

test("an unreadable sibling file does not stop readable sessions from growing in the long-term history", async (t) => {
  const { home, build } = await fixture(t);
  await writeRollout(home, ID_A, 100);
  await writeRollout(home, ID_B, 50);
  await fs.mkdir(path.dirname(unreadableArchive(home)), { recursive: true });
  await fs.writeFile(unreadableArchive(home), Buffer.from("not a zstd frame at all"));
  const first = await build();
  assert.equal(first[ID_A].total_tokens, 100, "a readable session is recorded");
  assert.equal(first[ID_C], undefined, "the unreadable session has no row");

  await writeRollout(home, ID_A, 150);
  const second = await build();
  assert.equal(second[ID_A].total_tokens, 150, "the session that was read in full must follow its source");
  assert.equal(second[ID_B].total_tokens, 50);
  assert.equal(second[ID_C], undefined);
});

test("an incomplete scan never revises a durable record downward; a complete one still does", async (t) => {
  const { home, build } = await fixture(t);
  await writeRollout(home, ID_A, 100);
  assert.equal((await build())[ID_A].total_tokens, 100);

  await fs.mkdir(path.dirname(unreadableArchive(home)), { recursive: true });
  await fs.writeFile(unreadableArchive(home), Buffer.from("not a zstd frame at all"));
  await writeRollout(home, ID_A, 70);
  assert.equal((await build())[ID_A].total_tokens, 100, "a smaller reading from an incomplete scan is not written");

  await fs.rm(unreadableArchive(home));
  assert.equal((await build())[ID_A].total_tokens, 70, "the revised reading lands once nothing was skipped");
});

test("an incomplete scan does not replace a durable record with a reading that ends earlier for the same usage", async (t) => {
  const { home, build } = await fixture(t);
  // Read in full once: the session closes with a message that carries no usage.
  await writeRollout(home, ID_A, 100, [trailing(50)]);
  const whole = (await build())[ID_A];
  assert.equal(whole.total_tokens, 100);
  assert.equal(whole.ended_at, stamp(50));

  // The part of the session after the last usage record is now unreadable, so
  // the scan yields the same usage ending earlier.
  await fs.mkdir(path.dirname(unreadableArchive(home)), { recursive: true });
  await fs.writeFile(unreadableArchive(home), Buffer.from("not a zstd frame at all"));
  await writeRollout(home, ID_A, 100);
  const partial = (await build())[ID_A];
  assert.equal(partial.ended_at, stamp(50), "a reading that ends earlier takes something away from the durable record");
  assert.equal(partial.total_tokens, 100);

  // With nothing skipped the shorter reading is a real revision and lands.
  await fs.rm(unreadableArchive(home));
  assert.equal((await build())[ID_A].ended_at, stamp(2));
});

test("an incomplete scan still records a session that grew without new usage", async (t) => {
  const { home, build } = await fixture(t);
  await fs.mkdir(path.dirname(unreadableArchive(home)), { recursive: true });
  await fs.writeFile(unreadableArchive(home), Buffer.from("not a zstd frame at all"));
  await writeRollout(home, ID_A, 100);
  assert.equal((await build())[ID_A].ended_at, stamp(2));

  await writeRollout(home, ID_A, 100, [trailing(50)]);
  const grown = (await build())[ID_A];
  assert.equal(grown.ended_at, stamp(50), "the same usage ending later still follows the source");
  assert.equal(grown.total_tokens, 100);
});

test("an incomplete scan records a reading that carries more usage even when it ends earlier", async (t) => {
  const { home, build } = await fixture(t);
  await writeRollout(home, ID_A, 100, [trailing(50)]);
  const first = (await build())[ID_A];
  assert.equal(first.ended_at, stamp(50));

  // The usage grew while the part after the last usage record became unreadable.
  await fs.mkdir(path.dirname(unreadableArchive(home)), { recursive: true });
  await fs.writeFile(unreadableArchive(home), Buffer.from("not a zstd frame at all"));
  await writeRollout(home, ID_A, 150);
  const grown = (await build())[ID_A];
  assert.equal(grown.total_tokens, 150, "more usage is never held back by an earlier end time");
  assert.equal(grown.ended_at, stamp(2));
});
