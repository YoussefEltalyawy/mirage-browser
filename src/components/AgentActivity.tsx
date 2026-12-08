import { createEffect, For, onCleanup, Show } from "solid-js";
import type { AgentActivityEntry } from "../ipc";

const GLYPHS: Record<AgentActivityEntry["kind"], string> = {
  open: "↗",
  click: "•",
  type: "⌨",
  key: "↵",
  download: "↓",
  dialog: "◉",
  task: "·",
};

function localTime(timestamp: number): string {
  const date = new Date(timestamp);
  return [date.getHours(), date.getMinutes(), date.getSeconds()].map((part) => String(part).padStart(2, "0")).join(":");
}

export function AgentActivity(p: { entries: AgentActivityEntry[] }) {
  let list: HTMLDivElement | undefined;

  createEffect(() => {
    const entries = p.entries;
    entries.length;
    entries[entries.length - 1]?.t;
    const frame = requestAnimationFrame(() => {
      if (list) list.scrollTop = list.scrollHeight;
    });
    onCleanup(() => cancelAnimationFrame(frame));
  });

  return (
    <div class="m-agent-activity" ref={(el) => (list = el)} role="log" aria-live="polite">
      <Show when={p.entries.length > 0} fallback={<div class="m-agent-activity-empty">No activity recorded yet.</div>}>
        <For each={p.entries}>
          {(entry) => (
            <div class="m-agent-activity-row">
              <span class="m-agent-activity-kind" aria-label={entry.kind}>{GLYPHS[entry.kind]}</span>
              <time class="m-agent-activity-time">{localTime(entry.t)}</time>
              <span class="m-agent-activity-text">{entry.text}</span>
            </div>
          )}
        </For>
      </Show>
    </div>
  );
}
