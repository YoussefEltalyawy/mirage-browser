import { Show } from "solid-js";
import { act } from "../ipc";
import { activeTab } from "../store";
import { IconBack, IconForward, IconReload, IconStop } from "./icons";

/** Back / forward / reload, shared by the sidebar and the top bar. */
export default function NavButtons() {
  const tab = activeTab;
  let reload!: HTMLButtonElement;
  return (
    <>
      <button class="icon-btn nudge-left" title="Back (Alt+Left)" disabled={!tab()?.canGoBack} onClick={() => act({ type: "back" })}>
        <IconBack />
      </button>
      <button class="icon-btn nudge-right" title="Forward (Alt+Right)" disabled={!tab()?.canGoForward} onClick={() => act({ type: "forward" })}>
        <IconForward />
      </button>
      <Show
        when={tab()?.loading}
        fallback={
          <button
            ref={reload}
            class="icon-btn spin-on-click"
            title="Reload (Ctrl+R)"
            disabled={!tab()}
            onClick={() => {
              reload.classList.remove("spin");
              void reload.offsetWidth;
              reload.classList.add("spin");
              act({ type: "reload" });
            }}
          >
            <IconReload />
          </button>
        }
      >
        <button class="icon-btn" title="Stop" onClick={() => act({ type: "stop" })}>
          <IconStop />
        </button>
      </Show>
    </>
  );
}
