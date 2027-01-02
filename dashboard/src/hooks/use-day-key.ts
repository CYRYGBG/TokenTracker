import { useCallback, useEffect, useState } from "react";
import { getLocalDayKey } from "../lib/timezone";

type DayKeyOptions = {
  timeZone?: string | null;
  offsetMinutes?: number | null;
  /** Frozen "now" for tests/screenshot mode: disables rollover tracking. */
  now?: Date | null;
};

// The dashboard anchors every request range to "today". Computing that key
// once at mount (a `useMemo` over `new Date()`) freezes the whole page on the
// mount day: the tray app keeps the WebView alive for days, so from/to stop
// advancing, the daily breakdown drops the days after mount, and manual
// refresh re-requests the same stale range (#daily-breakdown stale today).
// Re-check at local midnight, on window focus/visibility catch-up after sleep,
// and on a 1-minute interval for explicit-timezone tests; setting the same
// value is a no-op for React, so re-renders only happen when the local day
// actually rolls over.
export function useDayRollover({ timeZone, offsetMinutes, now }: DayKeyOptions = {}) {
  const isFrozen = now instanceof Date && Number.isFinite(now.getTime());
  const compute = useCallback(
    (dateOverride?: Date) =>
      getLocalDayKey({
        timeZone: timeZone ?? undefined,
        offsetMinutes: offsetMinutes ?? undefined,
        date: isFrozen ? now! : dateOverride || new Date(),
      }),
    [timeZone, offsetMinutes, now, isFrozen],
  );

  const [dayState, setDayState] = useState<{ key: string; changedAt: Date | null }>(() => ({
    key: compute(),
    changedAt: null,
  }));

  useEffect(() => {
    const nextKey = compute();
    setDayState((prev) => (prev.key === nextKey && (!isFrozen || prev.changedAt === null)
      ? prev
      : { key: nextKey, changedAt: isFrozen ? null : prev.changedAt }));
  }, [compute, isFrozen]);

  useEffect(() => {
    if (isFrozen) return undefined;
    let midnightTimer: ReturnType<typeof setTimeout> | undefined;
    const checkDay = () => {
      clearTimeout(midnightTimer);
      const current = new Date();
      const nextKey = compute(current);
      setDayState((prev) => (prev.key === nextKey ? prev : { key: nextKey, changedAt: current }));
      const nextMidnight = new Date(current);
      nextMidnight.setHours(24, 0, 0, 250);
      midnightTimer = setTimeout(checkDay, Math.max(1000, nextMidnight.getTime() - current.getTime()));
    };
    const onVisibilityChange = () => {
      if (typeof document !== "undefined" && document.visibilityState !== "hidden") checkDay();
    };
    checkDay();
    const intervalTimer = setInterval(checkDay, 60_000);
    window.addEventListener("focus", checkDay);
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibilityChange);
    }
    return () => {
      clearTimeout(midnightTimer);
      clearInterval(intervalTimer);
      window.removeEventListener("focus", checkDay);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibilityChange);
      }
    };
  }, [compute, isFrozen]);

  return {
    todayKey: dayState.key,
    effectiveNow: isFrozen ? now! : dayState.changedAt || now || null,
  };
}

export function useDayKey(options: DayKeyOptions = {}) {
  return useDayRollover(options).todayKey;
}
