import { describe, expect, it } from "vitest";
import {
  DEFAULT_MENU_BAR_ITEMS,
  FALLBACK_MENU_BAR_ITEMS,
  MENU_BAR_NONE_ID,
  RETIRED_MENU_BAR_ITEM_IDS,
  normalizeMenuBarItems,
} from "./menu-bar-display.js";

describe("normalizeMenuBarItems", () => {
  it("keeps the default Token + Cost display when no valid selection exists", () => {
    expect(normalizeMenuBarItems(null)).toEqual(DEFAULT_MENU_BAR_ITEMS);
    expect(normalizeMenuBarItems(["unknown"])).toEqual(DEFAULT_MENU_BAR_ITEMS);
  });

  it("deduplicates, filters unknown ids, and preserves order", () => {
    expect(normalizeMenuBarItems(["claude7d", "todayCost", "claude7d", "missing"])).toEqual([
      "claude7d",
      "todayCost",
    ]);
  });

  it("keeps Codex Spark selections when the native bridge has not provided items", () => {
    expect(normalizeMenuBarItems(["codexSpark5h", "codexSpark7d"])).toEqual([
      "codexSpark5h",
      "codexSpark7d",
    ]);
  });

  it("caps selections to the native menu bar width limit", () => {
    const ids = FALLBACK_MENU_BAR_ITEMS.map((item) => item.id);
    expect(normalizeMenuBarItems(ids, FALLBACK_MENU_BAR_ITEMS, 3)).toEqual(ids.slice(0, 3));
  });

  it("keeps the 'none' sentinel in either slot and allows it in both (issue 379)", () => {
    expect(normalizeMenuBarItems(["claude5h", MENU_BAR_NONE_ID])).toEqual([
      "claude5h",
      MENU_BAR_NONE_ID,
    ]);
    expect(normalizeMenuBarItems([MENU_BAR_NONE_ID, MENU_BAR_NONE_ID])).toEqual([
      MENU_BAR_NONE_ID,
      MENU_BAR_NONE_ID,
    ]);
  });

  // Personal fork: Antigravity shows only the Gemini limits.
  it("no longer offers the retired Antigravity Claude limits", () => {
    const offered = FALLBACK_MENU_BAR_ITEMS.map((item) => item.id);
    for (const retired of Object.keys(RETIRED_MENU_BAR_ITEM_IDS)) expect(offered).not.toContain(retired);
    expect(offered).toEqual(expect.arrayContaining(["antigravityGeminiWeekly", "antigravityGemini5h"]));
  });

  it("keeps a slot saved for a retired Antigravity Claude limit on the Gemini limit of the same period", () => {
    expect(normalizeMenuBarItems(["antigravityClaudeWeekly", "antigravityClaude5h"])).toEqual([
      "antigravityGeminiWeekly",
      "antigravityGemini5h",
    ]);
    // The same period saved in both slots collapses to one.
    expect(normalizeMenuBarItems(["antigravityClaudeWeekly", "antigravityGeminiWeekly"])).toEqual([
      "antigravityGeminiWeekly",
    ]);
    // Only a limit the native side actually offers survives the mapping.
    const offered = FALLBACK_MENU_BAR_ITEMS.filter((item) => item.id !== "antigravityGemini5h");
    expect(normalizeMenuBarItems(["antigravityClaude5h", "todayCost"], offered)).toEqual(["todayCost"]);
  });
});
