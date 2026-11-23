import { Show } from "solid-js";
import { act } from "../ipc";
import { setSettingsOpen, state } from "../store";
import { IconGear, IconSearch, IconSidebar } from "./icons";
import ExtensionsButton from "./Extensions";
import NavButtons from "./NavButtons";
import Omnibox from "./Omnibox";
import { SpaceBar, SpaceHeader } from "./Spaces";
import TabList, { EssentialGrid } from "./TabList";

export default function Sidebar() {
  return (
    <aside class="sidebar">
      <div class="toolbar">
        <Show
          when={!state.settings.navInPage}
          fallback={
            <>
              <div class="drag-fill" data-drag />
              <button class="icon-btn" title="Command bar (Ctrl+K)" onClick={() => act({ type: "commandBar" })}>
                <IconSearch />
              </button>
              <button class="icon-btn" title="Toggle sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
                <IconSidebar />
              </button>
            </>
          }
        >
          <button class="icon-btn" title="Toggle sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
            <IconSidebar />
          </button>
          <NavButtons />
          <div class="drag-fill" data-drag />
        </Show>
      </div>
      <Show when={!state.settings.navInPage}>
        <div class="omni-row">
          <Omnibox />
          <ExtensionsButton />
        </div>
      </Show>
      <EssentialGrid />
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
