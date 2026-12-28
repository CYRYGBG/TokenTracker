"use strict";

// Personal fork (2026-12-27): Antigravity's plan carries two quota pools — the
// Gemini models, and a Claude/GPT add-on ("3p") that this user rarely touches.
// The user asked to see the Gemini quota, not the add-on, so the fork publishes
// Antigravity with the Gemini windows in the primary/secondary slots that every
// generic surface reads, and never surfaces the 3p windows.
//
// Upstream's engine (fetchAntigravityLimits and its disk cache) keeps
// upstream's own layout — primary/secondary = 3p-*, tertiary/quaternary =
// gemini-* — so upstream code and tests stay untouched. This module is applied
// once, where getUsageLimits assembles its result; it is pure, so a cached
// aggregate can be presented again safely.

// Marks a published Antigravity row. A row that already carries it is returned
// as is: without the marker, "no Gemini window" could mean either an upstream
// Claude-only result or an already-presented row with nothing to show.
const FORK_ANTIGRAVITY_QUOTA_SCOPE = "gemini";

// The remote summary omits the Gemini buckets while the IDE is closed, and the
// 1.5.20–1.5.23 disk cache only holds the Claude/GPT group. Neither may be
// drawn as the quota, so the row says so instead of rendering empty bars.
const FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE =
  "Antigravity did not report Gemini quota. If the IDE is closed, launch it and refresh.";

const WINDOW_SLOTS = ["primary_window", "secondary_window", "tertiary_window", "quaternary_window"];

/**
 * Publish an Antigravity slot in the fork's layout.
 * @param {object|null|undefined} limits Upstream's Antigravity slot.
 * @returns {object|null|undefined} A new object, or the input untouched when
 *   it is not a configured row (hidden-provider and disabled sentinels must
 *   stay byte-identical) or is already presented.
 */
function presentAntigravityQuota(limits) {
  if (!limits || typeof limits !== "object" || Array.isArray(limits)) return limits;
  if (limits.configured !== true || limits.quota_scope === FORK_ANTIGRAVITY_QUOTA_SCOPE) return limits;

  const { error } = limits;
  const base = { configured: true };
  for (const [key, value] of Object.entries(limits)) {
    if (key !== "configured" && key !== "error" && !WINDOW_SLOTS.includes(key)) base[key] = value;
  }
  base.quota_scope = FORK_ANTIGRAVITY_QUOTA_SCOPE;

  if (error) return { ...base, error };
  if (!limits.tertiary_window && !limits.quaternary_window) {
    return { ...base, error: FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE };
  }
  const presented = { ...base, error: null };
  // gemini-weekly → the weekly slot, gemini-5h → the 5h slot.
  if (limits.tertiary_window) presented.primary_window = limits.tertiary_window;
  if (limits.quaternary_window) presented.secondary_window = limits.quaternary_window;
  return presented;
}

module.exports = {
  FORK_ANTIGRAVITY_GEMINI_UNAVAILABLE_MESSAGE,
  FORK_ANTIGRAVITY_QUOTA_SCOPE,
  presentAntigravityQuota,
};
