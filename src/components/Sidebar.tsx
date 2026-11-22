import { Show } from "solid-js";
import { act } from "../ipc";
import { activeTab } from "../store";
import { IconBack, IconForward, IconReload, IconSidebar, IconStop } from "./icons";
import Omnibox from "./Omnibox";
import { SpaceBar, SpaceHeader } from "./Spaces";
import TabList from "./TabList";
import ExtensionsButton from "./Extensions";
import WindowControls from "./WindowControls";

export default function Sidebar() {
  const tab = activeTab;
  return (
    <aside class="sidebar">
      <div class="toolbar">
        <button class="icon-btn" title="Toggle sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
          <IconSidebar />
        </button>
        <button class="icon-btn" title="Back" disabled={!tab()?.canGoBack} onClick={() => act({ type: "back" })}>
          <IconBack />
        </button>
        <button class="icon-btn" title="Forward" disabled={!tab()?.canGoForward} onClick={() => act({ type: "forward" })}>
          <IconForward />
        </button>
        <Show
          when={tab()?.loading}
          fallback={
            <button class="icon-btn" title="Reload" disabled={!tab()} onClick={() => act({ type: "reload" })}>
              <IconReload />
            </button>
          }
        >
          <button class="icon-btn" title="Stop" onClick={() => act({ type: "stop" })}>
            <IconStop />
          </button>
        </Show>
        <div class="drag-fill" data-drag />
        <WindowControls />
      </div>
      <div class="omni-row">
        <Omnibox />
        <ExtensionsButton />
      </div>
      <SpaceHeader />
      <TabList />
      <div class="sidebar-fill" data-drag />
      <SpaceBar />
    </aside>
  );
}
