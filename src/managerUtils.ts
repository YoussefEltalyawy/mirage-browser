import type { DownloadState } from "./ipc";

/** Match all words, in any order, across the user-visible fields. */
export function matchesQuery(query: string, ...fields: string[]) {
  if (!query.trim()) return true;
  const haystack = fields.join(" ").toLowerCase();
  return query.trim().toLowerCase().split(/\s+/).every((word) => haystack.includes(word));
}

/** Preview the host affected by a site reset, or the origin stored for a login. */
export function webSite(input: string): URL | null {
  const site = input.trim();
  if (!site || site.startsWith("/") || site.includes("\\")) return null;
  try {
    const url = new URL(site.includes("://") ? site : "https://" + site);
    if (!["https:", "http:"].includes(url.protocol) || url.username || url.password) return null;
    return url;
  } catch {
    return null;
  }
}

export function clearSiteHost(input: string): string | null {
  const host = webSite(input)?.hostname;
  // The native site data API excludes IP addresses.
  return !host || host.startsWith("[") || /^\d+\.\d+\.\d+\.\d+$/.test(host) ? null : host;
}

export function bookmarkAddress(input: string): string | null {
  const raw = input.trim();
  if (/^javascript:/i.test(raw)) {
    const code = raw.slice("javascript:".length);
    return code && new TextEncoder().encode(code).length <= 256 * 1024 ? raw : null;
  }
  try {
    const url = new URL(raw);
    return ["http:", "https:", "file:", "mirage:"].includes(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}

export function downloadCategory(state: DownloadState) {
  if (state === "inProgress" || state === "paused") return "Active";
  if (state === "completed") return "Completed";
  return "Unfinished";
}
