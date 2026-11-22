import { For, Show } from "solid-js";
import { act, type Tab } from "../ipc";
import { state } from "../store";
import { IconClose, IconGlobe, IconPlus, IconSpeaker } from "./icons";

function tabTitle(t: Tab): string {
  if (t.title) return t.title;
  try {
    return new URL(t.url).host || t.url;
  } catch {
    return t.url;
  }
}

function TabRow(p: { tab: Tab }) {
  const active = () => state.active === p.tab.id;
  return (
    <div
      class="tab"
      classList={{ active: active(), dormant: p.tab.life === "discarded" }}
      role="tab"
      aria-selected={active()}
      title={tabTitle(p.tab)}
      onMouseDown={(e) => {
        if (e.button === 0) act({ type: "activate", id: p.tab.id });
        if (e.button === 1) e.preventDefault();
      }}
      onAuxClick={(e) => e.button === 1 && act({ type: "closeTab", id: p.tab.id })}
    >
      <span class="tab-icon" classList={{ spinning: p.tab.loading }}>
        <Show when={p.tab.favicon} fallback={<IconGlobe />}>
          <img src={p.tab.favicon!} alt="" width="16" height="16" draggable={false} />
        </Show>
      </span>
      <span class="tab-title">{tabTitle(p.tab)}</span>
      <Show when={p.tab.audible}>
        <span class="tab-audio"><IconSpeaker /></span>
      </Show>
      <button
        class="tab-close"
        title="Close tab"
        onMouseDown={(e) => e.stopPropagation()}
        onClick={() => act({ type: "closeTab", id: p.tab.id })}
      >
        <IconClose />
      </button>
    </div>
  );
}

export default function TabList() {
  return (
    <div class="tabs" role="tablist">
      <button class="tab new-tab" onClick={() => act({ type: "newTab" })}>
        <span class="tab-icon"><IconPlus /></span>
        <span class="tab-title">New Tab</span>
      </button>
      <For each={state.tabs}>{(tab) => <TabRow tab={tab} />}</For>
    </div>
  );
}
