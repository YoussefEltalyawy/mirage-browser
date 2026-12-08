import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, send, type Tab } from "../ipc";
import { activeTab, essentialTabs, pinnedTabs, setSettingsOpen, settingsOpen, splitOf, state, todayTabs, currentSpace, stateHooks } from "../store";
import { collapse, flipper } from "../motion";
import { IconClose, IconDownload, IconGear, IconGlobe, IconMuted, IconNewWindow, IconPlus, IconSpeaker } from "./icons";
import { openMenu, type MenuItem } from "./Menu";

function tabTitle(t: Tab): string {
  if (t.title) return t.title;
  try {
    return new URL(t.url).host || t.url;
  } catch {
    return t.url;
  }
}

function tabMenu(t: Tab): MenuItem[] {
  const privateTab = !!state.spaces.find((s) => s.id === t.space)?.private;
  const others = state.spaces.filter((s) => (s.id !== t.space || t.essential) && !!s.private === privateTab);
  const persistent = t.essential || t.pinned;
  return [
    ...(!privateTab ? [{
      label: t.essential ? "Remove from Essentials" : "Add to Essentials",
      hint: "Ctrl+Shift+D",
      onSelect: () => act({ type: "toggleEssential", id: t.id }),
    } as MenuItem] : []),
    { label: t.pinned ? "Unpin" : "Pin to space", hint: "Ctrl+D", onSelect: () => act({ type: "togglePin", id: t.id }) },
    { label: "Duplicate", onSelect: () => act({ type: "duplicate", id: t.id }) },
    {
      label: t.keepAwake ? "Allow sleep" : "Keep awake",
      onSelect: () => act({ type: "toggleKeepAwake", id: t.id }),
    },
    ...(persistent && t.pinnedUrl && t.pinnedUrl !== t.url
      ? [{ label: "Back to pinned URL", onSelect: () => act({ type: "resetPinned", id: t.id }) }]
      : []),
    { label: "Copy link", onSelect: () => void navigator.clipboard.writeText(t.url) },
    ...(!t.essential && t.url !== "mirage://split"
      ? ([
          splitOf(t.id)
            ? { label: "Swap split sides", hint: "Ctrl+Shift+\\", onSelect: () => act({ type: "swapSplit", id: t.id }) }
            : {
                label: "Open in Split View",
                hint: "Ctrl+\\",
                onSelect: () => {
                  const active = activeTab();
                  if (active?.id === t.id) act({ type: "splitView" });
                  else if (active) act({ type: "splitWith", id: t.id });
                },
              },
          ...(splitOf(t.id) ? [{ label: "Unsplit tabs", onSelect: () => act({ type: "unsplit", id: t.id }) } as MenuItem] : []),
        ] as MenuItem[])
      : []),
    ...(!privateTab && t.url !== "mirage://split"
      ? [
          {
            // Pinned/essential tabs stay in this window (DetachTab no-ops): the new
            // window opens a copy. Today tabs truly move.
            label: t.pinned || t.essential ? "Open in new window" : "Move to new window",
            onSelect: () => send({ kind: "tearOff", id: t.id, atCursor: false }),
          } as MenuItem,
        ]
      : []),
    ...(others.length
      ? ([{ separator: true }, { heading: "Move to space" }] as MenuItem[]).concat(
          others.map((s) => ({ label: s.name, onSelect: () => act({ type: "moveToSpace", id: t.id, space: s.id }) })),
        )
      : []),
    { separator: true },
    ...(persistent && t.life !== "discarded"
      ? [{ label: "Unload tab", hint: "Ctrl+W", onSelect: () => act({ type: "closeTab", id: t.id }) }]
      : []),
    {
      label: "Close tab",
      hint: persistent ? undefined : "Ctrl+W",
      danger: true,
      onSelect: () => act(persistent ? { type: "forceCloseTab", id: t.id } : { type: "closeTab", id: t.id }),
    },
  ];
}

interface Drop {
  before: number | null;
  pinned: boolean;
  essential: boolean;
  y?: number;
  label?: string;
}

const [dragging, setDragging] = createSignal<number | null>(null);
const [drop, setDrop] = createSignal<Drop | null>(null);
/** Tab being dragged out of the window: follows the cursor until release tears it off. */
export const [tearOff, setTearOff] = createSignal<{ tab: Tab; x: number; y: number } | null>(null);

/** Layout Y (ignoring CSS transforms!) relative to viewport and relative to `list` scroll content. */
function rowLayoutTop(el: HTMLElement, list: HTMLElement): { vpTop: number; listTop: number; height: number } {
  let off = 0;
  for (let cur: HTMLElement | null = el; cur && cur !== list; cur = cur.offsetParent as HTMLElement | null) {
    off += cur.offsetTop;
  }
  const lr = list.getBoundingClientRect();
  return { vpTop: lr.top - list.scrollTop + off, listTop: off, height: el.offsetHeight };
}

function computeDrop(x: number, y: number, draggedId: number, list: HTMLElement | undefined): Drop | null {
  const sidebar = document.querySelector<HTMLElement>(".sidebar");
  if (!sidebar) return null;
  const sbRect = sidebar.getBoundingClientRect();
  if (x < sbRect.left - 24 || x > sbRect.right + 48) return null;

  const spaceHeader = sidebar.querySelector<HTMLElement>(".space-header")?.getBoundingClientRect();
  const essentialZone = sidebar.querySelector<HTMLElement>("[data-section='essential']");

  // Above SpaceHeader -> Essentials zone (no layout-shifting placeholder needed!)
  if (spaceHeader && y < spaceHeader.top + 4) {
    if (essentialZone) {
      const tiles = [...essentialZone.querySelectorAll<HTMLElement>("[data-tab-id]")].filter(
        (el) => Number(el.dataset.tabId) !== draggedId,
      );
      for (const tile of tiles) {
        const r = tile.getBoundingClientRect();
        if (y < r.bottom && (y < r.top || x < r.left + r.width / 2)) {
          return { before: Number(tile.dataset.tabId), pinned: false, essential: true, label: "Essential" };
        }
      }
    }
    return { before: null, pinned: false, essential: true, label: "Add to Essentials" };
  }

  if (!list) return null;
  const dividerEl = list.querySelector<HTMLElement>(".divider");
  if (!dividerEl) return null;
  const divBox = rowLayoutTop(dividerEl, list);

  // Above the divider -> Pinned section; below the divider -> Today section.
  const pinned = y < divBox.vpTop + divBox.height / 2;
  const section = list.querySelector<HTMLElement>(`[data-section="${pinned ? "pinned" : "today"}"]`);
  if (!section) return null;

  // Exclude the dragged tab itself so its moving pointer never matches itself!
  const rows = [...section.querySelectorAll<HTMLElement>("[data-tab-id]")].filter(
    (el) => Number(el.dataset.tabId) !== draggedId,
  );

  for (const row of rows) {
    const b = rowLayoutTop(row, list);
    if (y < b.vpTop + b.height / 2) {
      return {
        before: Number(row.dataset.tabId),
        pinned,
        essential: false,
        y: b.listTop - 1,
        label: pinned && pinnedTabs().length === 0 ? "Pin" : undefined,
      };
    }
  }

  if (rows.length > 0) {
    const last = rowLayoutTop(rows[rows.length - 1], list);
    return { before: null, pinned, essential: false, y: last.listTop + last.height };
  }

  // Empty target section: show line right above divider (for Pin) or below New Tab (for Today).
  if (pinned) {
    return { before: null, pinned: true, essential: false, y: Math.max(2, divBox.listTop - 2), label: "Pin to space" };
  }
  const newBtn = list.querySelector<HTMLElement>(".new-tab");
  const nb = newBtn ? rowLayoutTop(newBtn, list) : divBox;
  return { before: null, pinned: false, essential: false, y: nb.listTop + nb.height + 2 };
}

let listRef: HTMLDivElement | undefined;

/** Computes vertical live-parting offset for non-dragged siblings so a real slot opens under the dragged tab. */
function siblingOffset(tab: Tab): number {
  const dragId = dragging();
  const d = drop();
  if (dragId == null || dragId === tab.id || !d || d.essential || tab.essential) return 0;
  const draggedTab = state.tabs.find((t) => t.id === dragId);
  if (!draggedTab) return 0;

  const list = tab.pinned ? pinnedTabs() : todayTabs();
  const sameOriginSection = !draggedTab.essential && draggedTab.space === state.currentSpace && draggedTab.pinned === tab.pinned;
  const inTargetSection = d.pinned === tab.pinned;

  const idx = list.findIndex((t) => t.id === tab.id);
  if (idx < 0) return 0;
  const step = 35; // 34px row + 1px gap

  if (sameOriginSection && inTargetSection) {
    const fromIdx = list.findIndex((t) => t.id === dragId);
    const rawTo = d.before == null ? list.length : list.findIndex((t) => t.id === d.before);
    const toIdx = rawTo < 0 ? list.length : rawTo;
    // Moving down: items between (fromIdx, toIdx - 1] shift UP into the vacated slot.
    if (fromIdx < toIdx && idx > fromIdx && idx < toIdx) return -step;
    // Moving up: items in [toIdx, fromIdx) shift DOWN to make room.
    if (toIdx < fromIdx && idx >= toIdx && idx < fromIdx) return step;
    return 0;
  }

  if (sameOriginSection && !inTargetSection) {
    // Dragged out of this section: rows below it close up smoothly.
    const fromIdx = list.findIndex((t) => t.id === dragId);
    return idx > fromIdx ? -step : 0;
  }

  if (!sameOriginSection && inTargetSection) {
    // Dragged into this section from outside: rows at/after target shift down to open a slot.
    const toIdx = d.before == null ? list.length : list.findIndex((t) => t.id === d.before);
    return toIdx >= 0 && idx >= toIdx ? step : 0;
  }

  return 0;
}

function attachDrag(e: PointerEvent, tab: Tab, el: HTMLElement, axis: "xy" | "y") {
  if (e.button !== 0 || (e.target as HTMLElement).closest(".tab-close, .tab-audio, .essential-audio")) return;
  const privateTab = !!state.spaces.find((s) => s.id === tab.space)?.private;
  const start = { x: e.clientX, y: e.clientY };
  el.setPointerCapture(e.pointerId);
  const move = (ev: PointerEvent) => {
    if (dragging() == null) {
      if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 5) return;
      setDragging(tab.id);
      el.classList.add("lifted");
    }
    el.style.transform =
      axis === "xy"
        ? `translate(${ev.clientX - start.x}px, ${ev.clientY - start.y}px)`
        : `translateY(${ev.clientY - start.y}px)`;
    // Torn out of the sidebar strip (or the window entirely): tear off into a new window.
    const sb = document.querySelector<HTMLElement>(".sidebar")?.getBoundingClientRect();
    const torn =
      !privateTab &&
      !tab.pinned &&
      !tab.essential &&
      ((sb != null && ev.clientX > sb.right + 72) ||
        ev.clientX < -12 ||
        ev.clientX > window.innerWidth + 12 ||
        ev.clientY < -12 ||
        ev.clientY > window.innerHeight + 12);
    if (torn) {
      setTearOff({ tab, x: ev.clientX, y: ev.clientY });
      setDrop(null);
    } else {
      setTearOff(null);
      setDrop(computeDrop(ev.clientX, ev.clientY, tab.id, listRef));
    }
  };
  const keydown = (ev: KeyboardEvent) => {
    if (ev.key !== "Escape") return;
    ev.stopPropagation();
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
    el.removeEventListener("lostpointercapture", up);
    window.removeEventListener("keydown", keydown, true);
    el.classList.remove("lifted");
    el.style.transform = "";
    setDragging(null);
    setDrop(null);
    setTearOff(null);
  };
  const up = (ev: PointerEvent) => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
    el.removeEventListener("lostpointercapture", up);
    window.removeEventListener("keydown", keydown, true);
    const torn = tearOff();
    if (torn && wasTabDragged(dragging(), tab.id)) {
      // Released outside: the host spawns the new window at the cursor and detaches the tab.
      el.classList.remove("lifted");
      el.style.transform = "";
      setDragging(null);
      setDrop(null);
      setTearOff(null);
      send({ kind: "tearOff", id: tab.id, atCursor: true });
      return;
    }
    setTearOff(null);
    const d = drop();
    const wasDragging = dragging() != null;
    el.classList.remove("lifted");
    if (!wasDragging) {
      if (ev.type === "pointerup") {
        setSettingsOpen(false);
        act({ type: "activate", id: tab.id });
      }
    } else {
      const prev = el.getBoundingClientRect();
      el.style.transform = "";
      if (d && (d.before !== tab.id || d.essential !== tab.essential || d.pinned !== tab.pinned)) {
        act({ type: "move", id: tab.id, before: d.before, pinned: d.pinned, essential: d.essential });
      }
      setDragging(null);
      setDrop(null);
      requestAnimationFrame(() => {
        if (!el.isConnected) return;
        const now = el.getBoundingClientRect();
        const dx = prev.left - now.left;
        const dy = prev.top - now.top;
        if (Math.hypot(dx, dy) > 0.5) {
          el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], {
            duration: 180,
            easing: "cubic-bezier(.2,.8,.2,1)",
          });
        }
      });
      return;
    }
    setDragging(null);
    setDrop(null);
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  el.addEventListener("lostpointercapture", up);
  window.addEventListener("keydown", keydown, true);
}

function wasTabDragged(dragId: number | null, id: number): boolean {
  return dragId === id;
}

/** The floating card that follows the cursor while a tab is being torn out. */
export function TearOffGhost() {
  const pos = () => {
    const t = tearOff();
    if (!t) return null;
    const x = Math.min(Math.max(12, t.x + 14), window.innerWidth - 230);
    const y = Math.min(Math.max(12, t.y + 16), window.innerHeight - 60);
    return { x, y, tab: t.tab };
  };
  return (
    <Show when={pos()}>
      {(p) => (
        <div class="tearoff-ghost" style={{ left: `${p().x}px`, top: `${p().y}px` }}>
          <span class="tearoff-icon">
            <Show when={p().tab.favicon} fallback={<IconGlobe />}>
              <img src={p().tab.favicon!} alt="" width="16" height="16" draggable={false} />
            </Show>
          </span>
          <span class="tearoff-text">
            <span class="tearoff-title">{p().tab.title || p().tab.url}</span>
            <span class="tearoff-sub">
              <IconNewWindow /> Open in new window
            </span>
          </span>
        </div>
      )}
    </Show>
  );
}

/** Essential tabs: global icon-tile grid at the top of the sidebar (shared across spaces). */
export function EssentialGrid() {
  const cols = () => Math.min(3, Math.max(1, essentialTabs().length));
  const dropHere = () => drop()?.essential === true;
  return (
    <>
      <Show when={essentialTabs().length > 0}>
        <div
          class="essentials"
          data-section="essential"
          classList={{ target: dropHere() }}
          style={{ "--ess-cols": cols() }}
        >
          <For each={essentialTabs()}>
            {(tab) => {
              const active = () => !settingsOpen() && currentSpace()?.active === tab.id;
              return (
                <div
                  class="essential-tile"
                  classList={{
                    active: active(),
                    dormant: tab.life === "discarded",
                    dragging: dragging() === tab.id,
                    before: drop()?.essential === true && drop()?.before === tab.id,
                  }}
                  role="tab"
                  data-tab-id={tab.id}
                  aria-selected={active()}
                  title={tabTitle(tab)}
                  onPointerDown={(e) => attachDrag(e, tab, e.currentTarget, "xy")}
                  onMouseDown={(e) => e.button === 1 && e.preventDefault()}
                  onAuxClick={(e) => e.button === 1 && act({ type: "closeTab", id: tab.id })}
                  onContextMenu={(e) => openMenu(e, tabMenu(tab))}
                >
                  <span class="tab-icon essential-icon" classList={{ spinning: tab.loading, popped: !tab.loading }}>
                    <Show
                      when={!tab.url.startsWith("mirage://")}
                      fallback={<Show when={tab.url.startsWith("mirage://downloads")} fallback={<IconGear />}><IconDownload /></Show>}
                    >
                      <Show when={tab.favicon} fallback={<IconGlobe />}>
                        <img src={tab.favicon!} alt="" width="18" height="18" draggable={false} />
                      </Show>
                    </Show>
                  </span>
                  <Show when={tab.audible || tab.muted}>
                    <button
                      class="essential-audio"
                      classList={{ muted: tab.muted }}
                      title={tab.muted ? "Unmute tab" : "Mute tab"}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={() => act({ type: "toggleMute", id: tab.id })}
                    >
                      <Show when={tab.muted} fallback={<IconSpeaker />}><IconMuted /></Show>
                    </button>
                  </Show>
                </div>
              );
            }}
          </For>
        </div>
      </Show>
      <Show when={dropHere() && essentialTabs().length === 0}>
        <div class="drag-badge-top">Release to add to Essentials</div>
      </Show>
    </>
  );
}

type RowItem = { kind: "single"; tab: Tab } | { kind: "pair"; a: Tab; b: Tab };

/** Folds split partners in the same section into one combined row item. */
function rowsOf(list: Tab[]): RowItem[] {
  const out: RowItem[] = [];
  const skip = new Set<number>();
  for (const t of list) {
    if (skip.has(t.id)) continue;
    const sp = splitOf(t.id);
    if (sp) {
      const partnerId = sp.left === t.id ? sp.right : sp.left;
      const partner = list.find((x) => x.id === partnerId);
      if (partner) {
        const [a, b] = sp.left === t.id ? [t, partner] : [partner, t];
        out.push({ kind: "pair", a, b });
        skip.add(partner.id);
        continue;
      }
    }
    out.push({ kind: "single", tab: t });
  }
  return out;
}

function SplitHalf(p: { tab: Tab }) {
  const active = () => !settingsOpen() && currentSpace()?.active === p.tab.id;
  let half!: HTMLDivElement;
  return (
    <div
      ref={half}
      class="split-half"
      classList={{ active: active(), dormant: p.tab.life === "discarded", torn: tearOff()?.tab.id === p.tab.id }}
      role="tab"
      data-tab-id={p.tab.id}
      data-flip={`t${p.tab.id}`}
      aria-selected={active()}
      title={tabTitle(p.tab)}
      onPointerDown={(e) => attachDrag(e, p.tab, half, "y")}
      onMouseDown={(e) => e.button === 1 && e.preventDefault()}
      onAuxClick={(e) => e.button === 1 && act({ type: "closeTab", id: p.tab.id })}
      onContextMenu={(e) => openMenu(e, tabMenu(p.tab))}
    >
      <span class="tab-icon" classList={{ spinning: p.tab.loading, popped: !p.tab.loading }}>
        <Show
          when={!p.tab.url.startsWith("mirage://")}
          fallback={<Show when={p.tab.url.startsWith("mirage://downloads")} fallback={<IconGear />}><IconDownload /></Show>}
        >
          <Show when={p.tab.favicon} fallback={<IconGlobe />}>
            <img src={p.tab.favicon!} alt="" width="14" height="14" draggable={false} />
          </Show>
        </Show>
      </span>
      <span class="tab-title">{tabTitle(p.tab)}</span>
      <button
        class="tab-close"
        title="Close tab"
        onClick={() => act({ type: "closeTab", id: p.tab.id })}
      >
        <IconClose />
      </button>
    </div>
  );
}

function SplitPairRow(p: { a: Tab; b: Tab }) {
  const active = () => {
    const id = currentSpace()?.active;
    return !settingsOpen() && (id === p.a.id || id === p.b.id);
  };
  return (
    <div class="tab-split-row" classList={{ active: active() }} role="presentation">
      <SplitHalf tab={p.a} />
      <span class="split-row-divider" />
      <SplitHalf tab={p.b} />
    </div>
  );
}

function RowOrPair(p: { item: RowItem }) {
  return (
    <Show when={p.item.kind === "pair"} fallback={<TabRow tab={(p.item as { kind: "single"; tab: Tab }).tab} />}>
      <SplitPairRow a={(p.item as { kind: "pair"; a: Tab; b: Tab }).a} b={(p.item as { kind: "pair"; a: Tab; b: Tab }).b} />
    </Show>
  );
}

function TabRow(p: { tab: Tab }) {
  const active = () => !settingsOpen() && currentSpace()?.active === p.tab.id;
  let row!: HTMLDivElement;
  const close = () => {
    if (p.tab.pinned) return act({ type: "closeTab", id: p.tab.id });
    collapse(row, () => act({ type: "closeTab", id: p.tab.id }));
  };
  const shift = () => siblingOffset(p.tab);

  return (
    <div
      ref={row}
      class="tab"
      classList={{
        active: active(),
        dormant: p.tab.life === "discarded",
        dragging: dragging() === p.tab.id,
        torn: tearOff()?.tab.id === p.tab.id,
        parting: dragging() != null && dragging() !== p.tab.id,
      }}
      style={dragging() !== p.tab.id && shift() !== 0 ? { transform: `translateY(${shift()}px)` } : undefined}
      role="tab"
      data-tab-id={p.tab.id}
      data-flip={`t${p.tab.id}`}
      aria-selected={active()}
      title={tabTitle(p.tab)}
      onPointerDown={(e) => attachDrag(e, p.tab, row, "y")}
      onMouseDown={(e) => e.button === 1 && e.preventDefault()}
      onAuxClick={(e) => e.button === 1 && close()}
      onContextMenu={(e) => openMenu(e, tabMenu(p.tab))}
    >
      <span class="tab-icon" classList={{ spinning: p.tab.loading, popped: !p.tab.loading }}>
        <Show
          when={!p.tab.url.startsWith("mirage://")}
          fallback={<Show when={p.tab.url.startsWith("mirage://downloads")} fallback={<IconGear />}><IconDownload /></Show>}
        >
          <Show when={p.tab.favicon} fallback={<IconGlobe />}>
            <img src={p.tab.favicon!} alt="" width="16" height="16" draggable={false} />
          </Show>
        </Show>
      </span>
      <span class="tab-title">{tabTitle(p.tab)}</span>
      <Show when={p.tab.audible || p.tab.muted}>
        <button
          class="tab-audio"
          classList={{ muted: p.tab.muted }}
          title={p.tab.muted ? "Unmute tab" : "Mute tab"}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={() => act({ type: "toggleMute", id: p.tab.id })}
        >
          <Show when={p.tab.muted} fallback={<IconSpeaker />}><IconMuted /></Show>
        </button>
      </Show>
      <button
        class="tab-close"
        hidden={p.tab.pinned && p.tab.life === "discarded"}
        title={p.tab.pinned ? "Unload tab" : "Close tab"}
        onClick={close}
      >
        <IconClose />
      </button>
    </div>
  );
}

export default function TabList() {
  let list!: HTMLDivElement;
  const flip = flipper(() => list);
  let space = 0;
  let animateSpace = false;
  onCleanup(
    stateHooks.add({
      before: () => {
        if (dragging() == null) flip.measure();
        animateSpace = space !== 0 && space !== state.currentSpace;
      },
      after: () => {
        if (space !== 0 && space !== state.currentSpace) {
          list.animate([{ opacity: 0, transform: "translateX(10px)" }, { opacity: 1, transform: "none" }], { duration: 180, easing: "cubic-bezier(.2,.8,.2,1)" });
          flip.play({ enter: false });
        } else if (!animateSpace && dragging() == null) {
          flip.play();
        }
        space = state.currentSpace;
      },
    }),
  );
  const [glide, setGlide] = createSignal<{ top: number; height: number } | null>(null);
  const placeGlider = () =>
    requestAnimationFrame(() => {
      if (settingsOpen()) return setGlide(null);
      const id = currentSpace()?.active;
      const row = id == null ? null : list?.querySelector<HTMLElement>(`[data-tab-id="${id}"]`);
      if (!row || !list) return setGlide(null);
      // A split half highlights itself; the full-width glider would poke out behind it.
      if (row.classList.contains("split-half")) return setGlide(null);
      let top = 0;
      for (let e: HTMLElement | null = row; e && e !== list; e = e.offsetParent as HTMLElement | null) top += e.offsetTop;
      setGlide({ top, height: row.offsetHeight });
    });
  createEffect(() => {
    settingsOpen();
    currentSpace()?.active;
    state.tabs.length;
    placeGlider();
  });
  onCleanup(stateHooks.add({ before: () => {}, after: placeGlider }));
  queueMicrotask(() => {
    if (!list) return;
    listRef = list;
    const mo = new MutationObserver(placeGlider);
    mo.observe(list, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    const ro = new ResizeObserver(placeGlider);
    ro.observe(list);
    onCleanup(() => {
      mo.disconnect();
      ro.disconnect();
      if (listRef === list) listRef = undefined;
    });
  });
  return (
    <div class="tabs" role="tablist" ref={list}>
      <Show when={dragging() == null ? glide() : null}>
        {(g) => <div class="tab-glider" style={{ transform: `translateY(${g().top}px)`, height: `${g().height}px` }} />}
      </Show>
      <div class="section" data-section="pinned" classList={{ empty: pinnedTabs().length === 0 }}>
        <For each={rowsOf(pinnedTabs())}>{(item) => <RowOrPair item={item} />}</For>
      </div>
      <div class="divider" data-flip="divider">
        <span class="divider-line" />
        <Show when={todayTabs().length > 0}>
          <button class="divider-clear" title="Close all Today tabs" onClick={() => act({ type: "clearToday" })}>
            Clear
          </button>
        </Show>
      </div>
      <button class="tab new-tab" data-flip="new" onClick={() => act({ type: "newTab" })}>
        <span class="tab-icon"><IconPlus /></span>
        <span class="tab-title">New Tab</span>
      </button>
      <div class="section" data-section="today">
        <For each={rowsOf(todayTabs())}>{(item) => <RowOrPair item={item} />}</For>
      </div>
      <Show when={drop() && !drop()!.essential && drop()!.y !== undefined}>
        <div class="drop-line" style={{ top: `${drop()!.y}px` }}>
          <Show when={drop()!.label}>
            <span class="drop-pill">{drop()!.label}</span>
          </Show>
        </div>
      </Show>
    </div>
  );
}
