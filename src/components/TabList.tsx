import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, type Tab } from "../ipc";
import { pinnedTabs, state, todayTabs, currentSpace, stateHooks } from "../store";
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
  const others = state.spaces.filter((s) => s.id !== t.space);
  return [
    { label: t.pinned ? "Unpin" : "Pin", hint: "Ctrl+D", onSelect: () => act({ type: "togglePin", id: t.id }) },
    { label: "Duplicate", onSelect: () => act({ type: "duplicate", id: t.id }) },
    ...(t.pinned && t.pinnedUrl && t.pinnedUrl !== t.url
      ? [{ label: "Back to pinned URL", onSelect: () => act({ type: "resetPinned", id: t.id }) }]
      : []),
    { label: "Copy link", onSelect: () => void navigator.clipboard.writeText(t.url) },
    ...(others.length
      ? ([{ separator: true }, { heading: "Move to space" }] as MenuItem[]).concat(
          others.map((s) => ({ label: s.name, onSelect: () => act({ type: "moveToSpace", id: t.id, space: s.id }) })),
        )
      : []),
    { separator: true },
    { label: t.pinned ? "Unload" : "Close", hint: "Ctrl+W", danger: !t.pinned, onSelect: () => act({ type: "closeTab", id: t.id }) },
  ];
}

interface Drop {
  before: number | null;
  pinned: boolean;
  y: number;
}

const [dragging, setDragging] = createSignal<number | null>(null);
const [drop, setDrop] = createSignal<Drop | null>(null);

function computeDrop(x: number, y: number, list: HTMLElement): Drop | null {
  const el = document.elementFromPoint(x, y);
  let section = el?.closest<HTMLElement>("[data-section]");
  if (!section) {
    // Outside a section (divider, New Tab row, empty space below): pick by position.
    if (!el?.closest(".sidebar")) return null;
    const divider = list.querySelector(".divider")!.getBoundingClientRect();
    section = list.querySelector<HTMLElement>(`[data-section="${y < divider.top ? "pinned" : "today"}"]`)!;
    if (y >= divider.top) {
      const rows = section.querySelectorAll<HTMLElement>("[data-tab-id]");
      const first = rows[0]?.getBoundingClientRect();
      if (first && y < first.top) {
        const top = list.getBoundingClientRect().top - list.scrollTop;
        return { before: Number(rows[0].dataset.tabId), pinned: false, y: first.top - top - 1 };
      }
      y = Infinity;
    }
  }
  const pinned = section.dataset.section === "pinned";
  const top = list.getBoundingClientRect().top - list.scrollTop;
  const rows = [...section.querySelectorAll<HTMLElement>("[data-tab-id]")];
  for (const row of rows) {
    const r = row.getBoundingClientRect();
    if (y < r.top + r.height / 2) return { before: Number(row.dataset.tabId), pinned, y: r.top - top - 1 };
  }
  const last = rows.at(-1)?.getBoundingClientRect();
  const sr = section.getBoundingClientRect();
  return { before: null, pinned, y: (last ? last.bottom : sr.top + 2) - top - 1 };
}

function TabRow(p: { tab: Tab; list: () => HTMLElement }) {
  const active = () => currentSpace()?.active === p.tab.id;
  let row!: HTMLDivElement;
  /** Unpinned rows fold away before the tab is closed; pinned rows just unload. */
  const close = () => {
    if (p.tab.pinned) return act({ type: "closeTab", id: p.tab.id });
    collapse(row, () => act({ type: "closeTab", id: p.tab.id }));
  };

  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest(".tab-close")) return;
    const row = e.currentTarget as HTMLElement;
    const start = { x: e.clientX, y: e.clientY };
    row.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      if (dragging() == null) {
        if (Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 5) return;
        setDragging(p.tab.id);
        row.classList.add("lifted");
      }
      // The row follows the pointer; the drop line shows where it will land.
      row.style.transform = `translateY(${ev.clientY - start.y}px)`;
      setDrop(computeDrop(ev.clientX, ev.clientY, p.list()));
    };
    const up = (ev: PointerEvent) => {
      row.removeEventListener("pointermove", move);
      row.removeEventListener("pointerup", up);
      row.removeEventListener("pointercancel", up);
      row.removeEventListener("lostpointercapture", up);
      const d = drop();
      const wasDragging = dragging() != null;
      row.classList.remove("lifted");
      if (!wasDragging) {
        if (ev.type === "pointerup") act({ type: "activate", id: p.tab.id });
      } else {
        // Glide from where it was dropped into its final slot.
        const lifted = row.getBoundingClientRect().top;
        row.style.transform = "";
        const moved = d && d.before !== p.tab.id;
        if (moved) act({ type: "move", id: p.tab.id, before: d!.before, pinned: d!.pinned });
        requestAnimationFrame(() => {
          const now = row.getBoundingClientRect().top;
          if (Math.abs(lifted - now) > 0.5) {
            row.animate([{ transform: `translateY(${lifted - now}px)` }, { transform: "none" }], { duration: 200, easing: "cubic-bezier(.2,.8,.2,1)" });
          }
        });
      }
      setDragging(null);
      setDrop(null);
    };
    row.addEventListener("pointermove", move);
    row.addEventListener("pointerup", up);
    row.addEventListener("pointercancel", up);
    row.addEventListener("lostpointercapture", up);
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
      onPointerDown={onPointerDown}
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
  const getList = () => list;
  // Every state change glides rows to their new positions (reorders, closes from anywhere,
  // pin/unpin). Switching spaces swaps the whole list instead.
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
      // Layout offsets (not bounding boxes): rows may be mid-FLIP-animation (translated).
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
  // Anything that moves rows (renders, pin sections, resizes) re-places the highlight.
  queueMicrotask(() => {
    if (!list) return;
    const mo = new MutationObserver(placeGlider);
    mo.observe(list, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    const ro = new ResizeObserver(placeGlider);
    ro.observe(list);
    onCleanup(() => (mo.disconnect(), ro.disconnect()));
  });
  return (
    <div class="tabs" role="tablist" ref={list}>
      <Show when={glide()}>{(g) => <div class="tab-glider" style={{ transform: `translateY(${g().top}px)`, height: `${g().height}px` }} />}</Show>
      <div class="section" data-section="pinned" classList={{ empty: pinnedTabs().length === 0, armed: pinnedTabs().length === 0 && dragging() != null }}>
        <For each={pinnedTabs()}>{(tab) => <TabRow tab={tab} list={getList} />}</For>
        <Show when={pinnedTabs().length === 0 && dragging() != null}>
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
        <For each={todayTabs()}>{(tab) => <TabRow tab={tab} list={getList} />}</For>
      </div>
      <Show when={drop() && !(drop()!.pinned && pinnedTabs().length === 0)}>
        <div class="drop-line" style={{ top: `${drop()!.y}px` }} />
      </Show>
    </div>
  );
}
