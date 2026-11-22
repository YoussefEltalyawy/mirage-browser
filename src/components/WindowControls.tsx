import { Show } from "solid-js";
import { windowOp } from "../ipc";
import { maxHover, maximized } from "../store";
import { CapClose, CapMax, CapMin, CapRestore } from "./icons";

export default function WindowControls() {
  return (
    <div class="caption">
      <button class="cap" title="Minimize" onClick={() => windowOp("minimize")}><CapMin /></button>
      {/* data-max: the host reports HTMAXBUTTON here, which enables Windows 11 snap layouts. */}
      <button class="cap" classList={{ hover: maxHover() }} data-max title={maximized() ? "Restore" : "Maximize"} onClick={() => windowOp("toggleMaximize")}>
        <Show when={maximized()} fallback={<CapMax />}><CapRestore /></Show>
      </button>
      <button class="cap cap-close" title="Close" onClick={() => windowOp("close")}><CapClose /></button>
    </div>
  );
}
