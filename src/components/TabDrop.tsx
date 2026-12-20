import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { act, type Space, type Tab } from "../ipc";
import { activeTab, currentSpace, settingsOpen, splitOf, state, tabById, windowActive } from "../store";
import { IconClose } from "./icons";
import { Button, IconButton } from "./ui";
import "./tab-drop.css";

type SpaceTarget = { kind: "space"; space: Space; blocked?: string; top: number };
type SplitTarget = { kind: "split"; left: boolean; active: number; rect: DOMRect };
type Target = SpaceTarget | SplitTarget;

export const [target, setTarget] = createSignal<Target | null>(null);
export const spaceTarget = () => {
  const t = target();
  return t?.kind === "space" ? t : null;
};
const splitTarget = () => {
  const t = target();
  return t?.kind === "split" ? t : null;
};

// Pointer capture keeps delivering chrome events over native pages, so hit-test
// the actual visual bounds (including the collapsed sidebar's peek position).
export function dropTarget(tab: Tab, x: number, y: number, sidebarRight: number): Target | null {
  const source = currentSpace();
  if (!source || source.agent || source.profile?.startsWith("agent-") || tab.url === "mirage://split") return null;
  const split = splitOf(tab.id);
  if (x < sidebarRight) {
    const dots = document.querySelector<HTMLElement>(".space-dots");
    const bounds = dots?.getBoundingClientRect();
    if (!dots || !bounds || x < bounds.left || x > bounds.right || y < bounds.top || y > bounds.bottom) return null;
    for (const dot of dots.querySelectorAll<HTMLElement>("[data-space-id]")) {
      const rect = dot.getBoundingClientRect();
      if (x < rect.left - 4 || x > rect.right + 4) continue;
      const space = state.spaces.find((s) => s.id === Number(dot.dataset.spaceId));
      if (!space) return null;
      const partner = split && tabById(split.left === tab.id ? split.right : split.left);
      let blocked: string | undefined;
      if (source.private || space.private || space.agent || space.profile?.startsWith("agent-")) blocked = "Unavailable in this Space";
      else if ((space.profile ?? null) !== (source.profile ?? null)) blocked = "Different profile";
      else if (space.id === source.id && !tab.essential) blocked = "Already in this Space";
      else if (partner?.url === "mirage://split") blocked = "Finish the split first";
      return { kind: "space", space, blocked, top: rect.top };
    }
    return null;
  }

  const active = activeTab();
  if (!active || active.id === tab.id || split || tab.essential || active.essential ||
      active.url === "mirage://split" || settingsOpen()) return null;
  const content = document.querySelector(".content")?.getBoundingClientRect();
  if (!content || y < content.top || y > content.bottom || x >= window.innerWidth) return null;
  const start = Math.max(sidebarRight, content.left);
  const width = content.right - start;
  const edge = Math.min(width * 0.25, 96);
  const left = x < start + edge;
  if (width <= 0 || x < start || (!left && x < content.right - edge)) return null;
  const rect = new DOMRect(left ? start : start + width / 2, content.top, width / 2, content.height);
  return { kind: "split", left, active: active.id, rect };
}

export function TabDropFeedback() {
  const [hovering, setHovering] = createSignal(false);
  const [focused, setFocused] = createSignal(false);
  createEffect(() => {
    const token = state.tabUndo?.token;
    if (!token) {
      setHovering(false);
      setFocused(false);
      return;
    }
    if (hovering() || focused() || !windowActive()) return;
    const timer = window.setTimeout(() => act({ type: "dismissTabUndo", token }), 8000);
    onCleanup(() => clearTimeout(timer));
  });

  return (
    <>
      <Show when={splitTarget()}>
        {(t) => (
          <div class="tab-drop-pane" style={{
            left: `${t().rect.x}px`, top: `${t().rect.y}px`,
            width: `${t().rect.width}px`, height: `${t().rect.height}px`,
          }}>
            <span role="status">Split {t().left ? "left" : "right"}</span>
          </div>
        )}
      </Show>
      <Show when={spaceTarget()}>
        {(t) => (
          <div class="tab-drop-space" role="status" style={{ bottom: `${window.innerHeight - t().top + 10}px` }}>
            {t().blocked ?? `Move to ${t().space.name}`}
          </div>
        )}
      </Show>
      <Show when={state.tabUndo}>
        {(notice) => (
          <div
            class="tab-drop-undo"
            data-overlay
            onPointerEnter={() => setHovering(true)}
            onPointerLeave={() => setHovering(false)}
            onFocusIn={() => setFocused(true)}
            onFocusOut={() => setFocused(false)}
          >
            <span role="status">
              {notice().cleared ? `Cleared ${notice().cleared} ${notice().cleared === 1 ? "tab" : "tabs"}` : "Tab moved"}
            </span>
            <Button onClick={() => act({ type: "undoTabChange", token: notice().token })}>Undo</Button>
            <IconButton title="Dismiss" onClick={() => act({ type: "dismissTabUndo", token: notice().token })}>
              <IconClose />
            </IconButton>
          </div>
        )}
      </Show>
    </>
  );
}
