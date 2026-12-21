import { createSignal, For, onCleanup, Show, type JSX } from "solid-js";

export type MenuItem =
  | { label: string; hint?: string; danger?: boolean; disabled?: boolean; checked?: boolean; onSelect: () => void }
  | { separator: true }
  | { heading: string }
  | { custom: () => JSX.Element };

interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}

const [menu, setMenu] = createSignal<MenuState | null>(null);

const MENU_W = 230;
let last = { x: 0, y: 0 };
let trigger: HTMLElement | null;

export const menuOpen = () => menu() !== null;

/** Opens a context menu at the pointer. The chrome is composited over pages, so it may extend over them. */
export function openMenu(e: MouseEvent, items: MenuItem[]) {
  e.preventDefault();
  e.stopPropagation();
  openMenuAt(e.clientX, e.clientY, items);
}

export function openMenuAt(x: number, y: number, items: MenuItem[]) {
  if (!menu()) trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  last = { x: Math.max(6, Math.min(x, window.innerWidth - MENU_W - 6)), y };
  setMenu({ ...last, items });
}

/** Replaces the open menu in place (e.g. a confirmation step). */
export function reopenMenu(items: MenuItem[]) {
  queueMicrotask(() => setMenu({ ...last, items }));
}

export const closeMenu = () => setMenu(null);

export function MenuHost() {
  let el: HTMLDivElement | undefined;
  const onDown = (e: PointerEvent) => {
    if (menu() && el && !el.contains(e.target as Node)) closeMenu();
  };
  const onKey = (e: KeyboardEvent) => {
    if (!menu() || !el || e.defaultPrevented || e.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      closeMenu();
      trigger?.focus({ preventScroll: true });
      return;
    }
    if (e.target instanceof HTMLInputElement && e.key !== "Tab") return;
    if (!["ArrowDown", "ArrowUp", "Home", "End", "Tab"].includes(e.key)) return;
    const controls = [...el.querySelectorAll<HTMLElement>("button:enabled, input:enabled")];
    if (!controls.length) return;
    e.preventDefault();
    const i = controls.indexOf(document.activeElement as HTMLElement);
    const backwards = e.key === "ArrowUp" || (e.key === "Tab" && e.shiftKey);
    const next = e.key === "Home" ? 0 : e.key === "End" ? controls.length - 1
      : (Math.max(i, backwards ? 0 : -1) + (backwards ? -1 : 1) + controls.length) % controls.length;
    controls[next].focus();
  };
  window.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey);
  window.addEventListener("blur", closeMenu);
  onCleanup(() => {
    window.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("blur", closeMenu);
  });

  return (
    <Show when={menu()} keyed>
      {(m) => (
        <div
          ref={(node) => {
            el = node;
            // Keep the menu on screen vertically once its height is known.
            requestAnimationFrame(() => {
              if (!node.isConnected) return;
              node.style.top = `${Math.max(6, Math.min(m.y, window.innerHeight - node.offsetHeight - 6))}px`;
              if (!node.contains(document.activeElement)) node.focus({ preventScroll: true });
            });
          }}
          class="menu"
          role="menu"
          tabIndex={-1}
          data-overlay
          style={{ left: `${m.x}px`, top: `${m.y}px`, width: `${MENU_W}px` }}
        >
          <For each={m.items}>
            {(item) => {
              if ("separator" in item) return <div class="menu-sep" />;
              if ("heading" in item) return <div class="menu-heading">{item.heading}</div>;
              if ("custom" in item) return item.custom();
              return (
                <button
                  class="menu-item"
                  classList={{ danger: !!item.danger }}
                  role="menuitem"
                  disabled={item.disabled}
                  onClick={() => {
                    closeMenu();
                    item.onSelect();
                  }}
                >
                  {item.checked !== undefined && <span class="menu-check">{item.checked ? "✓" : ""}</span>}
                  <span>{item.label}</span>
                  <Show when={item.hint}><span class="menu-hint">{item.hint}</span></Show>
                </button>
              );
            }}
          </For>
        </div>
      )}
    </Show>
  );
}
