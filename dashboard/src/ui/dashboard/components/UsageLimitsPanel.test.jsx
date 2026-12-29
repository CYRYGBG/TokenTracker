import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { copy, setCopyLocale } from "../../../lib/copy";
import { DE_LOCALE, EN_LOCALE, JA_LOCALE, KO_LOCALE, ZH_CN_LOCALE, ZH_TW_LOCALE } from "../../../lib/locale";
import { saveProviderApiKey } from "../../../lib/api";
import { UsageLimitsPanel } from "./UsageLimitsPanel.jsx";

vi.mock("../../../lib/api", () => ({
  saveProviderApiKey: vi.fn(),
}));

function formatExpiry(iso) {
  return new Intl.DateTimeFormat(EN_LOCALE, {
    month: "numeric",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(new Date(iso));
}

function formatAmount(value) {
  return new Intl.NumberFormat(undefined, {
    minimumFractionDigits: 0,
    maximumFractionDigits: value >= 100 ? 0 : 2,
  }).format(value);
}

function credit(granted_at, expires_at) {
  return { status: "available", reset_type: "weekly", granted_at, expires_at };
}

let getContextSpy;

beforeEach(() => {
  getContextSpy = vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    font: "",
    measureText: (text) => ({ width: String(text).length * 6 }),
  });
  vi.mocked(saveProviderApiKey).mockReset();
  vi.mocked(saveProviderApiKey).mockResolvedValue({
    ok: true,
    configured: true,
    source: "stored",
  });
});

afterEach(() => {
  getContextSpy?.mockRestore();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("UsageLimitsPanel", () => {
  afterEach(() => {
    setCopyLocale(EN_LOCALE);
  });

  it("shows one WorkBuddy row with exact credit amounts on hover and keyboard expansion in Chinese", async () => {
    setCopyLocale(ZH_CN_LOCALE);
    render(<UsageLimitsPanel order={["workbuddy", "workbuddyAi"]}
      displayMode="remaining"
      workbuddy={{ configured: true, plan_label: "Free", primary_window: {
        used_percent: 50.586, used_credits: 252.92999996, limit_credits: 500, remaining_credits: 247.07000004,
      } }}
    />);
    expect(screen.getByRole("button", { name: /^WorkBuddy Free/ })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^WorkBuddy/ })).toHaveLength(1);
    expect(screen.getByRole("tooltip")).toHaveTextContent("已用 252.93 / 500 点额度 · 剩余 247.07");
    expect(screen.getByText("49%")).toBeInTheDocument();
    expect(screen.queryByText("WorkBuddy AI")).not.toBeInTheDocument();
    expect(screen.queryByText(/体验版/)).not.toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole("button", { name: /^WorkBuddy Free/ }), { key: "Enter" });
    await waitFor(() => expect(screen.getByText("已用 252.93 / 500 点额度 · 剩余 247.07")).toBeVisible());


});

  it("shows the ZCode Coding Plan setup hint on auth error and saves a manual API key", async () => {
    const onProviderKeySaved = vi.fn();
    render(
      <UsageLimitsPanel
        zcode={{
          configured: true,
          auth_error: true,
          error: "ZCode 4.x encrypts credentials in the OS keychain and cannot be read automatically.",
        }}
        order={["zcode"]}
        onProviderKeySaved={onProviderKeySaved}
      />,
    );

    expect(screen.getByText("ZCode")).toBeInTheDocument();
    expect(screen.getByText("Connect ZCode Coding Plan")).toBeInTheDocument();
    const input = screen.getByPlaceholderText("Paste API key");
    await fireEvent.change(input, { target: { value: "bigmodel-dedicated-key-123" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Save key" }));
    });

    await vi.waitFor(() => {
      expect(saveProviderApiKey).toHaveBeenCalledWith("zcode", "bigmodel-dedicated-key-123");
    });
    expect(onProviderKeySaved).toHaveBeenCalledTimes(1);
  });

  it("keeps the ZCode stored-key editor collapsed until expanded and clicked", async () => {
    const onProviderKeySaved = vi.fn();
    render(
      <UsageLimitsPanel
        zcode={{
          configured: true,
          error: null,
          plan_kind: "coding-plan",
          plan_label: "Pro",
          credential_source: "stored",
          primary_window: { used_percent: 24, reset_at: "2026-12-03T18:00:00.000Z" },
          secondary_window: { used_percent: 12, reset_at: "2026-12-09T00:00:00.000Z" },
        }}
        order={["zcode"]}
        onProviderKeySaved={onProviderKeySaved}
      />,
    );

    expect(screen.getByText("ZCode Pro")).toBeInTheDocument();
    expect(screen.queryByPlaceholderText("Paste API key")).not.toBeInTheDocument();
    expect(screen.queryByText("Replace API key")).not.toBeInTheDocument();

    fireEvent.click(screen.getByText("ZCode Pro"));
    const replaceBtn = screen.getByRole("button", { name: "Replace API key" });
    expect(screen.queryByPlaceholderText("Paste API key")).not.toBeInTheDocument();

    fireEvent.click(replaceBtn);
    const input = screen.getByPlaceholderText("Paste API key");
    await fireEvent.change(input, { target: { value: "bigmodel-rotated-key-456" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Save key" }));
    });

    await vi.waitFor(() => {
      expect(saveProviderApiKey).toHaveBeenCalledWith("zcode", "bigmodel-rotated-key-456");
    });
    expect(onProviderKeySaved).toHaveBeenCalledTimes(1);
  });

  it("offers a key entry on a connected ZCode card that reads ZCode's own saved key, and saves a manual API key", async () => {
    const onProviderKeySaved = vi.fn();
    // No credential_source: the quota comes from a key ZCode itself left on
    // this computer (legacy config.json), as on Windows installs upgraded
    // from ZCode 3.x. The manual-key entry must still be reachable.
    render(
      <UsageLimitsPanel
        zcode={{
          configured: true,
          error: null,
          plan_kind: "coding-plan",
          plan_label: "Lite",
          primary_window: { used_percent: 5, reset_at: "2026-12-10T15:53:25.000Z" },
          secondary_window: { used_percent: 9, reset_at: "2026-12-14T04:49:53.000Z" },
        }}
        order={["zcode"]}
        onProviderKeySaved={onProviderKeySaved}
      />,
    );

    expect(screen.getByText("ZCode Lite")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use API key" })).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText("Paste API key")).not.toBeInTheDocument();

    fireEvent.click(screen.getByText("ZCode Lite"));
    const useBtn = screen.getByRole("button", { name: "Use API key" });
    expect(screen.queryByRole("button", { name: "Replace API key" })).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText("Paste API key")).not.toBeInTheDocument();

    fireEvent.click(useBtn);
    expect(screen.getByText("Quota is currently read with a key ZCode saved on this computer. Pasting a key here switches to that key instead.")).toBeInTheDocument();
    const input = screen.getByPlaceholderText("Paste API key");
    await fireEvent.change(input, { target: { value: "bigmodel-dedicated-key-789" } });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Save key" }));
    });

    await vi.waitFor(() => {
      expect(saveProviderApiKey).toHaveBeenCalledWith("zcode", "bigmodel-dedicated-key-789");
    });
    expect(onProviderKeySaved).toHaveBeenCalledTimes(1);
  });

  it("keeps only the env notice when ZCode uses ZCODE_API_KEY", () => {
    render(
      <UsageLimitsPanel
        zcode={{
          configured: true,
          error: null,
          plan_kind: "coding-plan",
          plan_label: "Pro",
          credential_source: "env",
          primary_window: { used_percent: 15, reset_at: "2026-12-03T18:00:00.000Z" },
        }}
        order={["zcode"]}
      />,
    );

    fireEvent.click(screen.getByText("ZCode Pro"));
    expect(screen.getByText(/Using ZCODE_API_KEY from the environment/)).toBeInTheDocument();
    // The env value shadows any key saved in the panel, so the collapsed
    // entry must not promise a switch it cannot deliver.
    expect(screen.queryByRole("button", { name: "Replace API key" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use API key" })).not.toBeInTheDocument();
  });

  it("shows the env credential notice when ZCode uses ZCODE_API_KEY", () => {
    render(
      <UsageLimitsPanel
        zcode={{
          configured: true,
          error: null,
          plan_kind: "coding-plan",
          plan_label: "Pro",
          credential_source: "env",
          primary_window: { used_percent: 15, reset_at: "2026-12-03T18:00:00.000Z" },
        }}
        order={["zcode"]}
      />,
    );

    expect(screen.getByText(/Using ZCODE_API_KEY from the environment/)).toBeInTheDocument();
  });
});

it("keeps the named custom service visible through a gateway outage until it is disconnected", () => {
  setCopyLocale(EN_LOCALE);
  const service = { configured: true, plan_label: "Team gateway", primary_window: { used_percent: 25 } };
  const panel = (data) => <UsageLimitsPanel customCredits={data} order={["customCredits"]} />;
  const { rerender } = render(panel(service));
  expect(screen.getByText(/Team gateway/)).toBeInTheDocument();
  rerender(panel({ ...service, provenance: { source: "memory-cache", confidence: "observed", stale: true } }));
  expect(screen.getByText(/Stale/)).toBeInTheDocument();
  expect(screen.getByText("25%")).toBeInTheDocument();
  rerender(panel({ configured: true, plan_label: "Team gateway", error: "Gateway unavailable" }));
  expect(screen.getByText(/Team gateway/)).toBeInTheDocument();
  expect(screen.getByText("Gateway unavailable")).toBeInTheDocument();
  expect(screen.queryByText("25%")).not.toBeInTheDocument();
  rerender(panel({ configured: false }));
  expect(screen.queryByText(/Team gateway/)).not.toBeInTheDocument();
});

it("holds a Codex window that expired while live reads fail with a dash, in both display modes", () => {
  setCopyLocale(EN_LOCALE);
  // Yesterday's reading served after the live read failed: the 5h window has
  // rolled over (dropped by the server, named in `expired_windows`), the weekly
  // one is still valid. Dropping the row read as "no 5h quota on this plan".
  const base = {
    configured: true,
    error: null,
    plan_label: "Plus",
    stale: true,
    secondary_window: { used_percent: 16, limit_window_seconds: 604800, reset_at: "2027-01-04T00:00:00.000Z" },
    provenance: { source: "disk-cache", confidence: "observed", stale: true, captured_at: "2026-12-28T07:32:13.853Z" },
  };
  for (const displayMode of ["used", "remaining"]) {
    const panel = (codex) => <UsageLimitsPanel codex={codex} order={["codex"]} displayMode={displayMode} />;
    const { container, rerender, unmount } = render(panel({ ...base, expired_windows: ["primary_window"] }));
    expect(screen.getByText("Codex Plus")).toBeInTheDocument();
    expect(screen.getByText("Stale")).toBeInTheDocument();
    expect(screen.getByText("5h")).toBeInTheDocument();

    const held = container.querySelectorAll("[data-limit-unavailable]");
    expect(held).toHaveLength(1);
    expect(held[0]).toHaveTextContent("—");
    expect(held[0]).not.toHaveTextContent("%");
    // The still-valid weekly bar is untouched; no percentage is invented for the 5h one.
    expect(screen.getByText(displayMode === "remaining" ? "84%" : "16%")).toBeInTheDocument();
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
    expect(screen.queryByText("100%")).not.toBeInTheDocument();

    // Without the marker (a plan that never reported a 5h window) there is no 5h
    // row at all — and no dash.
    rerender(panel(base));
    expect(screen.queryByText("5h")).not.toBeInTheDocument();
    expect(container.querySelectorAll("[data-limit-unavailable]")).toHaveLength(0);
    unmount();
  }
});
