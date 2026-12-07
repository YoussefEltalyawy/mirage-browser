import { createEffect, createSignal, onCleanup, Show } from "solid-js";
import { act, on } from "../ipc";
import { activeTab } from "../store";
import { Button } from "./ui";

export default function ZoomPill() {
  const [zoom, setZoom] = createSignal<{ tab: number; percent: number } | null>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;

  const hide = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    setZoom(null);
  };

  onCleanup(
    on("zoom", (message) => {
      if (activeTab()?.id !== message.tab) return;
      if (timer !== undefined) clearTimeout(timer);
      setZoom({ tab: message.tab, percent: message.percent });
      timer = setTimeout(() => {
        timer = undefined;
        setZoom(null);
      }, 2000);
    }),
  );
  createEffect(() => {
    if (zoom() && activeTab()?.id !== zoom()!.tab) hide();
  });
  onCleanup(() => {
    if (timer !== undefined) clearTimeout(timer);
  });

  return (
    <Show when={zoom() && activeTab()?.id === zoom()!.tab}>
      <div class="zoom-pill" data-overlay="" role="status" aria-live="polite">
        <span>{zoom()!.percent}%</span>
        <Button variant="ghost" onClick={() => act({ type: "zoomReset" })}>Reset</Button>
      </div>
    </Show>
  );
}
