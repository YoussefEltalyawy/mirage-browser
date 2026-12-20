import { createSignal, For, onCleanup, Show } from "solid-js";
import { act, send, type Tab } from "../ipc";
import { activeSplit, activeTab, state, tabById } from "../store";
import SettingsPage from "./Settings";
import { DownloadsPage } from "./Downloads";
import { BookmarksPage } from "./Bookmarks";
import HistoryPage from "./History";
import { IconGlobe, IconSearch } from "./icons";
import { openMenuAt } from "./Menu";
import { saveSplitItem } from "./SavedSplits";

/** Keep in sync with SPLIT_GAP in app/src/state.rs and --split-gap in styles.css. */
const GAP = 8;

function tabTitle(t: Tab): string {
  if (t.title) return t.title;
  try {
    return new URL(t.url).host || t.url;
  } catch {
    return t.url;
  }
}

/** The mirage://split pane: pick a tab or type a URL for the other half. */
function SplitPicker(p: { tab: Tab }) {
  let input!: HTMLInputElement;
  const partner = () => {
    const sp = activeSplit();
    if (!sp) return undefined;
    return tabById(sp.left === p.tab.id ? sp.right : sp.left);
  };
  const candidates = () =>
    state.tabs.filter(
      (t) =>
        !t.essential &&
        t.space === state.currentSpace &&
        t.id !== p.tab.id &&
        t.id !== partner()?.id &&
        t.url !== "mirage://split",
    );
  const submit = () => {
    const v = input.value.trim();
    if (v) act({ type: "navigate", input: v });
  };
  const keydown = (e: KeyboardEvent) => {
    if (e.key === "Enter") submit();
    if (e.key === "Escape") act({ type: "unsplit", id: p.tab.id });
    e.stopPropagation();
  };
  queueMicrotask(() => input?.focus());
  return (
    <div class="split-picker" onPointerDown={() => activeTab()?.id !== p.tab.id && act({ type: "activate", id: p.tab.id })}>
      <div class="split-picker-card">
        <div class="split-picker-field">
          <IconSearch />
          <input
            ref={input}
            class="split-picker-input"
            placeholder="Search or enter URL…"
            onKeyDown={keydown}
          />
        </div>
        <Show when={candidates().length > 0}>
          <div class="split-picker-list">
            <div class="split-picker-heading">Split with a tab</div>
            <For each={candidates()}>
              {(t) => (
                <button class="split-picker-row" onClick={() => act({ type: "splitReplace", replace: p.tab.id, with: t.id })}>
                  <span class="split-picker-icon">
                    <Show when={t.favicon} fallback={<IconGlobe />}>
                      <img src={t.favicon!} alt="" width="16" height="16" draggable={false} />
                    </Show>
                  </span>
                  <span class="split-picker-title">{tabTitle(t)}</span>
                </button>
              )}
            </For>
          </div>
        </Show>
        <button class="split-picker-cancel" onClick={() => act({ type: "unsplit", id: p.tab.id })}>
          Cancel split
        </button>
      </div>
    </div>
  );
}

/** Renders the DOM content of an internal pane (settings / downloads / picker). */
function PaneContent(p: { tab: Tab }) {
  return (
    <Show
      when={!p.tab.url.startsWith("mirage://split")}
      fallback={<SplitPicker tab={p.tab} />}
    >
      <Show
        when={!p.tab.url.startsWith("mirage://downloads")}
        fallback={<DownloadsPage />}
      >
        <Show
          when={!p.tab.url.startsWith("mirage://bookmarks")}
          fallback={<BookmarksPage />}
        >
          <Show
            when={!p.tab.url.startsWith("mirage://history")}
            fallback={<HistoryPage />}
          >
            <SettingsPage url={p.tab.url} />
          </Show>
        </Show>
      </Show>
    </Show>
  );
}

/**
 * The split-view chrome inside `.content`: pane frames (accent on the focused
 * half), internal pages rendered in their pane, and the draggable divider.
 * Native webviews are positioned by the host in the same geometry underneath.
 */
export default function SplitView() {
  let root!: HTMLDivElement;
  const sp = activeSplit;
  const [dragRatio, setDragRatio] = createSignal<number | null>(null);
  const ratio = () => dragRatio() ?? sp()?.ratio ?? 0.5;
  const leftTab = () => {
    const s = sp();
    return s ? tabById(s.left) : undefined;
  };
  const rightTab = () => {
    const s = sp();
    return s ? tabById(s.right) : undefined;
  };
  const internal = (t?: Tab) => !!t && t.url.startsWith("mirage://");
  const isActive = (t?: Tab) => !!t && activeTab()?.id === t.id;
  const pct = () => {
    // Width of the left pane as a fraction of the total width: (usable * ratio) / total
    // with usable = total - GAP. Solved in percent so it scales with the container.
    return `calc((100% - ${GAP}px) * ${ratio()})`;
  };

  const activatePane = (t?: Tab) => {
    if (t && activeTab()?.id !== t.id) act({ type: "activate", id: t.id });
  };

  const dividerDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    el.classList.add("dragging");
    const move = (ev: PointerEvent) => {
      const r = root.getBoundingClientRect();
      const usable = r.width - GAP;
      if (usable <= 2) return;
      const x = ev.clientX - r.left;
      // Divider center follows the pointer: left width = x - half the gap.
      const frac = Math.min(0.8, Math.max(0.2, (x - GAP / 2) / usable));
      setDragRatio(frac);
      send({ kind: "splitRatio", ratio: frac });
    };
    const up = (ev: PointerEvent) => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      el.classList.remove("dragging");
      const r = dragRatio();
      setDragRatio(null);
      if (r != null) act({ type: "setSplitRatio", ratio: r });
      void ev;
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };

  const dividerMenu = (e: MouseEvent | KeyboardEvent) => {
    e.preventDefault();
    const divider = e.currentTarget as HTMLElement;
    const bounds = divider.getBoundingClientRect();
    const keyboard = e instanceof KeyboardEvent || (!e.clientX && !e.clientY);
    const x = keyboard ? bounds.right : e.clientX;
    const y = keyboard ? bounds.top + bounds.height / 2 : e.clientY;
    openMenuAt(x, y, [
      saveSplitItem(keyboard ? divider : undefined),
      { label: "Swap sides", hint: "Ctrl+Shift+\\", onSelect: () => act({ type: "swapSplit" }) },
      { label: "Reset 50 / 50", onSelect: () => act({ type: "setSplitRatio", ratio: 0.5 }) },
      { separator: true },
      { label: "Unsplit", hint: "Ctrl+\\", onSelect: () => act({ type: "unsplit" }) },
    ]);
    if (keyboard) {
      queueMicrotask(() => document.querySelector<HTMLButtonElement>('.menu [role="menuitem"]:enabled')?.focus());
    }
  };

  const dividerKey = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey || e.isComposing) return;
    if (e.key === "Enter" || e.key === " " || (e.key === "F10" && e.shiftKey)) {
      dividerMenu(e);
      return;
    }
    const step = e.shiftKey ? 1 : 5;
    const percent = Math.round(ratio() * 100);
    let next: number;
    switch (e.key) {
      case "ArrowLeft": next = percent - step; break;
      case "ArrowRight": next = percent + step; break;
      case "Home": next = 20; break;
      case "End": next = 80; break;
      default: return;
    }
    e.preventDefault();
    act({ type: "setSplitRatio", ratio: Math.max(20, Math.min(80, next)) / 100 });
  };

  // Escape while dragging the divider is handled by pointercancel; nothing global here.
  onCleanup(() => setDragRatio(null));

  return (
    <Show when={sp() && leftTab() && rightTab()}>
      <div class="split-view" ref={root}>
        {/* left pane */}
        <div
          class="split-pane left"
          classList={{ active: isActive(leftTab()), internal: internal(leftTab()) }}
          style={{ left: 0, width: pct() }}
          data-overlay={internal(leftTab()) ? "" : undefined}
          onPointerDown={() => internal(leftTab()) && activatePane(leftTab())}
        >
          <Show when={internal(leftTab())}>
            <div class="split-pane-content">
              <PaneContent tab={leftTab()!} />
            </div>
          </Show>
        </div>
        {/* right pane */}
        <div
          class="split-pane right"
          classList={{ active: isActive(rightTab()), internal: internal(rightTab()) }}
          style={{ left: `calc(${pct()} + ${GAP}px)`, width: `calc(100% - ${pct()} - ${GAP}px)` }}
          data-overlay={internal(rightTab()) ? "" : undefined}
          onPointerDown={() => internal(rightTab()) && activatePane(rightTab())}
        >
          <Show when={internal(rightTab())}>
            <div class="split-pane-content">
              <PaneContent tab={rightTab()!} />
            </div>
          </Show>
        </div>
        {/* divider */}
        <div
          class="split-divider"
          role="separator"
          tabIndex={0}
          aria-label="Left pane width"
          aria-orientation="vertical"
          aria-valuemin={20}
          aria-valuemax={80}
          aria-valuenow={Math.round(ratio() * 100)}
          aria-valuetext={`${Math.round(ratio() * 100)}% left, ${100 - Math.round(ratio() * 100)}% right`}
          onKeyDown={dividerKey}
          data-overlay
          style={{ left: pct() }}
          onPointerDown={dividerDown}
          onDblClick={() => act({ type: "setSplitRatio", ratio: 0.5 })}
          onContextMenu={dividerMenu}
          title="Drag or use arrow keys to resize · double-click for 50 / 50 · Enter for split options"
        >
          <span class="split-divider-pill" />
        </div>
      </div>
    </Show>
  );
}

/** True when the current split has at least one non-internal (native webview) pane. */
export function splitHasWebview(): boolean {
  const s = activeSplit();
  if (!s) return false;
  const l = tabById(s.left);
  const r = tabById(s.right);
  return [l, r].some((t) => t && !t.url.startsWith("mirage://"));
}
