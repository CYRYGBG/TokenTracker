import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { getUsageDaily, getUsageSummary } from "../lib/api";
import { useUsageData } from "./use-usage-data";

vi.mock("../lib/api", () => ({
  fetchCloudUsageDaily: vi.fn(async () => ({ from: "2026-12-06", to: "2026-12-06", data: [] })),
  fetchCloudUsageSummary: vi.fn(async () => ({ totals: { total_tokens: 0 }, rolling: null })),
  getUsageDaily: vi.fn(async () => ({ data: [] })),
  getUsageSummary: vi.fn(async () => ({ totals: {} })),
}));
vi.mock("../lib/auth-token", () => ({
  isAccessTokenReady: () => true,
  resolveAuthAccessToken: async (t: any) => t || "test-token",
}));
vi.mock("../lib/mock-data", () => ({ isMockEnabled: () => false }));

const DAY = { from: "2026-12-06", to: "2026-12-06" };
const local = { baseUrl: "http://127.0.0.1:17680", ...DAY, cacheKey: "u1", timeZone: "Asia/Shanghai", tzOffsetMinutes: 480 };
const stamp = (data_revision: string, total_tokens: number) => ({ data_revision, totals: { total_tokens } });
const daily = (data_revision: string, total_tokens: number) => ({
  data_revision,
  data: [{ day: "2026-12-06", total_tokens }],
});

// "Today" on the dashboard is read by two hooks — the headline (this one) and
// the provider cards — on every refresh. The personal fork server stamps each
// read with the fingerprint of the sync it came from (`data_revision`), and a
// refresh arriving while the same read is running must join it: restarting
// discarded the in-flight response, and under a slow server each window focus
// restarted the headline read while the cards kept whatever landed.
describe("useUsageData data revision and in-flight refreshes", () => {
  beforeEach(() => {
    vi.mocked(getUsageDaily).mockReset();
    vi.mocked(getUsageSummary).mockReset();
    try { window.localStorage.clear(); } catch { /* ignore */ }
  });

  it("publishes the fingerprint of the sync its figures were read from", async () => {
    vi.mocked(getUsageDaily).mockResolvedValue(daily("sync-1", 10) as never);
    vi.mocked(getUsageSummary).mockResolvedValue(stamp("sync-1", 10) as never);
    const { result } = renderHook(() => useUsageData({ ...local, includeDaily: true }));
    await waitFor(() => expect(result.current.summary?.total_tokens).toBe(10));
    expect(result.current.dataRevision).toBe("sync-1");
    // The stamp travels with the cached figures, so a restored record still
    // knows which sync it describes.
    const [cacheKey] = Object.keys(window.localStorage);
    expect(cacheKey).toBeTruthy();
    const cached = cacheKey ? window.localStorage.getItem(cacheKey) : null;
    expect(cached).toBeTruthy();
    expect(JSON.parse(cached ?? "").dataRevision).toBe("sync-1");
  });

  it("reports no fingerprint on a server that stamps nothing", async () => {
    vi.mocked(getUsageDaily).mockResolvedValue({ data: [] } as never);
    vi.mocked(getUsageSummary).mockResolvedValue({ totals: { total_tokens: 3 } } as never);
    const { result } = renderHook(() => useUsageData({ ...local, includeDaily: true }));
    await waitFor(() => expect(result.current.summary?.total_tokens).toBe(3));
    expect(result.current.dataRevision).toBeNull();
  });

  it("joins a refresh that arrives while the same read is still running", async () => {
    let finish: (value: any) => void = () => {};
    vi.mocked(getUsageDaily).mockResolvedValue(daily("sync-2", 20) as never);
    vi.mocked(getUsageSummary).mockImplementation(
      () => new Promise((resolve) => { finish = resolve; }) as never,
    );
    const { result } = renderHook(() => useUsageData({ ...local, includeDaily: true }));
    await waitFor(() => expect(getUsageSummary).toHaveBeenCalledTimes(1));

    // Window focus, the refresh button and the auto-refresh all ask while the
    // first read is still waiting on the server.
    let joined: Promise<void> | undefined;
    await act(async () => {
      const first = result.current.refresh();
      const second = result.current.refresh();
      expect(second).toBe(first);
      joined = first;
    });
    expect(getUsageSummary).toHaveBeenCalledTimes(1);

    // The slow read lands once and is published — not discarded by a restart.
    await act(async () => {
      finish(stamp("sync-2", 20));
      await joined;
    });
    expect(result.current.summary?.total_tokens).toBe(20);
    expect(result.current.dataRevision).toBe("sync-2");
  });

  it("starts its own read when the range changes mid-flight", async () => {
    let finishWeek: (value: any) => void = () => {};
    vi.mocked(getUsageDaily).mockImplementation(({ from }: any) =>
      Promise.resolve(daily(`sync-${from}`, from === DAY.from ? 20 : 90)) as never);
    vi.mocked(getUsageSummary).mockImplementation(({ from }: any) => {
      if (from === DAY.from) return Promise.resolve(stamp("sync-2026-12-06", 20)) as never;
      return new Promise((resolve) => { finishWeek = resolve; }) as never;
    });
    const { result, rerender } = renderHook(
      ({ from, to }) => useUsageData({ ...local, from, to, includeDaily: true }),
      { initialProps: { from: "2026-11-30", to: "2026-12-06" } },
    );
    await waitFor(() => expect(getUsageSummary).toHaveBeenCalledTimes(1));
    rerender({ from: DAY.from, to: DAY.to });
    await waitFor(() => expect(result.current.summary?.total_tokens).toBe(20));
    expect(getUsageSummary).toHaveBeenCalledTimes(2);

    // The older range's late answer must not overwrite the day's figures.
    await act(async () => {
      finishWeek(stamp("sync-2026-11-30", 90));
    });
    expect(result.current.summary?.total_tokens).toBe(20);
    expect(result.current.dataRevision).toBe("sync-2026-12-06");
  });

  it("keeps the cached figures' fingerprint when a read fails and the cache takes over", async () => {
    vi.mocked(getUsageDaily).mockResolvedValue(daily("sync-1", 10) as never);
    vi.mocked(getUsageSummary).mockResolvedValue(stamp("sync-1", 10) as never);
    const first = renderHook(() => useUsageData({ ...local, includeDaily: true }));
    await waitFor(() => expect(first.result.current.summary?.total_tokens).toBe(10));
    first.unmount();

    vi.mocked(getUsageDaily).mockRejectedValue(new Error("Load failed") as never);
    const second = renderHook(() => useUsageData({ ...local, includeDaily: true }));
    await waitFor(() => expect(second.result.current.source).toBe("cache"));
    expect(second.result.current.summary?.total_tokens).toBe(10);
    expect(second.result.current.dataRevision).toBe("sync-1");
  });
});
