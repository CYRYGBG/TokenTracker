import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  LOCAL_USAGE_REFRESH_INTERVAL_MS,
  USAGE_REVISION_POLL_MS,
  startLocalUsageAutoRefresh,
} from "./local-usage-auto-refresh";

function createEventTarget() {
  const listeners = new Map<string, Set<() => void>>();
  return {
    addEventListener: vi.fn((name: string, fn: () => void) => {
      if (!listeners.has(name)) listeners.set(name, new Set());
      listeners.get(name)?.add(fn);
    }),
    removeEventListener: vi.fn((name: string, fn: () => void) => {
      listeners.get(name)?.delete(fn);
    }),
    dispatch(name: string) {
      for (const fn of listeners.get(name) || []) fn();
    },
  };
}

// Every promise the controller chains resolves on a microtask (the refresh
// mock below never waits), so draining the microtask queue settles a trigger.
const settle = async () => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};

// The dashboard's figures carry the fingerprint of the sync they were read
// from. While visible, the dashboard polls the server's current fingerprint and
// re-reads as soon as it moves — whatever delay the interaction timer has
// backed off to — so the headline, the provider cards and the native popover
// show one sync instead of each their own last refresh.
type SetupOptions = Partial<Omit<Parameters<typeof startLocalUsageAutoRefresh>[0], "refresh">> & {
  refresh?: () => Promise<unknown> | unknown;
};

function setup({ watchRevision, refresh = vi.fn(async () => {}), ...options }: SetupOptions = {}) {
  let timerCallback: () => void = () => {};
  let revisionCallback: () => void = () => {};
  const timers: unknown[] = [];
  const windowEvents = createEventTarget();
  const documentEvents = createEventTarget();
  const documentRef = { ...documentEvents, visibilityState: "visible" as DocumentVisibilityState };
  const windowRef = {
    ...windowEvents,
    setInterval: vi.fn((callback: () => void, intervalMs: number) => {
      if (intervalMs === USAGE_REVISION_POLL_MS) revisionCallback = callback;
      else {
        expect(intervalMs).toBe(LOCAL_USAGE_REFRESH_INTERVAL_MS);
        timerCallback = callback;
      }
      timers.push(intervalMs);
      return intervalMs;
    }),
    clearInterval: vi.fn(),
  };
  const controller = startLocalUsageAutoRefresh({
    refresh,
    windowRef: windowRef as never,
    documentRef: documentRef as never,
    ...options,
    ...(watchRevision ? { watchRevision } : {}),
  });
  return {
    controller,
    refresh,
    windowRef,
    documentRef,
    timers,
    poll: async () => {
      revisionCallback();
      await settle();
    },
    tick: async () => {
      timerCallback();
      await settle();
    },
  };
}

describe("startLocalUsageAutoRefresh usage revision watch", () => {
  let now: number;
  beforeEach(() => {
    now = 10_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => now);
  });
  afterEach(() => vi.restoreAllMocks());

  it("re-reads the moment the server's fingerprint moves, and only then", async () => {
    let current = "sync-1";
    let applied = "sync-1";
    const fetchRevision = vi.fn(async () => current);
    const { controller, refresh, poll, tick } = setup({
      refresh: vi.fn(async () => {
        applied = current;
      }),
      watchRevision: { fetchRevision, getAppliedRevision: () => applied },
    });

    // Nothing published: polling costs one stat-only request, no aggregate read.
    await poll();
    expect(fetchRevision).toHaveBeenCalledTimes(1);
    expect(refresh).not.toHaveBeenCalled();

    // A sync publishes rows.
    current = "sync-2";
    await poll();
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(applied).toBe("sync-2");

    // The figures are back on the server's sync: hold.
    await poll();
    expect(refresh).toHaveBeenCalledTimes(1);

    // The interaction timer keeps its own cadence regardless.
    await tick();
    expect(refresh).toHaveBeenCalledTimes(2);
    controller.stop();
  });

  it("re-reads after the timer has backed off, without any interaction", async () => {
    let current = "sync-1";
    let applied = "sync-1";
    const { controller, refresh, poll, tick } = setup({
      refresh: vi.fn(async () => {
        applied = current;
      }),
      watchRevision: { fetchRevision: async () => current, getAppliedRevision: () => applied },
    });
    // The interaction timer has just run; with nobody clicking, its next due
    // point is minutes out. Only the watch can bring the figures up to date.
    await tick();
    expect(refresh).toHaveBeenCalledTimes(1);

    for (let i = 2; i <= 4; i++) {
      now += 8_000;
      current = `sync-${i}`;
      await poll();
      expect(applied).toBe(`sync-${i}`);
      // The watch re-reads at most once per five seconds: a second sync four
      // seconds later waits for the poll after that.
      now += 4_000;
      current = `sync-${i}-late`;
      await poll();
      expect(applied).toBe(`sync-${i}`);
      now += 4_000;
      await poll();
      expect(applied).toBe(`sync-${i}-late`);
    }
    expect(refresh).toHaveBeenCalledTimes(7);
    controller.stop();
  });

  it("keeps the timer cadence on a server that publishes no fingerprint", async () => {
    const { controller, refresh, poll, tick } = setup({
      watchRevision: {
        fetchRevision: async () => null,
        getAppliedRevision: () => null,
      },
    });
    await poll();
    await poll();
    expect(refresh).not.toHaveBeenCalled();
    await tick();
    expect(refresh).toHaveBeenCalledTimes(1);
    controller.stop();
  });

  it("paces itself more slowly while the figures have no known fingerprint", async () => {
    const refresh = vi.fn(async () => {
      // The read never produces figures: the fingerprint stays unknown.
    });
    const { controller, refresh: refreshMock, poll } = setup({
      refresh,
      revisionMinGapMs: 1_000,
      revisionUnknownGapMs: 60_000,
      watchRevision: {
        fetchRevision: async () => "sync-2",
        getAppliedRevision: () => null,
      },
    });
    await poll();
    expect(refreshMock).toHaveBeenCalledTimes(1);
    // A minute of polling: one re-read. The known-fingerprint gap would have
    // allowed about sixty.
    for (let i = 0; i < 12; i++) {
      now += 5_000;
      await poll();
    }
    expect(refreshMock).toHaveBeenCalledTimes(2);
    controller.stop();
  });

  it("does not poll a hidden dashboard and stops with the controller", async () => {
    const fetchRevision = vi.fn(async () => "sync-2");
    const { controller, documentRef, windowRef, timers, poll } = setup({
      watchRevision: { fetchRevision, getAppliedRevision: () => "sync-1" },
    });
    documentRef.visibilityState = "hidden";
    await poll();
    expect(fetchRevision).not.toHaveBeenCalled();

    documentRef.visibilityState = "visible";
    controller.stop();
    await poll();
    expect(fetchRevision).not.toHaveBeenCalled();
    expect(windowRef.setInterval).toHaveBeenCalledTimes(2);
    for (const id of timers) expect(windowRef.clearInterval).toHaveBeenCalledWith(id);
  });

  it("registers no fingerprint timer without a watch", () => {
    const { windowRef } = setup();
    expect(windowRef.setInterval).toHaveBeenCalledTimes(1);
  });

  it("ignores a failed fingerprint request and picks up again on the next poll", async () => {
    let fail = true;
    let applied = "sync-1";
    const { controller, refresh, poll } = setup({
      refresh: vi.fn(async () => {
        applied = "sync-2";
      }),
      watchRevision: {
        fetchRevision: async () => {
          if (fail) throw new Error("old server: 404");
          return "sync-2";
        },
        getAppliedRevision: () => applied,
      },
    });
    await poll();
    expect(refresh).not.toHaveBeenCalled();
    fail = false;
    await poll();
    expect(refresh).toHaveBeenCalledTimes(1);
    controller.stop();
  });
});
