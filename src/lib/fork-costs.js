// Snapshot the first observed estimate for each cumulative ledger record.
// A changed usage record gets a fresh basis; price refresh alone does not.
// A record first estimated without a usable rate is corrected exactly once
// (see fork-price-fixes.js).
const path = require("node:path");
const crypto = require("node:crypto");
const durable = require("./fork-store");
const priceFixes = require("./fork-price-fixes");
const caches = new Map();
async function capture(trackerDir, rows, { reestimate = false } = {}) {
  const cached = caches.get(trackerDir);
  if (!reestimate && cached?.rows === rows) return cached.result;
  const file = path.join(trackerDir, "fork-cost-basis.json");
  // update() keeps the read-transform-commit inside one cross-process lock.
  // Persisting is delegated to update(): it skips the write entirely when the
  // returned basis matches what is already stored.
  let result;
  await durable.update(file, {}, (basis) => {
    const pricing = require("./pricing");
    result = rows.map((row) => {
      if (row.kind) return row;
      if (!reestimate && Number.isFinite(row.fork_estimated_cost_usd))
        return row;
      const key = `${row.device || "local"}|${row.source}|${row.model}|${row.hour_start}`;
      const raw = { ...row };
      delete raw.fork_estimated_cost_usd;
      delete raw.fork_price_version;
      delete raw.fork_price_observed_at;
      const signature = crypto
        .createHash("sha256")
        .update(JSON.stringify(raw))
        .digest("hex");
      const saved = basis[key];
      // A record first estimated without a usable rate is corrected once;
      // everything else keeps the estimate it was frozen with.
      if (reestimate || !saved || saved.signature !== signature || priceFixes.ledgerPending(saved, raw, pricing)) {
        basis[key] = {
          signature,
          cost: pricing.computeRowCost(raw),
          version: pricing.getPricingStatus().version,
          at: new Date().toISOString(),
          ...priceFixes.ledgerMark(saved, raw, pricing),
        };
      }
      return {
        ...row,
        fork_estimated_cost_usd: basis[key].cost,
        fork_price_version: basis[key].version,
        fork_price_observed_at: basis[key].at,
      };
    });
    return basis;
  });
  caches.set(trackerDir, { rows, result });
  return result;
}
function invalidate(trackerDir) {
  caches.delete(trackerDir);
}
module.exports = { capture, invalidate };
