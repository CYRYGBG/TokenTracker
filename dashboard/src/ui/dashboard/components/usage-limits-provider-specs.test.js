import { describe, expect, it } from "vitest";
import { copy } from "../../../lib/copy";
import { PROVIDER_LIMIT_SPECS } from "./usage-limits-provider-specs.js";

describe("PROVIDER_LIMIT_SPECS.kimi", () => {
  it("labels the third window as monthly and leaves weekly empty for monthly plans", () => {
    const rows = PROVIDER_LIMIT_SPECS.kimi.windows({
      primary_window: null,
      secondary_window: { used_percent: 100 },
      tertiary_window: { used_percent: 7.44 },
    });
    expect(rows.filter((row) => row.window).map(({ key, labelKey }) => [key, copy(labelKey)])).toEqual([
      ["5h", "5h"],
      ["total", "Monthly"],
    ]);
  });
});

describe("PROVIDER_LIMIT_SPECS.antigravity", () => {
  // Personal fork: Antigravity shows only the Gemini quota.
  const windows = (data) => PROVIDER_LIMIT_SPECS.antigravity.windows(data);
  const rows = (data) => windows(data).map(({ key, labelKey, window }) => [key, labelKey, window?.used_percent]);

  it("reads the personal server's rows (quota_scope gemini) and defaults to the weekly window", () => {
    const data = {
      quota_scope: "gemini",
      primary_window: { used_percent: 26 }, // gemini-weekly
      secondary_window: { used_percent: 100 }, // gemini-5h
    };
    expect(rows(data)).toEqual([
      ["gemini-5h", "limits.label.antigravity_gemini_5h", 100],
      ["gemini-weekly", "limits.label.antigravity_gemini_weekly", 26],
    ]);
    expect(PROVIDER_LIMIT_SPECS.antigravity.defaultQuotaKey).toBe("gemini-weekly");
  });

  it("reads an unmarked upstream-layout row from its Gemini slots, never the Claude ones", () => {
    // Upstream's layout (a 1.5.20–1.5.23 server): 3p-* in primary/secondary,
    // gemini-* in tertiary/quaternary.
    const data = {
      primary_window: { used_percent: 89 }, // 3p-weekly
      secondary_window: { used_percent: 0 }, // 3p-5h
      tertiary_window: { used_percent: 60 }, // gemini-weekly
      quaternary_window: { used_percent: 10 }, // gemini-5h
    };
    expect(rows(data)).toEqual([
      ["gemini-5h", "limits.label.antigravity_gemini_5h", 10],
      ["gemini-weekly", "limits.label.antigravity_gemini_weekly", 60],
    ]);
  });

  it("lists no Claude/GPT row from any payload", () => {
    for (const data of [
      { primary_window: { used_percent: 89 }, secondary_window: { used_percent: 0 } },
      { quota_scope: "gemini", primary_window: { used_percent: 0 }, secondary_window: { used_percent: 0 },
        tertiary_window: { used_percent: 89 }, quaternary_window: { used_percent: 18 } },
    ]) {
      expect(JSON.stringify(windows(data)).includes("claude")).toBe(false);
    }
  });

  it("leaves a missing window undefined, so no consumer can render a bar for it", () => {
    expect(windows({ quota_scope: "gemini", primary_window: { used_percent: 26 } }).map(w => [w.key, w.window]))
      .toEqual([["gemini-5h", undefined], ["gemini-weekly", { used_percent: 26 }]]);
    // The row the server sends while the IDE is closed and no Gemini quota was reported.
    expect(windows({ quota_scope: "gemini", error: "Antigravity did not report Gemini quota." }).map(w => w.window))
      .toEqual([undefined, undefined]);
    expect(windows({}).map(w => w.window)).toEqual([undefined, undefined]);
  });
});
