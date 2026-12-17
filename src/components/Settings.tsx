import { createEffect, createSignal, For, onCleanup, Show } from "solid-js";
import { act, appUpdateOp, downloadOp, extensionOp, fontsOp, importOp, on, screenshotOp, send, sitesOp, type Settings as S } from "../ipc";
import { currentSpace,
  currentProfileKey,
  appUpdate,
  defaultScreenshotDir,
  downloadsDir,
  extensions,
  extensionUpdate,
  importResult,
  importRunning,
  importSources,
  importSourcesReady,
  localFonts,
  setImportResult,
  setImportRunning,
  setImportSourcesReady,
  setSettingsSection,
  settingsSection,
  state,
  siteSettings,
  vault,
  vaultProfileName,
  type SettingsSection,
  moveSpaceToProfile } from "../store";
import { IconBot, IconCamera, IconClose, IconDownload, IconFolder, IconGlobe, IconKey, IconPlus, IconPuzzle, IconSidebar, IconSparkle, IconSun, IconUser } from "./icons";
import { AgentsSettings } from "./AgentsSettings";
import { PasswordsSettings } from "./Passwords";
import { Button, Dots, Group, IconButton, Kbd, Row, SearchField, Segmented, Select, Slider, Switch, TextInput, useInlineConfirm } from "./ui";
import { openMenu, reopenMenu, type MenuItem } from "./Menu";

const PRESETS = [262, 228, 200, 172, 152, 96, 46, 24, 0, 340, 300];
const STORE_URL = "https://chromewebstore.google.com/category/extensions";

const set = (patch: Partial<S>) => act({ type: "updateSettings", patch });

const interfaceFontOptions = () => {
  const selected = state.settings.uiFont;
  const missing = selected && !localFonts().includes(selected) ? [{ value: selected, label: `${selected} (not installed)` }] : [];
  return [
    { value: "", label: "Mirage default" },
    ...missing,
    ...localFonts().map((font) => ({ value: font, label: font })),
  ];
};

const extensionUpdateLabel = () => {
  const status = extensionUpdate();
  if (status.updateRunning || status.updateStatus === "checking") return "Checking for updates…";
  if (status.updateStatus === "updated") return `${status.updateCount} extension${status.updateCount === 1 ? "" : "s"} updated`;
  if (status.updateStatus === "upToDate") return "Up to date";
  if (status.updateStatus === "error") return "Update check failed";
  return "Not checked yet";
};

const lastExtensionCheck = () => {
  const timestamp = extensionUpdate().lastUpdateCheck;
  return timestamp ? new Date(timestamp).toLocaleString() : "Not checked yet";
};

const updateMb = (bytes: number) => `${(bytes / (1024 * 1024)).toFixed(1)} MB`;

const appUpdatePercent = () => {
  const update = appUpdate();
  if (update.downloaded == null || update.total == null || update.total <= 0) return null;
  return Math.max(0, Math.min(100, Math.round((update.downloaded / update.total) * 100)));
};

const appUpdateLabel = () => {
  const update = appUpdate();
  const target = update.available ?? update.staged;
  switch (update.status) {
    case "notInstalled": return "Updates apply to installed builds only.";
    case "unconfigured": return "Updates aren't configured for this build.";
    case "checking": return "Checking for updates…";
    case "available": {
      const size = update.availableSize != null ? ` — ${updateMb(update.availableSize)}` : "";
      return `Update found: Mirage ${update.available ?? "unknown"}${size}`;
    }
    case "downloading": {
      const name = target ? ` Mirage ${target}` : " the update";
      if (update.downloaded != null) {
        const downloaded = (update.downloaded / (1024 * 1024)).toFixed(1);
        const percent = appUpdatePercent();
        const suffix = percent == null ? "" : ` — ${percent}%`;
        return update.total == null
          ? `Downloading${name} — ${downloaded} MB${suffix}`
          : `Downloading${name} — ${downloaded} of ${updateMb(update.total)}${suffix}`;
      }
      return `Downloading${name}…`;
    }
    case "upToDate": return update.version ? `Mirage ${update.version} is up to date` : "Up to date";
    case "ready": return `Mirage ${update.staged ?? "update"} downloaded — restart to install`;
    case "error": return update.error ?? "Update check failed";
    default: return "Not checked yet";
  }
};

function BrowserImportSettings() {
  const [selected, setSelected] = createSignal("");
  const [history, setHistory] = createSignal(true);
  const [passwords, setPasswords] = createSignal(true);
  const [bookmarks, setBookmarks] = createSignal(false);
  const agentSpace = () => !!currentSpace()?.agent || (currentSpace()?.profile ?? "").startsWith("agent-");
  const label = (source: { browser: string; profileName: string }) => `${source.browser} — ${source.profileName}`;
  const selectedLabel = () => {
    const source = importSources().find((item) => item.id === selected());
    return source ? label(source) : "Select profile";
  };

  createEffect(() => {
    setImportSourcesReady(false);
    importOp("detect");
  });
  createEffect(() => {
    const sources = importSources();
    if (!sources.some((source) => source.id === selected())) setSelected(sources[0]?.id ?? "");
  });

  const selectSource = (e: MouseEvent) => {
    openMenu(
      e,
      importSources().map((source) => ({
        label: label(source),
        checked: source.id === selected(),
        onSelect: () => setSelected(source.id),
      })),
    );
  };
  const startImport = () => {
    if (importRunning() || agentSpace() || !selected()) return;
    setImportRunning(true);
    setImportResult(null);
    importOp("run", { source: selected(), history: history(), passwords: passwords(), bookmarks: bookmarks() });
  };
  const resultLine = () => {
    const result = importResult();
    if (!result) return "";
    const format = (count: number) => new Intl.NumberFormat().format(count);
    const parts = [];
    if (result.history != null) parts.push(`${format(result.history)} sites`);
    if (result.passwords) {
      const { added, existing, skipped } = result.passwords;
      parts.push(
        `${format(added)} passwords (${format(existing)} already saved, ${format(skipped)} couldn't be decrypted — export a CSV from that browser and use Passwords → Import CSV)`,
      );
    }
    if (result.bookmarks != null) parts.push(`${format(result.bookmarks)} bookmarks`);
    return parts.length ? `Imported ${parts.join(", ")}.` : "Nothing was imported.";
  };

  return (
    <Group title="Import from another browser">
      <Show when={importSourcesReady() && importSources().length === 0}>
        <p class="m-group-note">No Chrome, Edge or Brave profiles found.</p>
      </Show>
      <Show when={importSources().length > 0}>
        <Row label="Browser profile">
          <Show
            when={importSources().length <= 3}
            fallback={
              <Button variant="ghost" disabled={agentSpace() || importRunning()} onClick={selectSource}>
                {selectedLabel()} ▾
              </Button>
            }
          >
            <Segmented
              value={selected()}
              options={importSources().map((source) => ({ value: source.id, label: label(source) }))}
              onChange={setSelected}
              disabled={agentSpace() || importRunning()}
            />
          </Show>
        </Row>
        <Row label="History">
          <Switch checked={history()} onChange={setHistory} label="History" disabled={agentSpace() || importRunning()} />
        </Row>
        <Row label="Passwords">
          <Switch checked={passwords()} onChange={setPasswords} label="Passwords" disabled={agentSpace() || importRunning()} />
        </Row>
        <Row label="Bookmarks and bookmarklets">
          <Switch checked={bookmarks()} onChange={setBookmarks} label="Bookmarks and bookmarklets" disabled={agentSpace() || importRunning()} />
        </Row>
        <Row label="Import">
          <Button variant="primary" disabled={agentSpace() || importRunning() || !selected()} onClick={startImport}>
            {importRunning() ? "Importing…" : "Import"}
          </Button>
        </Row>
      </Show>
      <Show when={agentSpace()}>
        <p class="m-group-note">Switch to a personal Space to import.</p>
      </Show>
      <Show when={importResult()}>
        <p class="m-group-note">{resultLine()}</p>
        <For each={importResult()?.errors ?? []}>{(error) => <p class="m-group-note">{error}</p>}</For>
      </Show>
    </Group>
  );
}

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
  ["History", "Ctrl + H"],
  ["Spaces overview", "Ctrl + Shift + O"],
  ["Split View", "Ctrl + \\"],
  ["Swap split panes", "Ctrl + Shift + \\"],
  ["New window", "Ctrl + N"],
  ["New private window", "Ctrl + Shift + N"],
  ["Settings", "Ctrl + ,"],
];

type NavItem = { sec: SettingsSection; label: string; icon: () => import("solid-js").JSX.Element; badge?: () => number };
const NAV: NavItem[][] = [
  [
    { sec: "general", label: "General", icon: () => <IconSparkle /> },
    { sec: "profiles", label: "Profiles", icon: () => <IconUser /> },
    { sec: "appearance", label: "Appearance", icon: () => <IconSun /> },
    { sec: "layout", label: "Tabs & layout", icon: () => <IconSidebar /> },
    { sec: "shortcuts", label: "Keyboard shortcuts", icon: () => <span class="st-kbd-glyph">⌘</span> },
  ],
  [
    { sec: "passwords", label: "Passwords", icon: () => <IconKey />, badge: () => vault().items.length },
    { sec: "sites", label: "Sites", icon: () => <IconGlobe /> },
    { sec: "downloads", label: "Downloads", icon: () => <IconDownload /> },
    { sec: "screenshots", label: "Screenshots", icon: () => <IconCamera /> },
    { sec: "extensions", label: "Extensions", icon: () => <IconPuzzle />, badge: () => extensions().length },
  ],
  [{ sec: "agents", label: "AI Agents", icon: () => <IconBot /> }],
];

const TITLES: Record<SettingsSection, [string, string]> = {
  general: ["General", "Search and interface behaviour."],
  profiles: ["Profiles", "Separate logins, cookies, Essentials, passwords and extensions."],
  appearance: ["Appearance", "Theme, window material, and your space's colour."],
  layout: ["Tabs & layout", "Where the navigation controls live and how the sidebar behaves."],
  shortcuts: ["Keyboard shortcuts", "Quick navigation for tabs, spaces, screenshots, and tools."],
  passwords: ["Passwords", "Encrypted on your device with Windows DPAPI. Plaintext never leaves your account."],
  sites: ["Sites", "Zoom, permissions and stored data for individual websites in this profile."],
  downloads: ["Downloads", "Where Mirage saves downloaded files and when the downloads panel appears."],
  screenshots: ["Screenshots", "What happens when you capture an area, the visible page, or a full page."],
  extensions: ["Extensions", "Install extensions directly from the Chrome Web Store."],
  agents: ["AI Agents", "Let AI coding agents drive Mirage in their own isolated browser profiles."],
};

export default function SettingsPage(p: { url?: string }) {
  // Inside a split pane the page follows its own tab's URL rather than the active tab's.
  const sec = () => {
    if (p.url) {
      const m = p.url.match(/^mirage:\/\/settings\/([a-z]+)/);
      if (m && m[1] === "search") return "general" as const;
      const SECTIONS = ["general", "profiles", "appearance", "layout", "screenshots", "downloads", "passwords", "sites", "agents", "extensions", "shortcuts"];
      return m && SECTIONS.includes(m[1]) ? (m[1] as ReturnType<typeof settingsSection>) : ("appearance" as const);
    }
    return settingsSection();
  };
  const setSec = setSettingsSection;
  const [query, setQuery] = createSignal("");
  let searchInput: HTMLInputElement | undefined;
  let navEl: HTMLDivElement | undefined;
  const [indPos, setIndPos] = createSignal<{ y: number; h: number } | null>(null);

  createEffect(() => {
    if (sec() === "appearance") fontsOp("list");
  });

  // Sliding rail indicator follows the active item.
  createEffect(() => {
    const cur = sec();
    const q = query();
    if (!navEl) return;
    if (q.trim()) {
      setIndPos(null);
      return;
    }
    const btn = navEl.querySelector<HTMLElement>(`.st-nav-item[data-sec="${cur}"]`);
    if (btn) setIndPos({ y: btn.offsetTop, h: btn.offsetHeight });
    else setIndPos(null);
  });

  // `/` focuses search unless typing.
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "/" && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLTextAreaElement)) {
      e.preventDefault();
      searchInput?.focus();
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));

  const searching = () => query().trim().length > 0;

  return (
    <div
      class="settings-page"
      classList={{ "st-narrow": narrowRail() }}
      data-overlay
      ref={(el) => {
        const ro = new ResizeObserver(() => setNarrowRail(el.clientWidth < 720));
        ro.observe(el);
        onCleanup(() => ro.disconnect());
      }}
    >
      <nav class="st-rail" aria-label="Settings sections">
        <h1 class="st-rail-title">Settings</h1>
        <SearchField
          value={query()}
          onInput={setQuery}
          placeholder="Search"
          kbd="/"
          ref={(el) => (searchInput = el)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query()) {
              e.stopPropagation();
              setQuery("");
            }
          }}
        />
        <div class="st-nav" ref={(el) => (navEl = el)}>
          <span
            class="st-nav-ind"
            style={indPos() ? { transform: `translateY(${indPos()!.y}px)`, height: `${indPos()!.h}px`, opacity: "1" } : { opacity: "0" }}
          />
          <For each={NAV}>
            {(group, gi) => (
              <>
                <Show when={gi() > 0}>
                  <div class="st-nav-gap" />
                </Show>
                <For each={group}>
                  {(item) => (
                    <button
                      type="button"
                      class="st-nav-item"
                      classList={{ on: !searching() && sec() === item.sec }}
                      data-sec={item.sec}
                      title={item.label}
                      onClick={() => {
                        setQuery("");
                        setSec(item.sec);
                      }}
                    >
                      {item.icon()}
                      <span>{item.label}</span>
                      <Show when={item.badge && item.badge()! > 0}>
                        <span class="st-nav-badge">{item.badge!()}</span>
                      </Show>
                    </button>
                  )}
                </For>
              </>
            )}
          </For>
        </div>
      </nav>

      <div class="st-main">
        <div class="st-content" classList={{ "st-rows-hidden": searching() }}>
          <Show when={!searching()} fallback={<SearchResults query={query()} />}>
            <For each={[sec()]}>
              {(s) => (
                <div class="st-sec-enter">
                  <h2 class="st-page-title">{TITLES[s][0]}</h2>
                  <p class="st-page-desc">{s === "passwords" ? `Saved in the ${vaultProfileName()} profile. Encrypted on your device with Windows DPAPI.` : TITLES[s][1]}</p>
                  <SectionBody sec={s} />
                </div>
              )}
            </For>
          </Show>
        </div>
      </div>
    </div>
  );
}

/** All sections stacked for search; rows/groups filtered by the query. */
function SearchResults(p: { query: string }) {
  const q = () => p.query.trim().toLowerCase();

  // After render, hide non-matching rows/groups/sections.
  createEffect(() => {
    p.query;
    requestAnimationFrame(() => {
      document.querySelectorAll<HTMLElement>(".st-content .m-row").forEach((row) => {
        const hay = `${row.dataset.label ?? ""} ${row.dataset.desc ?? ""}`.toLowerCase();
        row.hidden = !hay.includes(q());
      });
      document.querySelectorAll<HTMLElement>(".st-content .m-group-wrap").forEach((wrap) => {
        const visible = [...wrap.querySelectorAll<HTMLElement>(".m-row")].some((r) => !r.hidden);
        const title = wrap.querySelector(".m-group-title")?.textContent?.toLowerCase() ?? "";
        (wrap as HTMLElement).style.display = visible || title.includes(q()) ? "" : "none";
      });
      document.querySelectorAll<HTMLElement>(".st-content .st-search-sec").forEach((sec) => {
        const visible = [...sec.querySelectorAll<HTMLElement>(".m-group-wrap")].some((g) => g.style.display !== "none");
        const title = sec.querySelector(".st-page-title")?.textContent?.toLowerCase() ?? "";
        (sec as HTMLElement).style.display = visible || title.includes(q()) ? "" : "none";
      });
    });
  });

  const [empty, setEmpty] = createSignal(false);
  createEffect(() => {
    p.query;
    requestAnimationFrame(() => {
      const anyVisible = [...document.querySelectorAll<HTMLElement>('.st-content .st-search-sec')].some((s) => s.style.display !== 'none');
      setEmpty(!anyVisible);
    });
  });

  return (
    <>
      <Show when={empty()}>
        <div class="st-no-results">No settings match &ldquo;{p.query}&rdquo;</div>
      </Show>
      <div style={empty() ? 'display:none' : ''}>
        <For each={Object.keys(TITLES) as SettingsSection[]}>
          {(s) => (
            <div class="st-search-sec" style={{ "margin-bottom": "36px" }}>
              <h2 class="st-page-title">{TITLES[s][0]}</h2>
              <div style={{ height: "12px" }} />
              <SectionBody sec={s} />
            </div>
          )}
        </For>
      </div>
    </>
  );
}

const [narrowRail, setNarrowRail] = createSignal(false);

function ProfilesSection() {
  const confirm = useInlineConfirm();
  const [newName, setNewName] = createSignal("");
  const [renamingId, setRenamingId] = createSignal<string | null>(null);
  const profiles = () => state.profiles ?? [];
  const spaceCount = (key: string | null) =>
    state.spaces.filter((s) => !s.private && !s.agent && !(s.profile ?? "").startsWith("agent-") && (s.profile ?? null) === key).length;

  const clearData = (key: string) => send({ kind: "profile", op: "clearData", id: key });

  const spacesOf = (key: string | null) =>
    state.spaces.filter((s) => !s.private && !s.agent && !(s.profile ?? "").startsWith("agent-") && (s.profile ?? null) === key);

  /** Small hue-dot chips for the profile's Spaces; clicking switches to the Space. */
  const chips = (key: string | null) => (
    <span class="prof-chips">
      <For each={spacesOf(key)}>
        {(sp) => (
          <button
            class="prof-chip"
            title={`Switch to ${sp.name}`}
            onClick={(e) => {
              e.stopPropagation();
              act({ type: "switchSpace", id: sp.id });
            }}
          >
            <span class="prof-chip-dot" style={{ "--h": sp.hue }} />
            {sp.name}
          </button>
        )}
      </For>
    </span>
  );

  /** "Add a Space…" menu: Spaces from other profiles move here on select. */
  const addSpaceMenu = (e: MouseEvent, key: string | null) => {
    const others = state.spaces.filter(
      (s) => !s.private && !s.agent && !(s.profile ?? "").startsWith("agent-") && (s.profile ?? null) !== key,
    );
    const items: MenuItem[] = others.length
      ? others.map((s) => ({
          label: s.name,
          onSelect: () => moveSpaceToProfile(s.id, key),
        }))
      : [{ label: "No spaces in other profiles", disabled: true, onSelect: () => {} }];
    openMenu(e, [{ heading: "Add a Space…" }, ...items]);
  };

  const profileMenu = (e: MouseEvent, id: string) => {
    const name = () => (state.profiles ?? []).find((p) => p.id === id)?.name ?? "";
    const items: MenuItem[] = [
      { label: "Rename", onSelect: () => setRenamingId(id) },
      {
        label: "Clear browsing data…",
        onSelect: () =>
          reopenMenu([
            { heading: `Clear all browsing data for “${name()}”?` },
            { label: "Clear data", danger: true, onSelect: () => clearData(id) },
            { label: "Cancel", onSelect: () => {} },
          ]),
      },
      { separator: true },
      {
        label: "Delete…",
        danger: true,
        onSelect: () =>
          reopenMenu([
            { heading: `Delete profile “${name()}”? Its spaces become Personal.` },
            { label: "Delete", danger: true, onSelect: () => act({ type: "deleteProfile", id }) },
            { label: "Cancel", onSelect: () => {} },
          ]),
      },
    ];
    openMenu(e, items);
  };

  const extPref = () => (state.settings.externalLinkProfile || "current").trim() || "current";
  const extIsCurrent = () => {
    const p = extPref();
    return p === "current" || (p !== "personal" && !profiles().some((x) => x.id === p));
  };
  const extProfileLabel = () => {
    const p = extPref();
    if (p === "personal") return "Personal";
    return profiles().find((x) => x.id === p)?.name ?? "Personal";
  };
  const pickExternalProfile = (e: MouseEvent) => {
    const cur = extPref();
    const items: MenuItem[] = [
      { label: "Personal", checked: cur === "personal", onSelect: () => set({ externalLinkProfile: "personal" }) },
      ...profiles().map((pr) => ({ label: pr.name, checked: cur === pr.id, onSelect: () => set({ externalLinkProfile: pr.id }) })),
    ];
    openMenu(e, items);
  };

  return (
    <>
    <Group
      title="Profiles"
      note="Each profile has its own logins, cookies, Essentials, saved passwords and extensions."
    >
      <Row
        label="Personal"
        desc={
          <>
            {`Default profile · ${spaceCount(null)} space${spaceCount(null) === 1 ? "" : "s"}`}
            {chips(null)}
          </>
        }
        icon={<span class="prof-tile">P</span>}
      >
        <Button variant="ghost" onClick={(e) => addSpaceMenu(e, null)}>
          + Space
        </Button>
        <Button
          variant={confirm.armedKey() === "clear-" ? "danger" : "default"}
          onClick={() => confirm.arm("clear-", () => clearData(""))}
        >
          {confirm.armedKey() === "clear-" ? "Confirm clear?" : "Clear browsing data"}
        </Button>
      </Row>
      <For each={profiles()}>
        {(prof) => (
          <Row
            label={
              renamingId() === prof.id ? (
                <input
                  class="m-input prof-rename"
                  value={prof.name}
                  maxLength={40}
                  ref={(el) => requestAnimationFrame(() => (el.focus(), el.select()))}
                  onBlur={(e) => {
                    const v = e.currentTarget.value.trim();
                    if (v && v !== prof.name) act({ type: "renameProfile", id: prof.id, name: v });
                    setRenamingId(null);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") e.currentTarget.blur();
                    if (e.key === "Escape") setRenamingId(null);
                  }}
                  onClick={(e) => e.stopPropagation()}
                />
              ) : (
                prof.name
              )
            }
            desc={
              <>
                {`${spaceCount(prof.id)} space${spaceCount(prof.id) === 1 ? "" : "s"}`}
                {chips(prof.id)}
              </>
            }
            icon={<span class="prof-tile">{prof.name.trim().charAt(0).toUpperCase()}</span>}
          >
            <Button variant="ghost" onClick={(e) => addSpaceMenu(e, prof.id)}>
              + Space
            </Button>
            <Button variant="ghost" onClick={(e) => profileMenu(e, prof.id)}>
              …
            </Button>
          </Row>
        )}
      </For>
      <Row label="New profile">
        <span class="prof-create">
          <TextInput value={newName()} onInput={setNewName} placeholder="New profile name" />
          <Button
            variant="primary"
            disabled={!newName().trim()}
            onClick={() => {
              act({ type: "createProfile", name: newName().trim() });
              setNewName("");
            }}
          >
            Create
          </Button>
        </span>
      </Row>
    </Group>
    <Group title="Links from other apps">
      <Row
        label="Open external links in"
        desc={
          extIsCurrent()
            ? "Links from other apps open in whichever profile you're currently using."
            : "Links from other apps always open in the profile chosen below."
        }
      >
        <Segmented
          value={extIsCurrent() ? "current" : "specific"}
          options={[
            { value: "current", label: "Current profile" },
            { value: "specific", label: "Specific profile" },
          ]}
          onChange={(v) => set({ externalLinkProfile: v === "current" ? "current" : "personal" })}
        />
      </Row>
      <Row
        label="Default profile"
        desc={
          extIsCurrent()
            ? "Switch to Specific profile above to choose one."
            : "Mirage switches to a Space in this profile when another app opens a link."
        }
        disabled={extIsCurrent()}
      >
        <Button disabled={extIsCurrent()} onClick={pickExternalProfile}>
          {extProfileLabel()} ▾
        </Button>
      </Row>
    </Group>
    </>
  );
}

const permissionLabels: Record<string, string> = {
  camera: "Camera",
  microphone: "Microphone",
  geolocation: "Location",
  notifications: "Notifications",
  otherSensors: "Other sensors",
  clipboardRead: "Clipboard",
  multipleDownloads: "Multiple automatic downloads",
  fileReadWrite: "File access",
  autoplay: "Autoplay",
  localFonts: "Local fonts",
  midiSysex: "MIDI system exclusive",
  windowManagement: "Window management",
  unknown: "Other",
};

function SitesSettings() {
  const confirm = useInlineConfirm(15_000);
  const [site, setSite] = createSignal("");

  createEffect(() => {
    currentProfileKey();
    sitesOp("list");
  });

  return (
    <>
      <Group title="Zoom levels">
        <Show when={siteSettings().zoom.length > 0} fallback={<Row label="Sites you zoom are remembered here." />}>
          <For each={siteSettings().zoom}>
            {(entry) => (
              <Row label={entry.host} desc={`${entry.percent}%`}>
                <Button variant="ghost" onClick={() => sitesOp("resetZoom", { host: entry.host })}>
                  Reset
                </Button>
              </Row>
            )}
          </For>
        </Show>
      </Group>
      <Group title="Permissions">
        <Show when={siteSettings().permissions.length > 0} fallback={<Row label="No stored site permissions." />}>
          <For each={siteSettings().permissions}>
            {(permission) => (
              <Row
                label={`${permissionLabels[permission.kind] ?? "Other"} — ${permission.allow ? "Allowed" : "Blocked"}`}
                desc={permission.origin}
              >
                <Button
                  variant="ghost"
                  onClick={() =>
                    sitesOp("removePermission", {
                      origin: permission.origin,
                      permissionKind: permission.kind,
                    })
                  }
                >
                  Remove
                </Button>
              </Row>
            )}
          </For>
        </Show>
      </Group>
      <Group title="Clear data for a site" note="This doesn't clear browsing history or saved passwords.">
        <Row label="Host or URL">
          <span style={{ display: "flex", gap: "8px", width: "100%" }}>
            <span style={{ flex: "1", "min-width": "120px" }}>
              <TextInput value={site()} onInput={setSite} placeholder="example.com" />
            </span>
            <Button
              variant={confirm.armedKey() === "clear-site" ? "danger" : "ghost"}
              disabled={!site().trim()}
              onClick={() =>
                confirm.arm("clear-site", () => sitesOp("clearSite", { site: site().trim() }))
              }
            >
              {confirm.armedKey() === "clear-site" ? "Confirm" : "Clear"}
            </Button>
          </span>
        </Row>
      </Group>
    </>
  );
}

function SectionBody(p: { sec: SettingsSection }) {
  return (
    <>
      <Show when={p.sec === "profiles"}>
        <ProfilesSection />
      </Show>
      <Show when={p.sec === "general"}>
        <Group title="Search engine">
          <Row label="Address bar and Command Bar search engine">
            <Segmented
              value={state.settings.search}
              options={[
                { value: "google", label: "Google" },
                { value: "duckduckgo", label: "DuckDuckGo" },
                { value: "brave", label: "Brave" },
                { value: "bing", label: "Bing" },
              ]}
              onChange={(v) => set({ search: v })}
            />
          </Row>
          <Row label="Search suggestions" desc="Share your query with the selected search engine while typing.">
            <Switch checked={state.settings.searchSuggestions} onChange={(v) => set({ searchSuggestions: v })} label="Search suggestions" />
          </Row>
        </Group>
        <BrowserImportSettings />
        <Group title="Mirage updates">
          <Row
            label={appUpdate().version ? `Mirage ${appUpdate().version}` : "Mirage"}
            desc={(
              <>
                <span>{appUpdateLabel()}</span>
                <Show when={appUpdate().status === "downloading"}>
                  <span class="dl-progress app-update-progress" classList={{ indeterminate: appUpdatePercent() == null }}>
                    <span
                      class="dl-progress-fill"
                      style={appUpdatePercent() == null ? undefined : { width: `${appUpdatePercent()}%` }}
                    />
                  </span>
                </Show>
              </>
            )}
          >
            <Button
              variant="ghost"
              disabled={
                !appUpdate().installed
                || !appUpdate().configured
                || appUpdate().status === "checking"
                || appUpdate().status === "downloading"
                || appUpdate().status === "ready"
              }
              onClick={() => appUpdateOp("check")}
            >
              Check for updates
            </Button>
            <Show when={appUpdate().status === "available" || (appUpdate().status === "error" && !!appUpdate().available)}>
              <Button variant="primary" onClick={() => appUpdateOp("download")}>
                Download update
              </Button>
            </Show>
            <Show when={appUpdate().status === "ready"}>
              <Button variant="primary" onClick={() => appUpdateOp("restart")}>
                Restart to update
              </Button>
            </Show>
          </Row>
        </Group>
        <Group title="Interface">
          <Row label="Reduce motion" desc="Make interface transitions and animations instant.">
            <Switch checked={!!state.settings.reduceMotion} onChange={(v) => set({ reduceMotion: v })} label="Reduce motion" />
          </Row>
        </Group>
      </Show>

      <Show when={p.sec === "appearance"}>
        <Group title="Theme">
          <Row label="Colour mode" desc="Applies to Mirage's interface and websites that follow system preference.">
            <Segmented
              value={state.settings.theme}
              options={[
                { value: "light", label: "Light" },
                { value: "dark", label: "Dark" },
                { value: "system", label: "System" },
              ]}
              onChange={(v) => set({ theme: v })}
            />
          </Row>
          <Row label="Window material" desc="Acrylic is translucent frosted glass, Mica a subtle desktop tint, Solid an opaque matte finish.">
            <Segmented
              value={state.settings.material}
              options={[
                { value: "acrylic", label: "Acrylic" },
                { value: "mica", label: "Mica" },
                { value: "solid", label: "Solid" },
              ]}
              onChange={(v) => set({ material: v })}
            />
          </Row>
        </Group>
        <Group title="Typography">
          <Row label="Interface font" desc="Use a font installed on this Windows PC for Mirage's interface.">
            <Select
              value={state.settings.uiFont}
              ariaLabel="Interface font"
              options={interfaceFontOptions()}
              onChange={(font) => set({ uiFont: font })}
            />
          </Row>
        </Group>
        <Group title="Space color" note="Websites are never tinted.">
          <Row label="Color" desc={currentSpace()?.name ?? ""}>
            <Dots
              value={currentSpace()?.hue ?? 262}
              options={PRESETS.map((h) => ({ value: h, color: `oklch(0.72 0.14 ${h})`, title: `Hue ${h}` }))}
              onChange={(h) => {
                const sp = currentSpace();
                if (sp) act({ type: "updateSpace", id: sp.id, hue: h });
              }}
            />
          </Row>
          <Row label="Hue">
            <span class="m-mono-val">{Math.round(currentSpace()?.hue ?? 262)}°</span>
            <Slider
              min={0}
              max={359}
              value={Math.round(currentSpace()?.hue ?? 262)}
              ariaLabel="Space hue"
              onInput={(v) => {
                const sp = currentSpace();
                if (sp) act({ type: "updateSpace", id: sp.id, hue: v });
              }}
            />
          </Row>
          <Row label="Intensity">
            <span class="m-mono-val">{Math.round((state.settings.tint ?? 0.5) * 100)}%</span>
            <Slider min={0} max={100} value={Math.round((state.settings.tint ?? 0.5) * 100)} ariaLabel="Tint intensity" onInput={(v) => set({ tint: v / 100 })} />
          </Row>
        </Group>
      </Show>

      <Show when={p.sec === "layout"}>
        <Group title="Navigation">
          <Row label="Navigation bar" desc="Back, forward, reload and the address bar.">
            <Segmented
              value={state.settings.navInPage ? "page" : "sidebar"}
              options={[
                { value: "sidebar", label: "In sidebar" },
                { value: "page", label: "In page" },
              ]}
              onChange={(v) => set({ navInPage: v === "page" })}
            />
          </Row>
          <Row
            label="Top bar style"
            desc={state.settings.navInPage ? "Framed keeps pages inset; Adaptive blends with the site's colour." : "Available when the navigation bar is in the page."}
          >
            <Segmented
              value={state.settings.navStyle}
              disabled={!state.settings.navInPage}
              options={[
                { value: "framed", label: "Framed" },
                { value: "adaptive", label: "Adaptive" },
              ]}
              onChange={(v) => set({ navStyle: v })}
            />
          </Row>
        </Group>
        <Group title="Sidebar">
          <Row label="Auto-hide sidebar" desc="Collapse the sidebar; it slides back in when you hover the left edge.">
            <Switch checked={state.sidebarCollapsed} onChange={() => act({ type: "toggleSidebar" })} label="Auto-hide sidebar" />
          </Row>
        </Group>
      </Show>

      <Show when={p.sec === "shortcuts"}>
        <Group>
          <For each={SHORTCUTS}>
            {([label, keys]) => (
              <Row label={label}>
                <For each={keys.split(" / ")}>
                  {(chord, i) => (
                    <>
                      <Show when={i() > 0}>
                        <span style={{ color: "var(--m-text-3)", "font-size": "11px" }}>or</span>
                      </Show>
                      <Kbd>{chord}</Kbd>
                    </>
                  )}
                </For>
              </Row>
            )}
          </For>
        </Group>
      </Show>

      <Show when={p.sec === "passwords"}>
        <PasswordsSettings />
      </Show>

      <Show when={p.sec === "sites"}>
        <SitesSettings />
      </Show>

      <Show when={p.sec === "agents"}>
        <AgentsSettings />
      </Show>

      <Show when={p.sec === "downloads"}>
        <Group>
          <Row
            label="Location"
            desc={state.settings.downloadDir || downloadsDir() || "Downloads"}
          >
            <Button onClick={() => downloadOp("pickDir")}>Change…</Button>
            <IconButton title="Open downloads folder" onClick={() => downloadOp("openDir")}>
              <IconFolder />
            </IconButton>
            <Show when={state.settings.downloadDir.trim().length > 0}>
              <Button variant="ghost" title="Reset to the Downloads folder" onClick={() => set({ downloadDir: "" })}>
                Reset
              </Button>
            </Show>
          </Row>
          <Row label="Ask where to save each file" desc="Show a save dialog before every download starts.">
            <Switch checked={state.settings.downloadAsk} onChange={(v) => set({ downloadAsk: v })} label="Ask where to save" />
          </Row>
          <Row label="Open the downloads panel when a download starts" desc="The panel pops out of the toolbar downloads button.">
            <Switch checked={state.settings.downloadOpenPanel} onChange={(v) => set({ downloadOpenPanel: v })} label="Open panel on download" />
          </Row>
        </Group>
      </Show>

      <Show when={p.sec === "screenshots"}>
        <Group>
          <Row label="After capture" desc="Copy to the clipboard, save a PNG, or both.">
            <Segmented
              value={state.settings.screenshotAction || "both"}
              options={[
                { value: "both", label: "Copy & save" },
                { value: "copy", label: "Copy" },
                { value: "save", label: "Save" },
              ]}
              onChange={(v) => set({ screenshotAction: v })}
            />
          </Row>
          <Row
            label="Save folder"
            desc={state.settings.screenshotDir || defaultScreenshotDir()}
            disabled={state.settings.screenshotAction === "copy"}
          >
            <Button onClick={() => screenshotOp("pickDir")}>Change…</Button>
            <IconButton title="Open screenshots folder" onClick={() => screenshotOp("openDir")}>
              <IconFolder />
            </IconButton>
            <Show when={state.settings.screenshotDir.trim().length > 0}>
              <Button variant="ghost" title="Reset to Pictures\Mirage" onClick={() => set({ screenshotDir: "" })}>
                Reset
              </Button>
            </Show>
          </Row>
        </Group>
      </Show>

      <Show when={p.sec === "extensions"}>
        <Group
          title="Extensions"
          actions={
            <>
              <Button variant="ghost" disabled={extensionUpdate().updateRunning} onClick={() => extensionOp("checkUpdates")}>
                Check for updates
              </Button>
              <Button icon={<IconPlus />} onClick={() => act({ type: "newTab", url: STORE_URL })}>
                Get extensions
              </Button>
            </>
          }
        >
          <Row label="Updates" desc={extensionUpdateLabel()} />
          <Row label="Last checked" desc={lastExtensionCheck()} />
          <Show when={extensionUpdate().updateError}>
            <Row label="Update error" desc={extensionUpdate().updateError ?? ""} />
          </Show>
          <Show
            when={extensions().length > 0}
            fallback={
              <Row label="No extensions yet" desc="Extensions from the Chrome Web Store work in Mirage.">
                <Button variant="ghost" onClick={() => act({ type: "newTab", url: STORE_URL })}>
                  Browse the Chrome Web Store
                </Button>
              </Row>
            }
          >
            <For each={extensions()}>
              {(ext) => (
                <>
                  <Row
                    label={ext.name}
                    desc={`${ext.enabled ? "Enabled" : "Disabled"} · Version ${ext.version ?? "—"}${ext.updatedVersion ? ` · Updated to ${ext.updatedVersion} this session` : ""}${ext.lastError ? ` · ${ext.lastError}` : ""}`}
                    icon={
                      ext.icon ? (
                        <img src={ext.icon} alt="" style={{ width: "20px", height: "20px", "border-radius": "5px" }} />
                      ) : (
                        <span class="m-monogram" style={{ width: "20px", height: "20px", "font-size": "10px" }}>
                          {ext.name.charAt(0)}
                        </span>
                      )
                    }
                  >
                    <Switch
                      checked={ext.enabled}
                      disabled={extensionUpdate().updateRunning}
                      onChange={() => extensionOp("toggle", { id: ext.id })}
                      label={`Enable ${ext.name}`}
                    />
                    <ExtMenu id={ext.id} options={ext.options} name={ext.name} />
                  </Row>
                  <Show when={ext.pendingUpdate}>
                    <div class="ext-update-card">
                      <div class="ext-update-card-title">Update to {ext.pendingUpdate?.version} needs new permissions</div>
                      <For each={ext.pendingUpdate?.newPermissions ?? []}>
                        {(permission) => <div class="ext-update-permission">{permission}</div>}
                      </For>
                      <div class="ext-update-actions">
                        <Button
                          variant="primary"
                          disabled={extensionUpdate().updateRunning}
                          onClick={() => extensionOp("approveUpdate", { id: ext.id })}
                        >
                          Approve
                        </Button>
                        <Button
                          variant="ghost"
                          disabled={extensionUpdate().updateRunning}
                          onClick={() => extensionOp("dismissUpdate", { id: ext.id })}
                        >
                          Dismiss
                        </Button>
                      </div>
                    </div>
                  </Show>
                </>
              )}
            </For>
          </Show>
        </Group>
      </Show>
    </>
  );
}

function ExtMenu(p: { id: string; options: boolean; name: string }) {
  const [confirming, setConfirming] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  return (
    <>
      <Show
        when={!confirming()}
        fallback={
          <>
            <Button variant="ghost" onClick={() => setConfirming(false)}>
              Cancel
            </Button>
            <Button variant="danger" onClick={() => extensionOp("remove", { id: p.id })}>
              Remove
            </Button>
          </>
        }
      >
        <Show when={p.options}>
          <Button variant="ghost" onClick={() => extensionOp("options", { id: p.id })}>
            Options
          </Button>
        </Show>
        <Button
          variant="ghost"
          onClick={() => {
            setConfirming(true);
            clearTimeout(timer);
            timer = setTimeout(() => setConfirming(false), 6000);
          }}
        >
          Remove…
        </Button>
      </Show>
    </>
  );
}

/** Global Ctrl+, listener mounted once in App. Esc no longer closes Settings —
 *  it's a real tab, closed with Ctrl+W or the sidebar ×. */
export function bindSettingsKeys() {
  const onKey = (e: KeyboardEvent) => {
    if ((e.ctrlKey || e.metaKey) && e.key === ",") {
      e.preventDefault();
      act({ type: "openInternal", url: "mirage://settings" });
    }
  };
  window.addEventListener("keydown", onKey);
  onCleanup(() => window.removeEventListener("keydown", onKey));
}

// silence unused import warnings for icons referenced only in some sections
void IconClose;
void on;
