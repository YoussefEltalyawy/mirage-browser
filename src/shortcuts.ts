import type { Action } from "./ipc";

/**
 * Shortcuts while the chrome UI has focus. Mirrors `browser::shortcut` in Rust (used while a page
 * has focus). Reload/back/forward are only needed here: in pages WebView2 handles them natively.
 */
export function shortcut(e: KeyboardEvent): Action | null {
  if (e.metaKey) return null;
  if (e.key === "F5") return { type: "reload" };
  if (e.key === "F3" && !e.ctrlKey && !e.altKey && !e.repeat) {
    return { type: e.shiftKey ? "findPrev" : "findNext" };
  }
  if (e.key === "F11" && !e.ctrlKey && !e.shiftKey && !e.altKey && !e.repeat) {
    return { type: "toggleFullscreen" };
  }
  if (e.altKey && !e.ctrlKey) {
    if (e.key === "ArrowLeft") return { type: "back" };
    if (e.key === "ArrowRight") return { type: "forward" };
    return null;
  }
  if (!e.ctrlKey || e.altKey) return null;
  if (e.code === "Tab") return { type: e.shiftKey ? "prevTab" : "nextTab" };
  if (e.repeat) return null;
  if (e.code === "KeyF" && !e.shiftKey) return { type: "find" };
  if (e.code === "KeyG") return { type: e.shiftKey ? "findPrev" : "findNext" };
  if (e.code === "KeyP" && !e.shiftKey) return { type: "print" };
  if (e.code === "Equal" || (e.code === "NumpadAdd" && !e.shiftKey)) return { type: "zoomIn" };
  if (!e.shiftKey && (e.code === "Minus" || e.code === "NumpadSubtract")) return { type: "zoomOut" };
  if (!e.shiftKey && (e.code === "Digit0" || e.code === "Numpad0")) return { type: "zoomReset" };
  const digit = /^Digit([1-9])$/.exec(e.code);
  if (e.shiftKey) {
    if (digit) return { type: "switchSpaceIndex", index: Number(digit[1]) - 1 };
    if (e.code === "KeyN") return { type: "newPrivateWindow" };
    if (e.code === "KeyC") return { type: "copyUrl" };
    if (e.code === "KeyD") return { type: "toggleEssential" };
    if (e.code === "KeyS") return { type: "screenshot", mode: "region" };
    if (e.code === "KeyO") return { type: "spacesOverview" };
    if (e.code === "Backslash") return { type: "swapSplit" };
    return e.code === "KeyT" ? { type: "reopenClosed" } : null;
  }
  if (digit) return digit[1] === "9" ? { type: "selectLast" } : { type: "selectIndex", index: Number(digit[1]) - 1 };
  switch (e.code) {
    case "KeyT": return { type: "newTab" };
    case "KeyK": return { type: "commandBar" };
    case "KeyL": return { type: "focusOmnibox" };
    case "KeyW": return { type: "closeTab" };
    case "KeyS": return { type: "toggleSidebar" };
    case "KeyR": return { type: "reload" };
    case "KeyD": return { type: "togglePin" };
    case "KeyO": return { type: "openPdf" };
    case "KeyJ": return { type: "downloadsPage" };
    case "KeyH": return { type: "openInternal", url: "mirage://history" };
    case "Backslash": return { type: "splitView" };
    case "KeyN": return { type: "newWindow" };
    default: return null;
  }
}
