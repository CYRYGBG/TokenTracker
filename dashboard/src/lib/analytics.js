export function resolveAnalyticsShell(){if (typeof window === "undefined") return "local"; const h = window.location.hostname; if (h === "localhost" || h === "127.0.0.1" || h.endsWith(".localhost")) return "cli-localhost"; return "local";}
export function initAnalytics(){}
