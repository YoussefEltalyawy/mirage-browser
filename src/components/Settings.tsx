import { For, onCleanup, Show } from "solid-js";
import { act, downloadOp, extensionOp, on, screenshotOp, type Settings as S } from "../ipc";
import {
  activeTab,
  currentSpace,
  defaultScreenshotDir,
  downloadsDir,
  extensions,
  setSettingsOpen,
  setSettingsSection,
  settingsOpen,
  settingsSection,
  state,
  vault,
} from "../store";
import { IconBot, IconCamera, IconClose, IconDownload, IconGlobe, IconKey, IconMoon, IconPlus, IconPuzzle, IconSidebar, IconSun } from "./icons";
import { AgentsSettings } from "./AgentsSettings";
import { PasswordsSettings } from "./Passwords";

const PRESETS = [262, 228, 200, 172, 152, 96, 46, 24, 0, 340, 300];
const STORE_URL = "https://chromewebstore.google.com/category/extensions";

const set = (patch: Partial<S>) => act({ type: "updateSettings", patch });

const SHORTCUTS: [string, string][] = [
  ["Command bar / New tab", "Ctrl + T / Ctrl + K"],
  ["Focus address bar", "Ctrl + L"],
  ["Close / Unload tab", "Ctrl + W"],
  ["Reopen closed tab", "Ctrl + Shift + T"],
  ["Pin / Unpin tab to space", "Ctrl + D"],
  ["Add / Remove Essential tab", "Ctrl + Shift + D"],
  ["Toggle sidebar", "Ctrl + S"],
  ["Switch tabs", "Ctrl + Tab / Ctrl + 1–9"],
  ["Switch spaces", "Ctrl + Shift + 1–9"],
  ["Screenshot area", "Ctrl + Shift + S"],
  ["Copy page link", "Ctrl + Shift + C"],
  ["Open & Edit PDF", "Ctrl + O"],
  ["Downloads", "Ctrl + J"],
  ["Spaces overview", "Ctrl + Shift + O"],
  ["Settings", "Ctrl + ,"],
];

export default function SettingsPage() {
  const sec = settingsSection;
  const setSec = setSettingsSection;

  const close = () => {
    setSettingsOpen(false);
    act({ type: "focusContent" });
  };

  return (
    <div class="settings-page" data-overlay>
      <nav class="st-nav" aria-label="Settings sections">
        <div class="st-brand">
          <img class="st-logo" src="/mirage-icon.png" alt="" draggable={false} />
          <div>
            <p class="st-brand-name">Mirage</p>
            <p class="st-brand-sub">Settings</p>
          </div>
        </div>

        <button class="st-nav-item" classList={{ on: sec() === "appearance" }} onClick={() => setSec("appearance")}>
          <IconSun />
          <span>Appearance</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "layout" }} onClick={() => setSec("layout")}>
          <IconSidebar />
          <span>Layout & Tabs</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "screenshots" }} onClick={() => setSec("screenshots")}>
          <IconCamera />
          <span>Screenshots</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "downloads" }} onClick={() => setSec("downloads")}>
          <IconDownload />
          <span>Downloads</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "passwords" }} onClick={() => setSec("passwords")}>
          <IconKey />
          <span>Passwords</span>
          <Show when={vault().items.length > 0}>
            <span class="st-badge">{vault().items.length}</span>
          </Show>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "agents" }} onClick={() => setSec("agents")}>
          <IconBot />
          <span>AI Agents</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "search" }} onClick={() => setSec("search")}>
          <IconGlobe />
          <span>Search</span>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "extensions" }} onClick={() => setSec("extensions")}>
          <IconPuzzle />
          <span>Extensions</span>
          <Show when={extensions().length > 0}>
            <span class="st-badge">{extensions().length}</span>
          </Show>
        </button>
        <button class="st-nav-item" classList={{ on: sec() === "shortcuts" }} onClick={() => setSec("shortcuts")}>
          <span class="st-kbd-glyph">⌘</span>
          <span>Shortcuts</span>
        </button>

        <div class="st-nav-spacer" />
        <Show when={activeTab()}>
          <button class="st-back-btn" onClick={close}>
            <span>Back to tab</span>
            <kbd>Esc</kbd>
          </button>
        </Show>
      </nav>

      <div class="st-main">
        <div class="st-content">
          <Show when={sec() === "appearance"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Appearance</h1>
                <p class="st-desc">Customize Mirage's theme, window glass material, and space colors.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-card-head">
                <h2>Color Mode</h2>
                <p>Applies to Mirage's interface and websites that follow system preference.</p>
              </div>
              <div class="st-choice-grid cols-3">
                <button
                  class="st-choice"
                  classList={{ on: state.settings.theme === "light" }}
                  onClick={() => set({ theme: "light" })}
                >
                  <div class="st-preview preview-light">
                    <div class="pv-side"><div class="pv-pill" /></div>
                    <div class="pv-page" />
                  </div>
                  <div class="st-choice-meta">
                    <IconSun />
                    <span>Light</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.theme === "dark" }}
                  onClick={() => set({ theme: "dark" })}
                >
                  <div class="st-preview preview-dark">
                    <div class="pv-side"><div class="pv-pill" /></div>
                    <div class="pv-page" />
                  </div>
                  <div class="st-choice-meta">
                    <IconMoon />
                    <span>Dark</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.theme === "system" }}
                  onClick={() => set({ theme: "system" })}
                >
                  <div class="st-preview preview-split">
                    <div class="pv-side"><div class="pv-pill" /></div>
                    <div class="pv-page" />
                  </div>
                  <div class="st-choice-meta">
                    <span>System</span>
                  </div>
                </button>
              </div>
            </section>

            <section class="st-card">
              <div class="st-card-head">
                <h2>Window Material</h2>
                <p>Choose between translucent Windows Acrylic blur, subtle Mica, or opaque matte surfaces.</p>
              </div>
              <div class="st-choice-grid cols-3">
                <button
                  class="st-choice"
                  classList={{ on: state.settings.material === "acrylic" }}
                  onClick={() => set({ material: "acrylic" })}
                >
                  <div class="st-mat-swatch mat-acrylic" />
                  <div class="st-choice-text">
                    <strong>Acrylic Glass</strong>
                    <span>Frosted translucent blur</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.material === "mica" }}
                  onClick={() => set({ material: "mica" })}
                >
                  <div class="st-mat-swatch mat-mica" />
                  <div class="st-choice-text">
                    <strong>Mica</strong>
                    <span>Subtle desktop tint</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.material === "solid" }}
                  onClick={() => set({ material: "solid" })}
                >
                  <div class="st-mat-swatch mat-solid" />
                  <div class="st-choice-text">
                    <strong>Solid Matte</strong>
                    <span>Opaque Arc finish</span>
                  </div>
                </button>
              </div>
            </section>

            <Show when={currentSpace()}>
              {(space) => (
                <section class="st-card">
                  <div class="st-card-head">
                    <h2>Space Color — “{space().name}”</h2>
                    <p>Each space has its own atmosphere. Websites themselves are never tinted.</p>
                  </div>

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

                  <div class="st-slider-row">
                    <span>Hue</span>
                    <input
                      class="hue-slider"
                      type="range"
                      min="0"
                      max="359"
                      value={space().hue}
                      aria-label="Custom space hue"
                      onInput={(e) => act({ type: "updateSpace", id: space().id, hue: Number(e.currentTarget.value) })}
                    />
                    <span class="st-val">{space().hue}°</span>
                  </div>

                  <div class="st-slider-row">
                    <span>Intensity</span>
                    <input
                      class="range"
                      type="range"
                      min="0"
                      max="100"
                      value={Math.round(state.settings.tint * 100)}
                      aria-label="Color intensity"
                      onInput={(e) => set({ tint: Number(e.currentTarget.value) / 100 })}
                    />
                    <span class="st-val">{Math.round(state.settings.tint * 100)}%</span>
                  </div>
                </section>
              )}
            </Show>
          </Show>

          <Show when={sec() === "layout"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Layout & Tabs</h1>
                <p class="st-desc">Configure where navigation controls live and how the top bar blends with websites.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-card-head">
                <h2>Navigation Bar Position</h2>
                <p>Keep the URL bar and navigation buttons inside the Arc-style sidebar, or place them above the page.</p>
              </div>
              <div class="st-choice-grid cols-2">
                <button
                  class="st-choice"
                  classList={{ on: !state.settings.navInPage }}
                  onClick={() => set({ navInPage: false })}
                >
                  <div class="st-choice-text">
                    <strong>Compact Sidebar</strong>
                    <span>Address bar, Essential tiles, and tabs all live in the vertical sidebar.</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.navInPage }}
                  onClick={() => set({ navInPage: true })}
                >
                  <div class="st-choice-text">
                    <strong>Above the Page</strong>
                    <span>Navigation and URL bar sit in the top bar while the sidebar focuses on tabs.</span>
                  </div>
                </button>
              </div>
            </section>

            <Show when={state.settings.navInPage}>
              <section class="st-card">
                <div class="st-card-head">
                  <h2>Top Bar Style</h2>
                  <p>Framed keeps a rounded card around pages; Adaptive goes edge-to-edge and matches the active site's header color.</p>
                </div>
                <div class="st-choice-grid cols-2">
                  <button
                    class="st-choice"
                    classList={{ on: state.settings.navStyle === "framed" }}
                    onClick={() => set({ navStyle: "framed" })}
                  >
                    <div class="st-choice-text">
                      <strong>Framed</strong>
                      <span>Inset page card with rounded corners and space-colored frame.</span>
                    </div>
                  </button>

                  <button
                    class="st-choice"
                    classList={{ on: state.settings.navStyle === "adaptive" }}
                    onClick={() => set({ navStyle: "adaptive" })}
                  >
                    <div class="st-choice-text">
                      <strong>Adaptive</strong>
                      <span>Flush viewport; top bar adopts the website's header color with auto-contrast icons.</span>
                    </div>
                  </button>
                </div>
              </section>
            </Show>

            <section class="st-card">
              <div class="st-row-between">
                <div>
                  <h2>Auto-Hide Sidebar</h2>
                  <p class="st-sub">Collapse the sidebar and slide it out smoothly whenever you hover the left edge.</p>
                </div>
                <button class="btn" onClick={() => act({ type: "toggleSidebar" })}>
                  {state.sidebarCollapsed ? "Pin Sidebar Open" : "Collapse Sidebar"}
                </button>
              </div>
            </section>
          </Show>

          <Show when={sec() === "screenshots"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Screenshots</h1>
                <p class="st-desc">Configure what happens when you capture an area, visible page, or full page.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-card-head">
                <h2>Default Behavior</h2>
                <p>Choose whether screenshots are copied to your clipboard, saved as PNG files, or both.</p>
              </div>
              <div class="st-choice-grid cols-3">
                <button
                  class="st-choice"
                  classList={{ on: (state.settings.screenshotAction || "both") === "both" }}
                  onClick={() => set({ screenshotAction: "both" })}
                >
                  <div class="st-choice-text">
                    <strong>Copy & Save</strong>
                    <span>Copy to clipboard and save a PNG file to your folder.</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.screenshotAction === "copy" }}
                  onClick={() => set({ screenshotAction: "copy" })}
                >
                  <div class="st-choice-text">
                    <strong>Copy Only</strong>
                    <span>Copy directly to clipboard without saving files to disk.</span>
                  </div>
                </button>

                <button
                  class="st-choice"
                  classList={{ on: state.settings.screenshotAction === "save" }}
                  onClick={() => set({ screenshotAction: "save" })}
                >
                  <div class="st-choice-text">
                    <strong>Save Only</strong>
                    <span>Save PNG file to disk without overwriting your clipboard.</span>
                  </div>
                </button>
              </div>
            </section>

            <section class="st-card" classList={{ muted: state.settings.screenshotAction === "copy" }}>
              <div class="st-card-head">
                <h2>Save Location</h2>
                <p>
                  {state.settings.screenshotAction === "copy"
                    ? "Currently set to Copy Only — files won't be written to disk unless Copy & Save or Save Only is selected."
                    : "Where Mirage saves captured PNG screenshots."}
                </p>
              </div>
              <div class="shot-dir-row">
                <code class="shot-dir-path" title={state.settings.screenshotDir || defaultScreenshotDir()}>
                  {state.settings.screenshotDir || defaultScreenshotDir()}
                </code>
                <button type="button" class="btn" onClick={() => screenshotOp("pickDir")}>
                  Choose Folder…
                </button>
                <button type="button" class="btn" onClick={() => screenshotOp("openDir")}>
                  Open Folder
                </button>
                <Show when={state.settings.screenshotDir.trim().length > 0}>
                  <button
                    type="button"
                    class="btn"
                    title="Reset to Pictures\Mirage"
                    onClick={() => set({ screenshotDir: "" })}
                  >
                    Reset
                  </button>
                </Show>
              </div>
            </section>
          </Show>

          <Show when={sec() === "downloads"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Downloads</h1>
                <p class="st-desc">Where Mirage saves downloaded files and when the downloads panel appears.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-card-head">
                <h2>Save Location</h2>
                <p>Folder for completed downloads. Leave empty to use your Windows Downloads folder.</p>
              </div>
              <div class="shot-dir-row">
                <code class="shot-dir-path" title={state.settings.downloadDir || downloadsDir() || "Downloads"}>
                  {state.settings.downloadDir || downloadsDir() || "Downloads"}
                </code>
                <button type="button" class="btn" onClick={() => downloadOp("pickDir")}>
                  Choose Folder…
                </button>
                <button type="button" class="btn" onClick={() => downloadOp("openDir")}>
                  Open Folder
                </button>
                <Show when={state.settings.downloadDir.trim().length > 0}>
                  <button type="button" class="btn" title="Reset to the Downloads folder" onClick={() => set({ downloadDir: "" })}>
                    Reset
                  </button>
                </Show>
              </div>
            </section>

            <section class="st-card">
              <div class="st-row-between">
                <div>
                  <h2>Ask where to save each file</h2>
                  <p class="st-sub">Show a save dialog before every download starts.</p>
                </div>
                <button
                  type="button"
                  class="pw-switch"
                  role="switch"
                  aria-checked={state.settings.downloadAsk}
                  classList={{ on: state.settings.downloadAsk }}
                  onClick={() => set({ downloadAsk: !state.settings.downloadAsk })}
                >
                  <span class="pw-switch-knob" />
                </button>
              </div>
              <div class="st-row-between">
                <div>
                  <h2>Show downloads when a download starts</h2>
                  <p class="st-sub">Open the downloads panel automatically for new downloads.</p>
                </div>
                <button
                  type="button"
                  class="pw-switch"
                  role="switch"
                  aria-checked={state.settings.downloadOpenPanel}
                  classList={{ on: state.settings.downloadOpenPanel }}
                  onClick={() => set({ downloadOpenPanel: !state.settings.downloadOpenPanel })}
                >
                  <span class="pw-switch-knob" />
                </button>
              </div>
            </section>
          </Show>

          <Show when={sec() === "passwords"}>
            <PasswordsSettings onClose={close} />
          </Show>

          <Show when={sec() === "agents"}>
            <AgentsSettings onClose={close} />
          </Show>

          <Show when={sec() === "search"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Search</h1>
                <p class="st-desc">Choose the search engine used by the address bar and Command Bar.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-list">
                <For
                  each={[
                    ["google", "Google", "google.com"],
                    ["duckduckgo", "DuckDuckGo", "duckduckgo.com — privacy-focused"],
                    ["brave", "Brave Search", "search.brave.com — independent index"],
                    ["bing", "Microsoft Bing", "bing.com"],
                  ] as const}
                >
                  {([id, name, sub]) => (
                    <button
                      class="st-list-row"
                      classList={{ on: state.settings.search === id }}
                      onClick={() => set({ search: id })}
                    >
                      <div>
                        <strong>{name}</strong>
                        <span>{sub}</span>
                      </div>
                      <span class="st-radio" classList={{ on: state.settings.search === id }} />
                    </button>
                  )}
                </For>
              </div>
            </section>
          </Show>

          <Show when={sec() === "extensions"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Extensions</h1>
                <p class="st-desc">Install extensions directly from the Chrome Web Store.</p>
              </div>
              <button
                class="btn primary"
                onClick={() => {
                  setSettingsOpen(false);
                  act({ type: "newTab", url: STORE_URL });
                }}
              >
                <IconPlus /> Get Extensions
              </button>
            </div>

            <section class="st-card">
              <Show
                when={extensions().length > 0}
                fallback={
                  <div class="st-empty-ext">
                    <p>No extensions installed yet.</p>
                    <button
                      class="btn"
                      onClick={() => {
                        setSettingsOpen(false);
                        act({ type: "newTab", url: STORE_URL });
                      }}
                    >
                      Browse Chrome Web Store
                    </button>
                  </div>
                }
              >
                <div class="st-list">
                  <For each={extensions()}>
                    {(ext) => (
                      <div class="st-ext-item" classList={{ off: !ext.enabled }}>
                        <Show when={ext.icon} fallback={<div class="ext-icon placeholder" />}>
                          <img class="ext-icon" src={ext.icon!} alt="" />
                        </Show>
                        <div class="st-ext-info">
                          <strong>{ext.name}</strong>
                          <span>{ext.enabled ? "Enabled" : "Disabled"}</span>
                        </div>
                        <Show when={ext.options}>
                          <button
                            class="btn"
                            onClick={() => {
                              setSettingsOpen(false);
                              extensionOp("options", { id: ext.id });
                            }}
                          >
                            Options
                          </button>
                        </Show>
                        <button class="btn" onClick={() => extensionOp("toggle", { id: ext.id })}>
                          {ext.enabled ? "Turn off" : "Turn on"}
                        </button>
                        <button class="btn danger-btn" onClick={() => extensionOp("remove", { id: ext.id })}>
                          Remove
                        </button>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </section>
          </Show>

          <Show when={sec() === "shortcuts"}>
            <div class="st-header">
              <div>
                <h1 class="st-title">Keyboard Shortcuts</h1>
                <p class="st-desc">Quick navigation for tabs, spaces, screenshots, and tools.</p>
              </div>
              <Show when={activeTab()}>
                <button class="icon-btn" title="Close settings (Esc)" onClick={close}><IconClose /></button>
              </Show>
            </div>

            <section class="st-card">
              <div class="st-shortcuts">
                <For each={SHORTCUTS}>
                  {([label, keys]) => (
                    <div class="st-shortcut-row">
                      <span>{label}</span>
                      <span class="st-keys">
                        <For each={keys.split(" / ")}>
                          {(chord, i) => (
                            <>
                              <Show when={i() > 0}><span class="st-or">or</span></Show>
                              <kbd>{chord}</kbd>
                            </>
                          )}
                        </For>
                      </span>
                    </div>
                  )}
                </For>
              </div>
            </section>
          </Show>
        </div>
      </div>
    </div>
  );
}

/** Global Ctrl+, & Escape listener mounted once in App. */
export function bindSettingsKeys() {
  onCleanup(
    on("ui-action", (m) => {
      if (m.name === "toggle-settings") {
        const next = !settingsOpen();
        setSettingsOpen(next);
        if (!next) act({ type: "focusContent" });
      }
    }),
  );
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && settingsOpen()) {
      setSettingsOpen(false);
      act({ type: "focusContent" });
    } else if ((e.ctrlKey || e.metaKey) && e.key === ",") {
      e.preventDefault();
      setSettingsOpen(!settingsOpen());
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));
}
