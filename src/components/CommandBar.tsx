import { createEffect, createMemo, createSignal, For, onCleanup, Show, type JSX } from "solid-js";
import { act, actTyped, historyOp, nextHistoryRequestId, on, passwordOp, send, type Action, type HistoryHit, type Tab } from "../ipc";
import { activeSplit, activeTab, commandOpen, currentProfileKey, currentSpace, dark, historyAvailable, historyScope, isAgentSpace, openSettings, setCommandOpen, setOverviewOpen, state } from "../store";
import { realTabUrl, searchName } from "./Omnibox";
import { clearSiteHost } from "../managerUtils";
import { showToast } from "../toast";
import { Button, Kbd } from "./ui";
import { IconCamera, IconCopy, IconDownload, IconFilePdf, IconGear, IconGlobe, IconGrid, IconMask, IconMirage, IconPlus, IconSearch, IconSplit, IconStar, IconSun } from "./icons";

interface Item {
  key: string;
  title: string;
  subtitle?: string;
  kind: "open" | "tab" | "closed" | "command" | "history";
  icon?: JSX.Element;
  run: () => void;
}

const run = (a: Action, typed = false) => () => {
  setCommandOpen(false);
  (typed ? actTyped : act)(a);
};

const looksLikeUrl = (q: string) =>
  /^[a-z][\w+.-]*:\/\//i.test(q) || /^(localhost|\[[\da-f:]+\])(:\d+)?(\/|$)/i.test(q) || /^[^\s/]+\.[^\s/.]{2,}(\/\S*)?$/.test(q);

/** Case-insensitive score: contiguous match beats word-prefix beats subsequence. 0 = no match. */
function score(text: string, q: string, fuzzy = false): number {
  const t = text.toLowerCase();
  const i = t.indexOf(q);
  if (i === 0) return 100;
  if (i > 0) return /[\s/.\-_|:]/.test(t[i - 1]) ? 80 : 60;
  if (!fuzzy) return 0;
  let j = 0;
  for (const c of t) if (c === q[j] && ++j === q.length) return 20;
  return 0;
}

function host(url: string) {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
}

function activeSite() {
  const url = activeTab()?.url;
  if (!url || !/^https?:\/\//i.test(url) || !historyAvailable()) return null;
  const site = clearSiteHost(url);
  return site === "mirage.pdf" || site === "mirage.ui" ? null : site;
}

const TabIcon = (p: { tab?: Tab; favicon?: string | null }) => {
  const src = () => p.tab?.favicon ?? p.favicon;
  return <Show when={src()} fallback={<IconGlobe />}><img src={src()!} alt="" width="16" height="16" /></Show>;
};

function commands(): Item[] {
  const t = activeTab();
  const privateSpace = !historyAvailable();
  const c = (key: string, title: string, a: Action, subtitle?: string): Item => ({ key, title, subtitle, kind: "command", run: run(a) });
  return [
    ...(t ? [...(!privateSpace ? [c("ess", t.essential ? "Remove from Essentials" : "Add to Essentials", { type: "toggleEssential", id: t.id }, "Ctrl+Shift+D")] : []),
             c("pin", t.pinned ? "Unpin tab" : "Pin tab", { type: "togglePin", id: t.id }, "Ctrl+D"),
             c("dup", "Duplicate tab", { type: "duplicate", id: t.id }),
             c("close", "Close tab", { type: "closeTab", id: t.id }, "Ctrl+W"),
             c("reload", "Reload", { type: "reload" }, "Ctrl+R"),
             c("print", "Print…", { type: "print" }, "Ctrl+P"),
             c("mute", t.muted ? "Unmute tab" : "Mute tab", { type: "toggleMute", id: t.id }),
             { key: "copy", title: "Copy URL", kind: "command" as const, run: async () => {
               try {
                 await navigator.clipboard.writeText(realTabUrl(t.url));
                 showToast("Link copied");
               } catch { showToast("Couldn’t copy the link"); }
               setCommandOpen(false);
               act({ type: "focusContent" });
             } }]
        : []),
    ...(!privateSpace ? [c("reopen", "Reopen closed tab", { type: "reopenClosed" }, "Ctrl+Shift+T")] : []),
    c("pdf", "Open & Edit PDF…", { type: "openPdf" }, "Ctrl+O"),
    ...(t?.url.startsWith("https://mirage.pdf/") ? [{
      key: "fit", title: "Fit PDF to width", kind: "command" as const,
      run: () => { setCommandOpen(false); send({ kind: "pdfFitWidth" }); act({ type: "focusContent" }); },
    }] : []),
    c("shot", "Screenshot: select area", { type: "screenshot", mode: "region" }, "Ctrl+Shift+S"),
    c("shotv", "Screenshot: visible page", { type: "screenshot", mode: "visible" }),
    c("shotf", "Screenshot: full page", { type: "screenshot", mode: "full" }),
    { key: "shotset", title: "Screenshot Settings", subtitle: "Folder & copy/save behavior", kind: "command" as const, run: () => { setCommandOpen(false); openSettings("screenshots"); } },
    c("theme", "Toggle light / dark mode", { type: "updateSettings", patch: { theme: dark() ? "light" : "dark" } }),
    c("acrylic", state.settings.material === "acrylic" ? "Window material: Mica" : "Window material: Acrylic Glass", { type: "updateSettings", patch: { material: state.settings.material === "acrylic" ? "mica" : "acrylic" } }),
    c("nav", state.settings.navInPage ? "Move navigation bar to the sidebar" : "Move navigation bar above the page", { type: "updateSettings", patch: { navInPage: !state.settings.navInPage } }),
    c("adaptive", state.settings.navStyle === "adaptive" ? "Top bar style: Framed" : "Top bar style: Adaptive (Matches site)", { type: "updateSettings", patch: { navInPage: true, navStyle: state.settings.navStyle === "adaptive" ? "framed" : "adaptive" } }),
    { key: "passwords", title: "Passwords & Autofill", subtitle: "mirage://passwords", kind: "command" as const, run: () => { setCommandOpen(false); openSettings("passwords"); } },
    { key: "sites", title: "Site settings", subtitle: "mirage://settings/sites", kind: "command" as const, run: () => { setCommandOpen(false); openSettings("sites"); } },
    { key: "agents", title: "AI Agents", subtitle: "mirage://agents", kind: "command" as const, run: () => { setCommandOpen(false); openSettings("agents"); } },
    { key: "ov", title: "Spaces overview", subtitle: "Ctrl+Shift+O", kind: "command" as const, run: () => { setCommandOpen(false); setOverviewOpen(true); } },
    { key: "downloads", title: "Downloads", subtitle: "mirage://downloads · Ctrl+J", kind: "command" as const, run: () => { setCommandOpen(false); act({ type: "downloadsPage" }); } },
    { key: "bookmarks", title: "Bookmarks", subtitle: "mirage://bookmarks", kind: "command" as const, run: () => { setCommandOpen(false); act({ type: "openInternal", url: "mirage://bookmarks" }); } },
    { key: "history", title: "History", subtitle: "mirage://history · Ctrl+H", kind: "command" as const, run: () => { setCommandOpen(false); act({ type: "openInternal", url: "mirage://history" }); } },
    { key: "genpw", title: "Suggest Strong Password", subtitle: "Fill & save", kind: "command" as const, run: () => { setCommandOpen(false); passwordOp("fillGenerated"); } },
    { key: "settings", title: "Settings", subtitle: "Ctrl+,", kind: "command" as const, run: () => { setCommandOpen(false); openSettings("appearance"); } },
    c("splitview", "Split View", { type: "splitView" }, "Ctrl+\\"),
    c("swapsplit", "Swap split sides", { type: "swapSplit" }, "Ctrl+Shift+\\"),
    c("unsplit", "Unsplit tabs", { type: "unsplit" }),
    c("newwin", "New window", { type: "newWindow" }, "Ctrl+N"),
    { key: "new-private-window", title: "New private window", subtitle: "Ctrl+Shift+N", kind: "command", icon: <IconMask />, run: run({ type: "newPrivateWindow" }) },
    c("quit", "Exit Mirage", { type: "quit" }),
    c("sidebar", "Toggle sidebar", { type: "toggleSidebar" }, "Ctrl+S"),
    c("clear", "Clear Today tabs", { type: "clearToday" }),
    ...(!privateSpace ? [c("space", "New space", { type: "newSpace" })] : []),
    ...state.spaces
      .filter((s) => !privateSpace && !s.private && !s.agent && (s.profile ?? null) === currentProfileKey() && s.id !== state.currentSpace)
      .map((s) => c(`sp${s.id}`, `Switch to ${s.name}`, { type: "switchSpace", id: s.id }, `Ctrl+Shift+${state.spaces.indexOf(s) + 1}`)),
  ];
}

function suggestions(): Item[] {
  const tab = activeTab();
  const split = activeSplit() ? "swapsplit" : "splitview";
  const keys = isAgentSpace() ? ["shot", "theme", "settings"]
    : !tab || tab.url.startsWith("mirage://")
    ? currentSpace()?.private ? ["pdf", "theme", "new-private-window"] : ["ov", "pdf", "theme"]
    : tab.url.startsWith("https://mirage.pdf/") ? ["shot", split, "fit"]
    : activeSplit() ? ["swapsplit", "unsplit", "shot"] : ["splitview", "shot", "copy"];
  const icons: Record<string, () => JSX.Element> = {
    splitview: IconSplit, swapsplit: IconSplit, unsplit: IconSplit, shot: IconCamera, fit: IconFilePdf,
    copy: IconCopy, ov: IconGrid, theme: IconSun, "new-private-window": IconMask, pdf: IconFilePdf,
  };
  const available = commands();
  return keys.flatMap((key) => {
    const item = available.find((c) => c.key === key);
    const Icon = icons[key] ?? IconGear;
    return item ? [{ ...item, icon: <Icon /> }] : [];
  });
}

function PaletteSunset(p: { quiet: boolean }) {
  return (
    <svg class="cmd-sunset" classList={{ quiet: p.quiet }} viewBox="0 0 330 72" aria-hidden="true">
      <path fill="none" stroke="currentColor" stroke-linecap="round" opacity=".7"
        d="M81 21h.4m17-13h.4m22 17h.4m10-10h.4m19 7h.4m6-16h.4m37 8h.4m20 3h.4m8 11h.4m9-20h.4m24 14h.4m10-11h.4m35 5h.4" />
      <circle cx="184" cy="47" r="20" fill="currentColor" />
      <path fill="color-mix(in oklch, var(--sheet) 82%, var(--m-accent))" d="M0 11Q35 20 52 34T100 44Q130 45 148 52Q168 59 199 51T247 37T330 13V72H0" />
      <path fill="color-mix(in oklch, var(--sheet) 70%, var(--m-accent))" d="M0 28Q34 24 60 38T120 55T170 56Q220 55 245 45T330 31V72H0" />
      <path fill="color-mix(in oklch, var(--sheet) 90%, var(--m-accent))" d="M0 47Q53 38 104 57Q133 68 164 61L184 58Q220 62 261 46T330 47V72H0" />
      <path stroke="currentColor" opacity=".54" d="M146 65h37m5 0h15m-29 3h17m-28 0h5m15 3h11" />
    </svg>
  );
}

export default function CommandBar() {
  let input!: HTMLInputElement;
  const palette = () => state.settings.commandPalette ?? "drift";
  const afterglow = () => palette() === "afterglow";
  const [query, setQuery] = createSignal("");
  const [sel, setSel] = createSignal(0);
  const [closing, setClosing] = createSignal(false);
  const [reset, setReset] = createSignal<{ site: string; profile: string | null; tab: number }>();
  let closeTimer: number | undefined;
  onCleanup(() => clearTimeout(closeTimer));
  const [historyHits, setHistoryHits] = createSignal<HistoryHit[]>([]);
  let historyReqId = 0;

  createEffect(() => {
    historyScope();
    historyReqId = 0;
    setQuery("");
    setSel(0);
    setReset(undefined);
    setHistoryHits([]);
  });

  createEffect(() => {
    const q = query().trim();
    if (!commandOpen() || !q || !historyAvailable() || reset()) {
      historyReqId = 0;
      setHistoryHits([]);
      return;
    }
    historyReqId = 0;
    setHistoryHits([]);
    const timer = window.setTimeout(() => {
      historyReqId = nextHistoryRequestId();
      historyOp("suggest", { q, reqId: historyReqId });
    }, 150);
    onCleanup(() => window.clearTimeout(timer));
  });

  onCleanup(
    on("suggest", (message) => {
      if (message.reqId !== historyReqId || !message.history) return;
      setHistoryHits(message.history);
    }),
  );

  onCleanup(
    on("ui-action", (m) => {
      if (m.name !== "command-bar") return;
      clearTimeout(closeTimer);
      setReset(undefined);
      setClosing(false);
      if (!commandOpen()) {
        setQuery("");
        setSel(0);
      }
      setCommandOpen(true);
      queueMicrotask(() => input?.focus());
    }),
  );

  const items = createMemo<Item[]>(() => {
    if (!commandOpen()) return [];
    const q = query().trim();
    const ql = q.toLowerCase();
    const cur = currentProfileKey();
    const inAgent = isAgentSpace();
    const privateSpace = currentSpace()?.private ?? false;
    const spaceOk = (id: number) => {
      const s = state.spaces.find((x) => x.id === id);
      return !!s && (privateSpace || inAgent ? s.id === state.currentSpace : !s.private && !s.agent && (s.profile ?? null) === cur);
    };
    const inProfile = (t: Tab) => (t.essential ? !privateSpace && !inAgent && (t.essentialProfile ?? null) === cur : spaceOk(t.space));
    const badge = (t: Tab) => (t.essential ? "Essential" : t.space === state.currentSpace ? undefined : state.spaces.find((s) => s.id === t.space)?.name);
    const tabs = state.tabs.filter((t) => t.id !== currentSpace()?.active && inProfile(t));
    const closed = privateSpace || inAgent ? [] : state.closed.map((c, i) => ({ c, i })).filter(({ c }) => spaceOk(c.space));
    if (!q) {
      const recent = tabs.sort((a, b) => b.lastActive - a.lastActive).slice(0, 6).map((t): Item => ({
        key: `t${t.id}`, kind: "tab", title: t.title || host(t.url), subtitle: badge(t) ?? host(t.url),
        icon: <TabIcon tab={t} />, run: run({ type: "activate", id: t.id }),
      }));
      const actions = suggestions();
      const reopen = closed.slice(0, 3).map(({ c, i }): Item => ({
        key: `c${i}`, kind: "closed", title: c.title || host(c.url), subtitle: "Recently closed",
        icon: <IconGlobe />, run: i === 0 ? run({ type: "reopenClosed" }) : run({ type: "newTab", url: c.url }),
      }));
      return palette() === "drift" ? [...actions, ...recent, ...reopen] : [...recent, ...actions, ...reopen];
    }
    const open: Item = {
      key: "open", kind: "open",
      title: looksLikeUrl(q) ? q : `Search for “${q}”`,
      subtitle: looksLikeUrl(q) ? "Open in new tab" : searchName(state.settings.search),
      icon: looksLikeUrl(q) ? <IconGlobe /> : <IconSearch />,
      run: run({ type: "newTab", url: q }, true),
    };
    const ranked: [number, Item][] = [];
    for (const t of tabs) {
      const s = Math.max(score(t.title, ql), score(host(t.url), ql, true) - 5, score(t.url, ql) - 15);
      if (s > 0) ranked.push([s + 5, {
        key: `t${t.id}`, kind: "tab", title: t.title || host(t.url),
        subtitle: badge(t) ? `${badge(t)} · ${host(t.url)}` : host(t.url),
        icon: <TabIcon tab={t} />, run: run({ type: "activate", id: t.id }),
      }]);
    }
    const available = commands();
    const site = activeSite();
    const tab = activeTab();
    if (site && tab) available.push({
      key: "clear-site", title: "Clear data for this site…", subtitle: site, kind: "command",
      run: () => setReset({ site, profile: cur, tab: tab.id }),
    });
    for (const c of available) {
      const s = score(c.title, ql);
      if (s > 0) ranked.push([s, { ...c, icon: <IconPlus /> }]);
    }
    closed.forEach(({ c, i }) => {
      const s = Math.max(score(c.title, ql), score(host(c.url), ql)) - 30;
      if (s > 0) ranked.push([s, { key: `c${i}`, kind: "closed", title: c.title || host(c.url), subtitle: "Recently closed", icon: <IconGlobe />, run: i === 0 ? run({ type: "reopenClosed" }) : run({ type: "newTab", url: c.url }) }]);
    });
    ranked.sort((a, b) => b[0] - a[0]);
    const tabsRanked = ranked.filter(([, item]) => item.kind === "tab");
    const otherRanked = ranked.filter(([, item]) => item.kind !== "tab");
    const history = historyHits().slice(0, 4).map((hit, i): Item => ({
      key: `h${i}:${hit.url}`,
      kind: "history",
      title: hit.title || host(hit.url),
      subtitle: host(hit.url),
      icon: <IconGlobe />,
      run: () => {
        setCommandOpen(false);
        historyOp("open", { url: hit.url, newTab: true });
      },
    }));
    const top = [...tabsRanked.map(([, item]) => item), ...history, ...otherRanked.map(([, item]) => item)].slice(0, 7);
    // A strong prefix match on a tab or command beats "search the web" for Enter.
    const strong = ranked.find(([rank, item]) => rank >= 100 && (item.kind === "tab" || item.kind === "command"));
    if (q.length >= 2 && strong && !looksLikeUrl(q)) return [strong[1], open, ...top.filter((item) => item.key !== strong[1].key)];
    return [open, ...top];
  });

  /** Dismiss: animate out, then give the page its focus back. */
  const close = () => {
    if (closing()) return;
    setClosing(true);
    closeTimer = window.setTimeout(() => {
      setClosing(false);
      setCommandOpen(false);
      setReset(undefined);
      act({ type: "focusContent" });
    }, state.settings.reduceMotion || matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 110);
  };
  const choose = (i: number) => { if (!closing() && !reset()) items()[i]?.run(); };
  const selected = () => items()[sel()];
  const group = (i: number) => {
    if (palette() === "drift" || query().trim()) return;
    if (palette() === "classic" && i === 0) return;
    const kind = items()[i]?.kind;
    if (kind === items()[i - 1]?.kind) return;
    if (kind === "tab") return "Recent tabs";
    if (kind === "command") return "Quick actions";
    if (kind === "closed") return "Recently closed";
  };
  const verb = () => {
    switch (selected()?.kind) {
      case "open": return looksLikeUrl(query().trim()) ? "Open" : "Search";
      case "tab": return "Switch to tab";
      case "closed": return "Reopen";
      case "history": return "Open";
      default: return selected()?.key === "clear-site" ? "Review" : "Run";
    }
  };

  createEffect(() => {
    if (!commandOpen() || reset()) return;
    if (!selected()) setSel(0);
    const index = sel();
    const frame = requestAnimationFrame(() => document.getElementById(`cmd-${index}`)?.scrollIntoView({ block: "nearest" }));
    onCleanup(() => cancelAnimationFrame(frame));
  });

  const onKey = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    const n = items().length;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "Tab") {
      e.preventDefault();
      const controls = [...(e.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("input, button:enabled")];
      const i = controls.indexOf(document.activeElement as HTMLElement);
      controls[(i + (e.shiftKey ? -1 : 1) + controls.length) % controls.length]?.focus();
    } else if (e.target !== input) return;
    else if (e.key === "ArrowDown") {
      e.preventDefault();
      setSel((sel() + 1) % Math.max(n, 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setSel((sel() - 1 + n) % Math.max(n, 1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      choose(sel());
    }
  };

  return (
    <Show when={commandOpen()}>
      <div class="cmd-backdrop" classList={{ closing: closing(), empty: !activeTab() }} onPointerDown={(e) => e.target === e.currentTarget && close()}>
        <div class="cmd" data-palette={reset() ? undefined : palette()} classList={{ "cmd-sheet": !reset() && palette() !== "drift" }}
          role="dialog" aria-modal="true" aria-label="Command bar" onKeyDown={onKey}
          onPointerDown={(e) => e.target === e.currentTarget && close()}>
          <Show when={reset()} keyed>
            {(request) => (
              <div class="cmd-review" ref={(el) => queueMicrotask(() => el.querySelector("button")?.focus())}>
                <span class="prompt-context"><IconGlobe /> Site data</span>
                <h2 class="dialog-title">Clear data for <bdi>{request.site}</bdi>?</h2>
                <p class="dialog-text">This can sign you out and remove site preferences. Open tabs for this host will reload.</p>
                <div class="dialog-actions">
                  <Button onClick={close}>Cancel</Button>
                  <Button variant="danger" onClick={() => {
                    if (closing()) return;
                    if (activeSite() === request.site && activeTab()?.id === request.tab && currentProfileKey() === request.profile) {
                      send({ kind: "sites", op: "clearSite", site: request.site });
                    } else showToast("Tab changed. No site data was cleared.");
                    close();
                  }}>Clear data</Button>
                </div>
              </div>
            )}
          </Show>
          <Show when={!reset()}>
          <div class="cmd-input">
            <Show when={afterglow()} fallback={<IconSearch />}>
              <IconMirage />
              <PaletteSunset quiet={!!query()} />
            </Show>
            <input
              ref={input}
              value={query()}
              role="combobox"
              aria-label="Search tabs, commands, or the web"
              aria-expanded={!!items().length}
              aria-controls="cmd-results"
              aria-activedescendant={selected() ? `cmd-${sel()}` : undefined}
              aria-autocomplete="list"
              placeholder="Search or enter an address"
              spellcheck={false}
              autocomplete="off"
              onInput={(e) => {
                setQuery(e.currentTarget.value);
                setSel(0);
              }}
              onBlur={() => requestAnimationFrame(() => commandOpen() && !reset() && document.activeElement === document.body && input.focus())}
            />
            <Kbd>Esc</Kbd>
          </div>
          <div class="cmd-panel" style={{ "--rows": Math.min(items().length, 8), "--selection": sel() }}>
            <div class="cmd-list" id="cmd-results" role="listbox" aria-label="Results">
              <For each={items()}>
                {(it, i) => (
                  <>
                    <Show when={group(i())}>{(name) => <div class="cmd-group" aria-hidden="true">{name()}</div>}</Show>
                    <div
                      class="cmd-item"
                      id={`cmd-${i()}`}
                      data-kind={it.kind}
                      classList={{ selected: sel() === i() }}
                      role="option"
                      aria-selected={sel() === i()}
                      onPointerMove={(e) => { if (e.movementX || e.movementY) setSel(i()); }}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => choose(i())}
                    >
                      <span class="cmd-icon">{it.icon}</span>
                      <span class="cmd-title">{it.title}</span>
                      <Show when={it.subtitle}>
                        <Show when={afterglow() && it.kind === "command" && it.subtitle?.startsWith("Ctrl+")}
                          fallback={<span class="cmd-sub">{it.subtitle}</span>}>
                          <span class="cmd-keys"><For each={it.subtitle?.split("+")}>{key => <Kbd>{key}</Kbd>}</For></span>
                        </Show>
                      </Show>
                      <Show when={palette() !== "drift" && sel() === i()} fallback={
                        <span class="cmd-kind">{it.kind === "open" ? it.subtitle : { tab: "Tab", history: "History", closed: "Closed", command: "Action" }[it.kind]}</span>
                      }>
                        <span class="cmd-enter"><span>{verb()}</span><Kbd>↵</Kbd></span>
                      </Show>
                    </div>
                  </>
                )}
              </For>
            </div>
          <Show when={palette() !== "classic"}>
          <footer class="cmd-foot">
            <Show when={historyAvailable()}>
              <button title="Bookmarks" onClick={run({ type: "openInternal", url: "mirage://bookmarks" })}><IconStar /><span>Bookmarks</span></button>
              <button title="History (Ctrl+H)" onClick={run({ type: "openInternal", url: "mirage://history" })}>
                <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-linecap="round" aria-hidden="true">
                  <path d="M2 6a6 6 0 1 1 .4 5M1 2.5V6h3.5M8 4.5V8l2.5 1.5" />
                </svg>
                <span>History</span>
              </button>
              <button title="Downloads (Ctrl+J)" onClick={run({ type: "downloadsPage" })}><IconDownload /><span>Downloads</span></button>
            </Show>
            <button title="Settings (Ctrl+,)" onClick={() => { setCommandOpen(false); openSettings(); }}><IconGear /><span>Settings</span></button>
            <Show when={afterglow()} fallback={
              <button class="cmd-go" onClick={() => choose(sel())}>
                <Show when={verb()} keyed>{(action) => <b>{action}</b>}</Show> <Kbd>↵</Kbd>
              </button>
            }>
              <span class="cmd-space">{currentSpace()?.name}</span>
            </Show>
          </footer>
          </Show>
          </div>
          </Show>
        </div>
      </div>
    </Show>
  );
}
