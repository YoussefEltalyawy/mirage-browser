import type { Action } from "./ipc";

/** Mirrors `browser::shortcut` in Rust (which handles keys while a page has focus). */
export function shortcut(e: KeyboardEvent): Action | null {
  if (!e.ctrlKey || e.altKey || e.metaKey) return null;
  const k = e.key.toLowerCase();
  if (k === "tab") return { type: e.shiftKey ? "prevTab" : "nextTab" };
  if (e.shiftKey) return null;
  if (k === "t") return { type: "newTab" };
  if (k === "k") return { type: "commandBar" };
  if (k === "l") return { type: "focusOmnibox" };
  if (k === "w") return { type: "closeTab" };
  if (k === "s") return { type: "toggleSidebar" };
  if (k >= "1" && k <= "8") return { type: "selectIndex", index: Number(k) - 1 };
  if (k === "9") return { type: "selectLast" };
  return null;
}
