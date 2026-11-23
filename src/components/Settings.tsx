import { For, onCleanup, Show } from "solid-js";
import { act, type Settings as S } from "../ipc";
import { currentSpace, setSettingsOpen, settingsOpen, state } from "../store";

const PRESETS = [262, 228, 200, 172, 152, 96, 46, 24, 0, 340, 300];

function Segmented<T extends string>(p: { value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <div class="seg" role="radiogroup">
      <For each={p.options}>
        {([v, label]) => (
          <button class="seg-item" classList={{ on: p.value === v }} role="radio" aria-checked={p.value === v} onClick={() => p.onChange(v)}>
            {label}
          </button>
        )}
      </For>
    </div>
  );
}

const set = (patch: Partial<S>) => act({ type: "updateSettings", patch });

export default function SettingsPanel() {
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && settingsOpen()) setSettingsOpen(false);
    if (e.ctrlKey && e.key === ",") {
      e.preventDefault();
      setSettingsOpen(!settingsOpen());
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));

  const close = () => {
    setSettingsOpen(false);
    act({ type: "focusContent" });
  };

  return (
    <Show when={settingsOpen()}>
      <div class="dialog-backdrop" onPointerDown={(e) => e.target === e.currentTarget && close()}>
        <div class="dialog settings" role="dialog" aria-label="Settings">
          <div class="settings-head">
            <p class="dialog-title">Settings</p>
            <button class="btn" onClick={close}>Done</button>
          </div>

          <p class="settings-label">Theme</p>
          <Segmented value={state.settings.theme} options={[["system", "System"], ["light", "Light"], ["dark", "Dark"]]} onChange={(theme) => set({ theme })} />

          <Show when={currentSpace()}>
            {(space) => (
              <>
                <p class="settings-label">Colour of “{space().name}”</p>
                <div class="hue-presets">
                  <For each={PRESETS}>
                    {(hue) => (
                      <button
                        class="swatch big"
                        classList={{ selected: Math.abs(space().hue - hue) < 3 }}
                        style={{ "--h": hue }}
                        title={`Hue ${hue}`}
                        onClick={() => act({ type: "updateSpace", id: space().id, hue })}
                      />
                    )}
                  </For>
                </div>
                <input
                  class="hue-slider"
                  type="range"
                  min="0"
                  max="359"
                  value={space().hue}
                  aria-label="Custom colour"
                  onInput={(e) => act({ type: "updateSpace", id: space().id, hue: Number(e.currentTarget.value) })}
                />
              </>
            )}
          </Show>

          <p class="settings-label">Colour strength</p>
          <input
            class="range"
            type="range"
            min="0"
            max="100"
            value={Math.round(state.settings.tint * 100)}
            aria-label="Colour strength"
            onInput={(e) => set({ tint: Number(e.currentTarget.value) / 100 })}
          />

          <p class="settings-label">Navigation bar</p>
          <Segmented
            value={state.settings.navInPage ? "top" : "side"}
            options={[["side", "In the sidebar"], ["top", "Above the page"]]}
            onChange={(v) => set({ navInPage: v === "top" })}
          />

          <Show when={state.settings.navInPage}>
            <p class="settings-label">Top bar style</p>
            <Segmented
              value={state.settings.navStyle}
              options={[
                ["mirage", "Mirage (Framed)"],
                ["aside", "Aside (Matches site)"],
              ]}
              onChange={(navStyle) => set({ navStyle })}
            />
          </Show>

          <p class="settings-label">Search engine</p>
          <Segmented
            value={state.settings.search}
            options={[["google", "Google"], ["bing", "Bing"], ["duckduckgo", "DuckDuckGo"], ["brave", "Brave"]]}
            onChange={(search) => set({ search })}
          />

          <p class="settings-hint">
            Shortcuts: <kbd>Ctrl</kbd> <kbd>T</kbd> command bar · <kbd>Ctrl</kbd> <kbd>S</kbd> sidebar · <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>D</kbd> essential ·{" "}
            <kbd>Ctrl</kbd> <kbd>D</kbd> pin · <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>S</kbd> screenshot · <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>C</kbd> copy link
          </p>
        </div>
      </div>
    </Show>
  );
}
