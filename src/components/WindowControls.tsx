import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "../ipc";
import { CapClose, CapMax, CapMin, CapRestore } from "./icons";

export default function WindowControls() {
  const [maximized, setMaximized] = createSignal(false);
  const win = isTauri ? getCurrentWindow() : null;

  onMount(async () => {
    if (!win) return;
    setMaximized(await win.isMaximized());
    const off = await win.onResized(async () => setMaximized(await win.isMaximized()));
    onCleanup(off);
  });

  return (
    <div class="caption">
      <button class="cap" title="Minimize" onClick={() => win?.minimize()}><CapMin /></button>
      <button class="cap" title={maximized() ? "Restore" : "Maximize"} onClick={() => win?.toggleMaximize()}>
        <Show when={maximized()} fallback={<CapMax />}><CapRestore /></Show>
      </button>
      <button class="cap cap-close" title="Close" onClick={() => win?.close()}><CapClose /></button>
    </div>
  );
}
