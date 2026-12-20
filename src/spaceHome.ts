import { createSignal } from "solid-js";
import type { Bookmark, Space } from "./ipc";
import { showToast } from "./toast";

export const artwork = ["Afterglow", "Horizon", "Orbit", "Tides", "None"] as const;
export const favoriteLimit = 6;

export interface HomePreferences {
  icon: string;
  art: typeof artwork[number];
  minimal: boolean;
  // Only IDs. Bookmark titles and URLs always come from the active profile.
  favorites?: number[];
}

const defaults: HomePreferences = { icon: "", art: "Afterglow", minimal: false };
const prefix = "mirage.home.v1.";
const tourKey = prefix + "tour";
const cache = new Map<string, HomePreferences>();
const [revision, refresh] = createSignal(0);

export function homeKey(space?: Space) {
  if (!space || space.private || space.agent || space.profile?.startsWith("agent-")) return undefined;
  return prefix + (space.profile || "personal") + "." + space.id;
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
export function firstGlyph(value: string) {
  const glyph = graphemes.segment(value.trim()).containing(0)?.segment ?? "";
  return glyph.length <= 24 && !/[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(glyph) ? glyph : "";
}

export function homePreferences(space?: Space): HomePreferences {
  const key = homeKey(space);
  if (!key) return defaults;
  revision();
  const saved = cache.get(key);
  if (saved) return saved;
  let prefs = defaults;
  try {
    const data = JSON.parse(localStorage.getItem(key) ?? "null");
    if (data) {
      prefs = {
        icon: typeof data.icon === "string" ? firstGlyph(data.icon) : "",
        art: artwork.includes(data.art) ? data.art : defaults.art,
        minimal: data.minimal === true,
        favorites: Array.isArray(data.favorites) ? data.favorites.filter(Number.isSafeInteger).slice(0, favoriteLimit) : undefined,
      };
    }
  } catch {
    // Corrupt or unavailable storage should never block opening a Space.
  }
  cache.set(key, prefs);
  return prefs;
}

export function customize(space: Space, patch: Partial<HomePreferences>) {
  const key = homeKey(space);
  if (!key) return;
  const prefs = { ...homePreferences(space), ...patch };
  cache.set(key, prefs);
  refresh((n) => n + 1);
  try {
    localStorage.setItem(key, JSON.stringify(prefs));
  } catch {
    showToast("Home changes will only last in this window.");
  }
}

// Each native window has its own chrome webview.
window.addEventListener("storage", ({ key }) => {
  if (key === null) cache.clear();
  else if (!cache.delete(key)) return;
  refresh((n) => n + 1);
});

let tourShown = false;
export function firstVisit() {
  if (tourShown) return false;
  tourShown = true;
  try {
    if (localStorage.getItem(tourKey)) return false;
    localStorage.setItem(tourKey, "seen");
  } catch {
    // Fall back to showing the tour once for this window.
  }
  return true;
}

export function homeBookmarks(space: Space, profile: string | undefined, items: Bookmark[]) {
  if (!homeKey(space) || profile !== (space.profile ?? "")) return [];
  return items.filter((item) => !item.bookmarklet && /^https?:\/\//i.test(item.url));
}

export function favoriteLinks(items: Bookmark[], ids?: number[]) {
  if (!ids) return items.slice(0, favoriteLimit);
  const links = new Map(items.map((item) => [item.id, item]));
  return ids.flatMap((id) => links.get(id) ?? []);
}
