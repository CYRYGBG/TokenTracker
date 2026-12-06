import { adaptiveRefreshDelay } from "./adaptive-refresh";

export const LOCAL_USAGE_REFRESH_INTERVAL_MS = 30_000;

// The personal fork server stamps every usage read with the fingerprint of the
// files it was computed from and publishes the current one from a stat-only
// endpoint. A visible dashboard polls that endpoint and re-reads the aggregates
// as soon as a sync publishes rows, whatever delay the interaction-based timer
// has backed off to: the headline, the provider cards and the native popover
// then show the same sync instead of each their own last refresh.
export const USAGE_REVISION_POLL_MS = 4_000;
export const USAGE_REVISION_MIN_GAP_MS = 5_000;
// A longer gap while the figures on screen have no known fingerprint (a failed
// read, a cache written before stamps), so a persistently failing read cannot
// turn the watch into a tight refresh loop.
export const USAGE_REVISION_UNKNOWN_GAP_MS = 15_000;

type RevisionWatch = {
  /** The server's current fingerprint; null when it publishes none. */
  fetchRevision: () => Promise<string | null | undefined>;
  /** The fingerprint of the figures on screen; null/undefined when unknown. */
  getAppliedRevision: () => string | null | undefined;
};

type AutoRefreshOptions = {
  refresh: () => Promise<unknown> | unknown;
  intervalMs?: number;
  windowRef?: Pick<Window, "setInterval" | "clearInterval" | "addEventListener" | "removeEventListener">;
  documentRef?: Pick<Document, "visibilityState" | "addEventListener" | "removeEventListener">;
  onError?: (error: unknown) => void;
  watchRevision?: RevisionWatch;
  revisionPollMs?: number;
  revisionMinGapMs?: number;
  revisionUnknownGapMs?: number;
};

/**
 * Keep a visible local dashboard current without allowing overlapping reads.
 * Provider parsing is handled by the native server's background sync; this
 * loop only re-reads the resulting local aggregates.
 */
export function startLocalUsageAutoRefresh({
  refresh,
  intervalMs = LOCAL_USAGE_REFRESH_INTERVAL_MS,
  windowRef = window,
  documentRef = document,
  onError = () => {},
  watchRevision,
  revisionPollMs = USAGE_REVISION_POLL_MS,
  revisionMinGapMs = USAGE_REVISION_MIN_GAP_MS,
  revisionUnknownGapMs = USAGE_REVISION_UNKNOWN_GAP_MS,
}: AutoRefreshOptions) {
  let stopped = false;
  let inFlight: Promise<void> | null = null;
  let lastInteractionAt = Date.now();
  let nextDueAt = 0;

  const run = () => {
    if (stopped || documentRef.visibilityState !== "visible") return inFlight;
    if (inFlight) return inFlight;
    const pending = Promise.resolve()
      .then(() => refresh())
      .catch((error) => onError(error))
      .then(() => undefined)
      .finally(() => {
        if (inFlight === pending) inFlight = null;
      });
    inFlight = pending;
    return pending;
  };

  const timer = windowRef.setInterval(() => {
    const now = Date.now();
    if (now < nextDueAt) return;
    nextDueAt = now + adaptiveRefreshDelay({
      visible: documentRef.visibilityState === "visible",
      lastInteractionAt,
      now,
    });
    void run();
  }, intervalMs);
  const handleVisible = () => {
    if (documentRef.visibilityState === "visible") {
      lastInteractionAt = Date.now();
      nextDueAt = 0;
      void run();
    }
  };
  const handleInteraction = () => { lastInteractionAt = Date.now(); };
  windowRef.addEventListener("focus", handleVisible);
  windowRef.addEventListener("pointerdown", handleInteraction);
  windowRef.addEventListener("keydown", handleInteraction);
  documentRef.addEventListener("visibilitychange", handleVisible);

  // One fingerprint request per poll, never overlapping. A server that
  // publishes none (older, or not the personal fork) leaves the timer cadence
  // in charge, exactly as before.
  let revisionCheckInFlight = false;
  let lastRevisionRefreshAt = 0;
  const checkRevision = async () => {
    if (stopped || !watchRevision || revisionCheckInFlight) return;
    if (documentRef.visibilityState !== "visible") return;
    revisionCheckInFlight = true;
    let current: string | null | undefined;
    try {
      current = await watchRevision.fetchRevision();
    } catch (_error) {
      return;
    } finally {
      revisionCheckInFlight = false;
    }
    if (stopped || documentRef.visibilityState !== "visible") return;
    const applied = watchRevision.getAppliedRevision();
    if (typeof current !== "string" || !current || current === applied) return;
    const gap = applied == null ? revisionUnknownGapMs : revisionMinGapMs;
    const now = Date.now();
    if (now - lastRevisionRefreshAt < gap) return;
    lastRevisionRefreshAt = now;
    void run();
  };
  const revisionTimer = watchRevision
    ? windowRef.setInterval(() => { void checkRevision(); }, revisionPollMs)
    : null;

  return {
    run,
    stop() {
      stopped = true;
      windowRef.clearInterval(timer);
      if (revisionTimer != null) windowRef.clearInterval(revisionTimer);
      windowRef.removeEventListener("focus", handleVisible);
      windowRef.removeEventListener("pointerdown", handleInteraction);
      windowRef.removeEventListener("keydown", handleInteraction);
      documentRef.removeEventListener("visibilitychange", handleVisible);
    },
  };
}
