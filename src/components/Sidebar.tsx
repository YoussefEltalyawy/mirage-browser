import { Show } from "solid-js";
import { act } from "../ipc";
import { currentSpace, setSettingsOpen, settingsOpen, state } from "../store";
import { IconGear, IconMirage, IconSearch, IconSidebar } from "./icons";
import ExtensionsButton from "./Extensions";
import BookmarksButton from "./Bookmarks";
import NavButtons from "./NavButtons";
import Omnibox from "./Omnibox";
import { SpaceBar, SpaceHeader } from "./Spaces";
import TabList, { EssentialGrid } from "./TabList";

export default function Sidebar() {
  return (
    <aside class="sidebar">
      <div class="toolbar">
        <button
          class="icon-btn brand-btn"
          title="Mirage — Settings (Ctrl+,)"
          onClick={() => setSettingsOpen(!settingsOpen())}
        >
          <IconMirage />
        </button>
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
          <NavButtons />
          <div class="drag-fill" data-drag />
          <button class="icon-btn" title="Toggle sidebar (Ctrl+S)" onClick={() => act({ type: "toggleSidebar" })}>
            <IconSidebar />
          </button>
        </Show>
      </div>
      <Show when={!state.settings.navInPage}>
        <div class="omni-row">
          <Omnibox />
          <BookmarksButton />
          <ExtensionsButton />
        </div>
      </Show>
      <Show when={!currentSpace()?.private}>
        <EssentialGrid />
      </Show>
      <SpaceHeader />
      <TabList />
      <div class="sidebar-fill" data-drag />
      <div class="sidebar-foot">
        <SpaceBar />
        <button
          class="icon-btn gear"
          classList={{ active: settingsOpen() }}
          title="Settings (Ctrl+,)"
          onClick={() => setSettingsOpen(!settingsOpen())}
        >
          <IconGear />
        </button>
      </div>
    </aside>
  );
}
