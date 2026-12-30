// Fork guard for the macOS display-off ("sync-only") refresh tier.
//
// Upstream c57bdfd0 keeps the periodic loop alive while the Mac is awake with
// the display off or the screen locked, but narrows it to the local sync. The
// personal edition has no cloud upload in that loop and no quota polling to
// protect a provider budget from, so two fork rules ride on top of it and must
// survive later upstream merges:
//   1. display-off ticks stay on the 5-minute cadence and only ever ask the
//      embedded server for a local sync — never for limits, summaries,
//      subscriptions or a health check;
//   2. a sync that keeps failing is logged, exactly like the visible-mode sync
//      paths have logged since 1.5.23 (collection can otherwise stop with the
//      app still looking healthy).
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");

const root = path.join(__dirname, "..");
const read = (...parts) => fs.readFileSync(path.join(root, ...parts), "utf8");

function syncOnlyBody(viewModel) {
  const match = viewModel.match(/private func syncOnlyInBackground\(\) async \{[\s\S]*?\n    \}/);
  assert.ok(match, "syncOnlyInBackground() must be defined in DashboardViewModel.swift");
  return match[0];
}

test("display-off ticks keep the 5-minute cadence and only ask for a local sync", () => {
  const policy = read("TokenTrackerBar", "TokenTrackerBar", "Models", "BackgroundRefreshPolicy.swift");
  const viewModel = read("TokenTrackerBar", "TokenTrackerBar", "ViewModels", "DashboardViewModel.swift");
  const body = syncOnlyBody(viewModel);

  assert.match(policy, /defaultRefreshInterval: TimeInterval = 300/);
  assert.match(policy, /defaultSyncInterval: TimeInterval = 300/);

  // Exactly one upstream call in the whole body: the local sync.
  assert.deepEqual(body.match(/APIClient\.shared\.\w+/g), ["APIClient.shared.triggerSync"]);
  assert.match(body, /APIClient\.shared\.triggerSync\(auto: true\)/);
  for (const surface of [
    "checkServerHealth",
    "fetchUsageLimits",
    "fetchSubscriptions",
    "fetchSummary",
    "fetchSummaryWithSource",
    "fetchDaily",
    "fetchHeatmap",
    "fetchModelBreakdown",
    "fetchProjectUsage",
    "refreshUsageLimits",
    "refreshSubscriptions",
    "refreshHiddenData",
    "loadMenuBarSummaries",
    "loadAll",
    "syncThenRefreshHidden",
  ]) {
    assert.doesNotMatch(body, new RegExp(`\\b${surface}\\b`), `display-off sync must not reach ${surface}()`);
  }

  // The periodic loop leaves the tick right after that one call: nothing else
  // in the loop body runs while the display is off.
  assert.match(
    viewModel,
    /if self\.backgroundRefreshMode == \.syncOnly \{\s*if shouldSync \{\s*await self\.syncOnlyInBackground\(\)\s*\}\s*continue\s*\}/,
  );

  // A failed sync does not move the "last synced" stamp, so the next tick retries.
  assert.match(body, /if didSync \{\s*lastBackgroundSyncAt = Date\(\)\s*\}/);
});

test("a display-off sync that keeps failing is logged like the visible-mode sync paths", () => {
  const viewModel = read("TokenTrackerBar", "TokenTrackerBar", "ViewModels", "DashboardViewModel.swift");
  const body = syncOnlyBody(viewModel);
  const warning = /logger\.warning\("Background sync request failed: \\\(error\.localizedDescription, privacy: \.public\)"\)/;
  assert.match(body, warning);
  // The two pre-existing sync paths keep theirs.
  const all = viewModel.match(/Self\.logger\.warning\("Background sync request failed:/g) || [];
  assert.equal(all.length, 3);
});
