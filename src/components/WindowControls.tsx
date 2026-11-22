import { createSignal, onCleanup, Show } from "solid-js";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "../ipc";
import { CapClose, CapMax, CapMin, CapRestore } from "./icons";

export default function WindowControls() {
  const [maximized, setMaximized] = createSignal(false);
  const win = isTauri ? getCurrentWindow() : null;

  if (win) {
    let pending = false;
    const sync = () => {
      if (pending) return;
      pending = true;
      requestAnimationFrame(async () => {
        pending = false;
        setMaximized(await win.isMaximized());
      });
    };
    sync();
    const off = win.onResized(sync);
    onCleanup(() => void off.then((f) => f()));
  }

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
