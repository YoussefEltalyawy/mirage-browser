import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, type Tab } from "../ipc";
import { essentialTabs, pinnedTabs, state, todayTabs, currentSpace, stateHooks } from "../store";
import { collapse, flipper } from "../motion";
import { IconClose, IconGlobe, IconMuted, IconPlus, IconSpeaker } from "./icons";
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
  const others = state.spaces.filter((s) => s.id !== t.space || t.essential);
  const persistent = t.essential || t.pinned;
  return [
    {
      label: t.essential ? "Remove from Essentials" : "Add to Essentials",
      hint: "Ctrl+Shift+D",
      onSelect: () => act({ type: "toggleEssential", id: t.id }),
    },
    { label: t.pinned ? "Unpin" : "Pin to space", hint: "Ctrl+D", onSelect: () => act({ type: "togglePin", id: t.id }) },
    { label: "Duplicate", onSelect: () => act({ type: "duplicate", id: t.id }) },
    ...(persistent && t.pinnedUrl && t.pinnedUrl !== t.url
      ? [{ label: "Back to pinned URL", onSelect: () => act({ type: "resetPinned", id: t.id }) }]
      : []),
    { label: "Copy link", onSelect: () => void navigator.clipboard.writeText(t.url) },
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
}

const [dragging, setDragging] = createSignal<number | null>(null);
const [drop, setDrop] = createSignal<Drop | null>(null);

function computeDrop(x: number, y: number, list: HTMLElement | undefined): Drop | null {
  const el = document.elementFromPoint(x, y);
  if (!el?.closest(".sidebar")) return null;

  const essentialZone = document.querySelector<HTMLElement>("[data-section='essential']");
  if (essentialZone) {
    const er = essentialZone.getBoundingClientRect();
    const spaceHeader = document.querySelector<HTMLElement>(".space-header")?.getBoundingClientRect();
    if (el.closest("[data-section='essential']") || (spaceHeader && y < spaceHeader.top)) {
      const tiles = [...essentialZone.querySelectorAll<HTMLElement>("[data-tab-id]")];
      for (const tile of tiles) {
        const r = tile.getBoundingClientRect();
        if (y < r.bottom && (y < r.top || x < r.left + r.width / 2)) {
          return { before: Number(tile.dataset.tabId), pinned: false, essential: true };
        }
      }
      if (y >= er.top - 12) return { before: null, pinned: false, essential: true };
    }
  }

  if (!list) return null;
  let section = el.closest<HTMLElement>("[data-section='pinned'], [data-section='today']");
  if (!section) {
    const divider = list.querySelector(".divider")!.getBoundingClientRect();
    section = list.querySelector<HTMLElement>(`[data-section="${y < divider.top ? "pinned" : "today"}"]`)!;
    if (y >= divider.top) {
      const rows = section.querySelectorAll<HTMLElement>("[data-tab-id]");
      const first = rows[0]?.getBoundingClientRect();
      if (first && y < first.top) {
        const top = list.getBoundingClientRect().top - list.scrollTop;
        return { before: Number(rows[0].dataset.tabId), pinned: false, essential: false, y: first.top - top - 1 };
      }
      y = Infinity;
    }
  }
  const pinned = section.dataset.section === "pinned";
  const top = list.getBoundingClientRect().top - list.scrollTop;
  const rows = [...section.querySelectorAll<HTMLElement>("[data-tab-id]")];
  for (const row of rows) {
    const r = row.getBoundingClientRect();
    if (y < r.top + r.height / 2) return { before: Number(row.dataset.tabId), pinned, essential: false, y: r.top - top - 1 };
  }
  const last = rows.at(-1)?.getBoundingClientRect();
  const sr = section.getBoundingClientRect();
  return { before: null, pinned, essential: false, y: (last ? last.bottom : sr.top + 2) - top - 1 };
}

let listRef: HTMLDivElement | undefined;

function attachDrag(e: PointerEvent, tab: Tab, el: HTMLElement, axis: "xy" | "y") {
  if (e.button !== 0 || (e.target as HTMLElement).closest(".tab-close, .tab-audio")) return;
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
    setDrop(computeDrop(ev.clientX, ev.clientY, listRef));
  };
  const up = (ev: PointerEvent) => {
    el.removeEventListener("pointermove", move);
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
    el.removeEventListener("lostpointercapture", up);
    const d = drop();
    const wasDragging = dragging() != null;
    el.classList.remove("lifted");
    if (!wasDragging) {
      if (ev.type === "pointerup") act({ type: "activate", id: tab.id });
    } else {
      const prev = el.getBoundingClientRect();
      el.style.transform = "";
      if (d && (d.before !== tab.id || d.essential !== tab.essential || d.pinned !== tab.pinned)) {
        act({ type: "move", id: tab.id, before: d.before, pinned: d.pinned, essential: d.essential });
      }
      requestAnimationFrame(() => {
        if (!el.isConnected) return;
        const now = el.getBoundingClientRect();
        const dx = prev.left - now.left;
        const dy = prev.top - now.top;
        if (Math.hypot(dx, dy) > 0.5) {
          el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], {
            duration: 200,
            easing: "cubic-bezier(.2,.8,.2,1)",
          });
        }
      });
    }
    setDragging(null);
    setDrop(null);
  };
  el.addEventListener("pointermove", move);
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  el.addEventListener("lostpointercapture", up);
}

/** Essential tabs: global icon-tile grid at the top of the sidebar (shared across spaces). */
export function EssentialGrid() {
  const cols = () => Math.min(3, Math.max(1, essentialTabs().length));
  const dropHere = () => drop()?.essential === true;
  return (
    <Show when={essentialTabs().length > 0 || dragging() != null}>
      <div
        class="essentials"
        data-section="essential"
        classList={{ empty: essentialTabs().length === 0, target: dropHere() }}
        style={{ "--ess-cols": cols() }}
      >
        <For each={essentialTabs()}>
          {(tab) => {
            const active = () => currentSpace()?.active === tab.id;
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
                  <Show when={tab.favicon} fallback={<IconGlobe />}>
                    <img src={tab.favicon!} alt="" width="18" height="18" draggable={false} />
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
        <Show when={essentialTabs().length === 0 && dragging() != null}>
          <div class="drop-hint essential-hint">Drop to add to Essentials</div>
        </Show>
      </div>
    </Show>
  );
}

function TabRow(p: { tab: Tab }) {
  const active = () => currentSpace()?.active === p.tab.id;
  let row!: HTMLDivElement;
  const close = () => {
    if (p.tab.pinned) return act({ type: "closeTab", id: p.tab.id });
    collapse(row, () => act({ type: "closeTab", id: p.tab.id }));
  };

  return (
    <div
      ref={row}
      class="tab"
      classList={{ active: active(), dormant: p.tab.life === "discarded", dragging: dragging() === p.tab.id }}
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
        <Show when={p.tab.favicon} fallback={<IconGlobe />}>
          <img src={p.tab.favicon!} alt="" width="16" height="16" draggable={false} />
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
        flip.measure();
        animateSpace = space !== 0 && space !== state.currentSpace;
      },
      after: () => {
        if (space !== 0 && space !== state.currentSpace) {
          list.animate([{ opacity: 0, transform: "translateX(10px)" }, { opacity: 1, transform: "none" }], { duration: 180, easing: "cubic-bezier(.2,.8,.2,1)" });
          flip.play({ enter: false });
        } else if (!animateSpace) {
          flip.play();
        }
        space = state.currentSpace;
      },
    }),
  );
  const [glide, setGlide] = createSignal<{ top: number; height: number } | null>(null);
  const placeGlider = () =>
    requestAnimationFrame(() => {
      const id = currentSpace()?.active;
      const row = id == null ? null : list?.querySelector<HTMLElement>(`[data-tab-id="${id}"]`);
      if (!row || !list) return setGlide(null);
      let top = 0;
      for (let e: HTMLElement | null = row; e && e !== list; e = e.offsetParent as HTMLElement | null) top += e.offsetTop;
      setGlide({ top, height: row.offsetHeight });
    });
  createEffect(() => {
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
      <Show when={glide()}>{(g) => <div class="tab-glider" style={{ transform: `translateY(${g().top}px)`, height: `${g().height}px` }} />}</Show>
      <div class="section" data-section="pinned" classList={{ empty: pinnedTabs().length === 0, armed: pinnedTabs().length === 0 && dragging() != null }}>
        <For each={pinnedTabs()}>{(tab) => <TabRow tab={tab} />}</For>
        <Show when={pinnedTabs().length === 0 && dragging() != null && !drop()?.essential}>
          <div class="drop-hint">Drop here to pin</div>
        </Show>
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
        <For each={todayTabs()}>{(tab) => <TabRow tab={tab} />}</For>
      </div>
      <Show when={drop() && !drop()!.essential && drop()!.y !== undefined && !(drop()!.pinned && pinnedTabs().length === 0)}>
        <div class="drop-line" style={{ top: `${drop()!.y}px` }} />
      </Show>
    </div>
  );
}
