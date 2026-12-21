// A ledger estimate is frozen when its record is first observed and a later
// price-table change must not rewrite it (fork-costs.js). That rule presumes
// the first estimate used a usable rate. Two kinds of record never did, and
// get exactly one fresh estimate:
//   - unpriced: the model had no rate when the record was first seen and has
//     one now;
//   - corrected: the model resolved to another model's rate through a fuzzy
//     match (GLM-5.4 to GLM-5, GLM-5.3-FlashX to GLM-5.3-Flash) until the
//     official rates arrived.
// Every other record keeps its first estimate, in the ledger and in sessions.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const durable = require("../src/lib/fork-store");
const prefs = require("../src/lib/fork-prefs");
const pricing = require("../src/lib/pricing");
const costs = require("../src/lib/fork-costs");
const view = require("../src/lib/fork-view");

const near = (actual, expected, label) =>
  assert.ok(Math.abs(actual - expected) < 1e-12, `${label}: expected ${expected}, got ${actual}`);
const customPrice = (model, input) => ({ source: "zcode", model, input, output: input * 2, cache_read: 0, cache_write: 0 });
const ledgerRow = (model) => ({
  source: "zcode",
  model,
  hour_start: "2026-10-25T10:00:00Z",
  input_tokens: 1e6,
  output_tokens: 0,
  total_tokens: 1e6,
});
async function temporary(t) {
  const dir = await fs.mkdtemp(path.join(os.tmpdir(), "tt-fork-price-fixes-"));
  t.after(async () => {
    pricing.setCustomPrices([]);
    pricing.resetPricingForTests();
    costs.invalidate(dir);
    for (let attempt = 0; attempt < 6; attempt++) {
      try {
        await fs.rm(dir, { recursive: true, force: true });
        return;
      } catch (error) {
        if (error.code !== "ENOTEMPTY" && error.code !== "ENOENT") throw error;
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    }
  });
  return dir;
}
// A basis as it was written before the official GLM rates existed: the same
// record signature, but the estimate another model's rate produced.
async function seedBasis(dir, row, cost) {
  await costs.capture(dir, [row]);
  const file = path.join(dir, "fork-cost-basis.json");
  const basis = await durable.read(file, {});
  const key = Object.keys(basis).find((k) => k.endsWith(`|${row.model}|${row.hour_start}`));
  assert.ok(key, "the seeded record must have a basis entry");
  delete basis[key].fixes;
  delete basis[key].priced;
  basis[key].cost = cost;
  await durable.write(file, basis);
  costs.invalidate(dir);
}

test("a ledger row first estimated while its model was unpriced is estimated once a rate exists, then frozen", async (t) => {
  const dir = await temporary(t);
  const row = ledgerRow("fixture-late-rate-model");
  assert.equal(pricing.getModelPricingInfo(row.model, { source: "zcode" }).status, "unpriced");
  assert.equal(pricing.computeRowCost((await costs.capture(dir, [row]))[0]), 0);

  pricing.setCustomPrices([customPrice(row.model, 2)]);
  assert.equal(pricing.computeRowCost((await costs.capture(dir, [row]))[0]), 2, "the record gets its first real estimate");

  pricing.setCustomPrices([customPrice(row.model, 9)]);
  assert.equal(pricing.computeRowCost((await costs.capture(dir, [row]))[0]), 2, "and is frozen from then on like any other record");
});

test("GLM-5.4 rows estimated under the GLM-5 rate are re-estimated once at the official rate; other rows are not touched", async (t) => {
  const dir = await temporary(t);
  const glm54 = ledgerRow("GLM-5.4");
  const flashx = ledgerRow("zai/glm-5.3-flashx");
  const control = ledgerRow("GLM-5.3");
  assert.equal(pricing.getModelPricing(glm54.model, { source: "zcode" }).input, 1.4, "the official rate is in place");
  await seedBasis(dir, glm54, 1);
  await seedBasis(dir, flashx, 0.15);
  await seedBasis(dir, control, 0.777);

  const [fixed54, fixedFlashx, untouched] = await costs.capture(dir, [glm54, flashx, control]);
  assert.equal(pricing.computeRowCost(fixed54), 1.4);
  assert.equal(pricing.computeRowCost(fixedFlashx), 0.37);
  assert.equal(pricing.computeRowCost(untouched), 0.777, "a row of another model keeps its first estimate");

  pricing.setCustomPrices([customPrice(glm54.model, 9)]);
  assert.equal(pricing.computeRowCost((await costs.capture(dir, [glm54]))[0]), 1.4, "the corrected estimate is frozen from then on");
});

const usage = (n) => ({ input_tokens: n, cached_input_tokens: 0, output_tokens: 0, reasoning_output_tokens: 0, total_tokens: n });
const stamp = (ms) => new Date(Date.UTC(2026, 6, 2, 0, 0, 0, ms)).toISOString();
const ID_A = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ID_B = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
async function writeRollout(home, id, model) {
  const file = path.join(home, ".codex/sessions/2026/07/02", `rollout-2026-07-02T00-00-00-${id}.jsonl`);
  await fs.mkdir(path.dirname(file), { recursive: true });
  const records = [
    { timestamp: "2026-07-02T00:00:00.000Z", type: "session_meta", payload: { id } },
    { timestamp: stamp(1), type: "turn_context", payload: { model, current_date: "2026-07-02" } },
    { timestamp: stamp(2), type: "event_msg", payload: { type: "token_count", info: { last_token_usage: usage(100), total_token_usage: usage(100) } } },
  ];
  await fs.writeFile(file, records.map((x) => JSON.stringify(x) + "\n").join(""));
}
async function sessionFixture(t, models) {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "tt-fork-price-fixes-sessions-"));
  t.after(() => fs.rm(home, { recursive: true, force: true }));
  const tracker = path.join(home, ".tokentracker-personal", "tracker");
  await fs.mkdir(tracker, { recursive: true });
  await writeRollout(home, ID_A, models.a);
  await writeRollout(home, ID_B, models.b);
  const build = async () => Object.fromEntries((await view.collectSessions(tracker, { home, force: true })).map((row) => [row.session_id, row]));
  return { tracker, build };
}
// History frozen before the correction: rewrite what the durable store keeps.
// A revision written back then describes the same usage without the correction
// mark; the other session merely keeps an older estimate.
async function refreeze(tracker, frozenById) {
  const patch = (row) => {
    const frozen = frozenById[row.session_id];
    if (!frozen) return;
    row.fork_frozen_cost_usd = frozen.cost;
    row.cost_usd = frozen.cost;
    // Same usage, same revision — only without the correction mark that a
    // revision written after the correction carries.
    if (frozen.predatesCorrection) {
      const revision = JSON.parse(row.fork_usage_revision);
      delete revision.price_fixes;
      row.fork_usage_revision = JSON.stringify(revision);
    }
  };
  await durable.update(path.join(tracker, "fork-history", "session-groups.json"), {}, (prior) => {
    for (const rows of Object.values(prior)) for (const row of rows) patch(row);
    return prior;
  });
  await durable.update(path.join(tracker, "fork-history", "sessions.json"), [], (rows) => {
    for (const row of rows) patch(row);
    return rows;
  });
}

test("a session of a corrected model is re-frozen once at the current rate; a session of another model keeps its frozen cost", async (t) => {
  const { tracker, build } = await sessionFixture(t, { a: "glm-5.4", b: "glm-5.3" });
  const first = await build();
  near(first[ID_A].fork_frozen_cost_usd, (100 * 1.4) / 1e6, "current GLM-5.4 cost");
  await refreeze(tracker, {
    [ID_A]: { cost: (100 * 1.0) / 1e6, predatesCorrection: true },
    [ID_B]: { cost: 0.00007 },
  });

  const second = await build();
  near(second[ID_A].fork_frozen_cost_usd, (100 * 1.4) / 1e6, "the session is re-frozen at the official rate");
  assert.equal(second[ID_B].fork_frozen_cost_usd, 0.00007, "another model's session keeps its frozen cost");

  const third = await build();
  near(third[ID_A].fork_frozen_cost_usd, (100 * 1.4) / 1e6, "and stays frozen afterwards");
});

test("a session whose model gains a rate is re-frozen once", async (t) => {
  const { tracker, build } = await sessionFixture(t, { a: "fixture-late-session-model", b: "glm-5.3" });
  const first = await build();
  assert.equal(first[ID_A].fork_frozen_cost_usd, 0, "recorded while unpriced");

  await prefs.append(tracker, "fixture-mac", {
    action: "custom_price_set",
    target: "codex:fixture-late-session-model",
    payload: { source: "codex", model: "fixture-late-session-model", input: 2, output: 4, cache_read: 0, cache_write: 0 },
  });
  const second = await build();
  near(second[ID_A].fork_frozen_cost_usd, (100 * 2) / 1e6, "re-frozen once a rate exists");
  assert.equal(second[ID_A].total_tokens, 100, "the usage itself is unchanged");
});
