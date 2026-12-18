import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isAccessTokenReady, resolveAuthAccessToken } from "../lib/auth-token";
import { isMockEnabled } from "../lib/mock-data";
import { getTimeZoneCacheKey } from "../lib/timezone";
import { fetchCloudUsageModelBreakdown, getUsageModelBreakdown } from "../lib/api";
import { isLocalDashboardHost } from "../lib/host-mode";
import { useLatestRequestGuard } from "./use-latest-request-guard";

export function useUsageModelBreakdown({
  baseUrl,
  accessToken,
  guestAllowed = false,
  from,
  to,
  cacheKey,
  timeZone,
  tzOffsetMinutes,
  timeWindow = "",
  accountView = false,
  accountAccessToken = null,
  accountRevision = 0,
  accountViewResolving = false,
  deviceId = null,
}: any = {}) {
  const useCloud = Boolean(accountView && accountAccessToken);
  const scopeKey = useCloud ? "cloud" : timeWindow ? `local.${timeWindow}` : "local";
  const [breakdown, setBreakdown] = useState<any | null>(null);
  const [source, setSource] = useState<string>("edge");
  // `data_revision` the personal fork server stamped this read with; null when
  // unknown (server without stamps, or a cache written without one).
  const [dataRevision, setDataRevision] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mockEnabled = isMockEnabled();
  const tokenReady = isAccessTokenReady(accessToken);
  const cacheAllowed = !guestAllowed;

  const storageKey = useMemo(() => {
    if (!cacheKey) return null;
    const host = safeHost(baseUrl) || "default";
    const tzKey = getTimeZoneCacheKey({ timeZone, offsetMinutes: tzOffsetMinutes });
    return `tokentracker.modelBreakdown.${cacheKey}.${scopeKey}.${host}.${from}.${to}.${tzKey}.${deviceId || "all"}${useCloud || !accountRevision ? "" : `.r${accountRevision}`}`;
  }, [baseUrl, cacheKey, deviceId, from, scopeKey, timeZone, to, tzOffsetMinutes, useCloud, accountRevision]);

  const readCache = useCallback(() => {
    if (!storageKey || typeof window === "undefined") return null;
    try {
      const raw = window.localStorage.getItem(storageKey);
      if (!raw) return null;
      const parsed = JSON.parse(raw);
      if (!parsed || !parsed.breakdown) return null;
      return parsed;
    } catch (_e) {
      return null;
    }
  }, [storageKey]);

  const writeCache = useCallback(
    (payload: any) => {
      if (!storageKey || typeof window === "undefined") return;
      try {
        window.localStorage.setItem(storageKey, JSON.stringify(payload));
      } catch (_e) {
        // ignore write errors
      }
    },
    [storageKey],
  );

  const clearCache = useCallback(() => {
    if (!storageKey || typeof window === "undefined") return;
    try {
      window.localStorage.removeItem(storageKey);
    } catch (_e) {
      // ignore remove errors
    }
  }, [storageKey]);

  const isLocalMode = isLocalDashboardHost();

  const beginRequest = useLatestRequestGuard([
    baseUrl,
    from,
    to,
    scopeKey,
    accessToken,
    accountAccessToken,
    accountRevision,
    deviceId,
    timeZone,
    tzOffsetMinutes,
    timeWindow,
    // Keep auth and scope gates in the request identity so an old provider
    // response cannot repopulate the card after a view transition.
    guestAllowed,
    mockEnabled,
    cacheAllowed,
    accountViewResolving,
    tokenReady,
    isLocalMode,
  ]);

  // Wipe state when the scope flips so the prior buckets don't render
  // while the new fetch is in flight.
  const lastScopeRef = useRef(scopeKey);
  useEffect(() => {
    if (lastScopeRef.current === scopeKey) return;
    lastScopeRef.current = scopeKey;
    setBreakdown(null);
    setSource("edge");
    setDataRevision(null);
    setError(null);
    setLoading(true);
  }, [scopeKey]);

  const refresh = useCallback(async () => {
    const isCurrent = beginRequest();
    const resolvedToken = await resolveAuthAccessToken(accessToken);
    const cloudToken = useCloud ? await resolveAuthAccessToken(accountAccessToken) : null;
    if (!isCurrent()) return;
    if (!resolvedToken && !mockEnabled && !isLocalMode && !useCloud) return;
    if (useCloud && !cloudToken) {
      setError("Your session expired. Please sign in again to view account data.");
      setLoading(false);
      return;
    }
    const tokenForFetch = useCloud ? cloudToken : resolvedToken;
    const breakdownFetcher = useCloud ? fetchCloudUsageModelBreakdown : getUsageModelBreakdown;
    setLoading(true);
    setError(null);
    try {
      const res = await breakdownFetcher({
        baseUrl,
        accessToken: tokenForFetch,
        from,
        to,
        device: deviceId,
        timeZone,
        tzOffsetMinutes,
        ...(timeWindow && !useCloud ? { timeWindow } : {}),
      });
      if (!isCurrent()) return;
      setBreakdown(res || null);
      setSource("edge");
      // The personal fork server stamps the read with the fingerprint of the
      // files it was computed from; the dashboard compares it with the
      // summary's so the headline and the provider cards never show two syncs.
      setDataRevision(stampOf(res));
      if (res && cacheAllowed) {
        writeCache({ breakdown: res, dataRevision: stampOf(res), fetchedAt: new Date().toISOString() });
      } else if (!cacheAllowed) {
        clearCache();
      }
    } catch (e) {
      if (!isCurrent()) return;
      if (cacheAllowed) {
        const cached = readCache();
        if (cached?.breakdown) {
          setBreakdown(cached.breakdown);
          setSource("cache");
          setError(null);
          setDataRevision(cachedStampOf(cached));
        } else {
          setBreakdown(null);
          setSource("edge");
          const err = e as any;
          setError(err?.message || String(err));
          setDataRevision(null);
        }
      } else {
        setBreakdown(null);
        setSource("edge");
        const err = e as any;
        setError(err?.message || String(err));
        setDataRevision(null);
      }
    } finally {
      if (isCurrent()) setLoading(false);
    }
  }, [
    accessToken,
    baseUrl,
    from,
    mockEnabled,
    guestAllowed,
    cacheAllowed,
    readCache,
    timeZone,
    to,
    tokenReady,
    tzOffsetMinutes,
    timeWindow,
    clearCache,
    writeCache,
    isLocalMode,
    useCloud,
    accountAccessToken,
    accountRevision,
    deviceId,
    beginRequest,
  ]);

  useEffect(() => {
    if (accountViewResolving) {
      setLoading(true);
      return;
    }
    if (!tokenReady && !guestAllowed && !mockEnabled && !isLocalMode && !useCloud) {
      setBreakdown(null);
      setSource("edge");
      setDataRevision(null);
      setError(null);
      setLoading(false);
      return;
    }
    if (!cacheAllowed) {
      clearCache();
      setBreakdown(null);
      setSource("edge");
      setDataRevision(null);
      setError(null);
    } else {
      const cached = readCache();
      if (cached?.breakdown) {
        setBreakdown(cached.breakdown);
        setSource("cache");
        setDataRevision(cachedStampOf(cached));
        setError(null);
      } else {
        // Provider cards must never keep the previous range's breakdown.
        setBreakdown(null);
        setSource("edge");
        setDataRevision(null);
        setError(null);
      }
    }
    setLoading(true);
    refresh();
  }, [
    accessToken,
    mockEnabled,
    readCache,
    refresh,
    tokenReady,
    guestAllowed,
    cacheAllowed,
    clearCache,
    isLocalMode,
    accountViewResolving,
  ]);

  const normalizedSource = mockEnabled ? "mock" : source;

  return {
    breakdown,
    dataRevision,
    source: normalizedSource,
    loading,
    error,
    refresh,
  };
}

// `data_revision` as the personal fork server stamps it on usage reads.
function stampOf(value: any): string | null {
  const revision = value?.data_revision;
  return typeof revision === "string" && revision ? revision : null;
}

function cachedStampOf(cached: any): string | null {
  const revision = cached?.dataRevision ?? stampOf(cached?.breakdown);
  return typeof revision === "string" && revision ? revision : null;
}

function safeHost(baseUrl: any) {
  try {
    const url = new URL(baseUrl);
    return url.host;
  } catch (_e) {
    return null;
  }
}
