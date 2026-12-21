// The personal fork ships neither the official Cloudflare worker nor the
// current official edge pricing, so parity between the local matcher and them
// cannot be checked here. Upstream rate tests that only compare against them
// are skipped with this reason; tests that mix local and cloud assertions keep
// their local half.
const fs = require("node:fs");
const path = require("node:path");

const present = fs.existsSync(
  path.join(__dirname, "..", "..", "cloudflare", "worker", "src", "report-pricing.ts"),
);
const skip = present
  ? false
  : "the official Cloudflare worker and edge pricing are not part of this fork";

module.exports = { present, skip };
