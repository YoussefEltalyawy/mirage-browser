import { Show } from "solid-js";
import { act } from "../ipc";
import { setSettingsOpen, state } from "../store";
import { IconGear, IconSidebar } from "./icons";
import ExtensionsButton from "./Extensions";
import NavButtons from "./NavButtons";
import Omnibox from "./Omnibox";
import { SpaceBar, SpaceHeader } from "./Spaces";
import TabList from "./TabList";

export default function Sidebar() {
  return (
    <aside class="sidebar">
      <div class="toolbar">
        <button class="icon-btn" title="Toggle sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
          <IconSidebar />
        </button>
        <Show when={!state.settings.navInPage}>
          <NavButtons />
        </Show>
        <div class="drag-fill" data-drag />
      </div>
      <Show when={!state.settings.navInPage}>
        <div class="omni-row">
          <Omnibox />
          <ExtensionsButton />
        </div>
      </Show>
      <SpaceHeader />
      <TabList />
      <div class="sidebar-fill" data-drag />
      <div class="sidebar-foot">
        <SpaceBar />
        <button class="icon-btn gear" title="Settings (Ctrl+,)" onClick={() => setSettingsOpen(true)}>
          <IconGear />
        </button>
      </div>
    </aside>
  );
}
