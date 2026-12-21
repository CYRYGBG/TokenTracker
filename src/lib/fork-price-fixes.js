// A frozen estimate is authoritative for its record: a later price-table
// change must not rewrite history (fork-costs.js, fork-view.js). That holds
// only when the first estimate used a usable rate. Two kinds of record never
// did, and get exactly one fresh estimate:
//   unpriced  — the model had no rate when the record was first seen and has
//               one now (a rate was added, or the user set one);
//   corrected — the model resolved to another model's rate through a fuzzy
//               match until its official rate was added.
// Every other record keeps its first estimate.
const CORRECTIONS = [
  {
    // Upstream #1319: GLM-5.4 matched the GLM-5 row and GLM-5.3-FlashX the
    // GLM-5.3-Flash row before their official rates existed.
    id: "2026-12-21-official-glm-rates",
    models: /^glm-5\.4(?:-|$)|^glm-5\.3-flashx(?:-|$)/,
  },
];

function modelKey(model) {
  return String(model || "").trim().toLowerCase().split(/[\\/]/).pop();
}
// Ids of the corrections that apply to any of these model names.
function correctionIds(models) {
  const keys = (Array.isArray(models) ? models : [models]).map(modelKey);
  return CORRECTIONS.filter((correction) => keys.some((key) => correction.models.test(key))).map((correction) => correction.id);
}
function hasRate(pricing, row) {
  return pricing.getModelPricingInfo(row.model, row).status === "priced";
}
// Ledger: does a saved basis entry need one fresh estimate?
function ledgerPending(saved, row, pricing) {
  if (!saved) return false;
  const applied = Array.isArray(saved.fixes) ? saved.fixes : [];
  if (correctionIds(row.model).some((id) => !applied.includes(id))) return true;
  // Entries written before the `priced` flag existed only reveal a missing
  // rate through a zero estimate. The rate lookup runs just for them.
  const lackedRate = saved.priced === undefined ? saved.cost === 0 : saved.priced === false;
  return lackedRate && hasRate(pricing, row);
}
function ledgerMark(saved, row, pricing) {
  return {
    priced: hasRate(pricing, row),
    fixes: [...new Set([...(Array.isArray(saved?.fixes) ? saved.fixes : []), ...correctionIds(row.model)])],
  };
}
module.exports = { CORRECTIONS, correctionIds, hasRate, ledgerPending, ledgerMark };
