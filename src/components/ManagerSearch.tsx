import { onCleanup, Show } from "solid-js";
import { commandOpen, overviewOpen } from "../store";
import { IconClose } from "./icons";
import { IconButton, SearchField } from "./ui";

export function ManagerSearch(p: {
  value: string;
  onInput: (value: string) => void;
  placeholder: string;
  primary?: () => boolean;
  ref?: (input: HTMLInputElement) => void;
  onEnter?: () => void;
}) {
  let input!: HTMLInputElement;
  const clear = () => {
    p.onInput("");
    input.focus();
  };
  if (p.primary) {
    const shortcut = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.altKey || !p.primary?.() || commandOpen() || overviewOpen()) return;
      if (input.closest(".split-pane:not(.active)")) return;
      if (e.key === "/" && !e.ctrlKey && !e.metaKey) {
        if (e.target instanceof Element && e.target.closest("input, textarea, select, [contenteditable]")) return;
      } else if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.key.toLowerCase() !== "f") return;
      // The global chrome shortcut handler also dispatches Ctrl+F to the page.
      e.preventDefault();
      e.stopImmediatePropagation();
      input.focus();
      input.select();
    };
    window.addEventListener("keydown", shortcut, true);
    onCleanup(() => window.removeEventListener("keydown", shortcut, true));
  }
  return (
    <span class="mgr-search">
      <SearchField
        value={p.value}
        onInput={p.onInput}
        placeholder={p.placeholder}
        kbd={p.primary && !p.value ? "/" : undefined}
        ref={(el) => {
          input = el;
          el.setAttribute("aria-label", p.placeholder);
          p.ref?.(el);
        }}
        onKeyDown={(e) => {
          if (e.isComposing) return;
          if (e.key === "Escape" && p.value) {
            e.preventDefault();
            e.stopPropagation();
            clear();
          } else if (e.key === "Enter" && p.onEnter) {
            e.preventDefault();
            p.onEnter();
          }
        }}
      />
      <Show when={p.value}>
        <IconButton title="Clear search" onClick={clear}><IconClose /></IconButton>
      </Show>
    </span>
  );
}
