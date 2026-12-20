import { createEffect, createMemo, createSignal, For, onCleanup, Show, type JSX } from "solid-js";
import { act, actTyped, historyOp, nextHistoryRequestId, on, passwordOp, send, type Action, type HistoryHit, type Tab } from "../ipc";
import { activeSplit, activeTab, commandOpen, currentProfileKey, currentSpace, dark, openSettings, setCommandOpen, setOverviewOpen, setSettingsOpen, state } from "../store";
import { IconCamera, IconCopy, IconDownload, IconFilePdf, IconGear, IconGlobe, IconGrid, IconMask, IconPlus, IconSearch, IconSplit, IconStar } from "./icons";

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
  if (a.type === "activate" || a.type === "newTab" || a.type === "reopenClosed") setSettingsOpen(false);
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

function httpSiteHost(url: string): string | null {
  try {
    const parsed = new URL(url);
    return (parsed.protocol === "http:" || parsed.protocol === "https:") && parsed.hostname !== "mirage.pdf"
      ? parsed.hostname
      : null;
  } catch {
    return null;
  }
}

const TabIcon = (p: { tab?: Tab; favicon?: string | null }) => {
  const src = () => p.tab?.favicon ?? p.favicon;
  return <Show when={src()} fallback={<IconGlobe />}><img src={src()!} alt="" width="16" height="16" /></Show>;
};

function commands(): Item[] {
  const t = activeTab();
  const site = t ? httpSiteHost(t.url) : null;
  const privateSpace = currentSpace()?.private ?? false;
  const c = (key: string, title: string, a: Action, subtitle?: string): Item => ({ key, title, subtitle, kind: "command", run: run(a) });
  return [
    ...(t ? [...(!privateSpace ? [c("ess", t.essential ? "Remove from Essentials" : "Add to Essentials", { type: "toggleEssential", id: t.id }, "Ctrl+Shift+D")] : []),
             c("pin", t.pinned ? "Unpin tab" : "Pin tab", { type: "togglePin", id: t.id }, "Ctrl+D"),
             c("dup", "Duplicate tab", { type: "duplicate", id: t.id }),
             c("close", "Close tab", { type: "closeTab", id: t.id }, "Ctrl+W"),
             c("reload", "Reload", { type: "reload" }, "Ctrl+R"),
             c("print", "Print…", { type: "print" }, "Ctrl+P"),
             c("mute", t.muted ? "Unmute tab" : "Mute tab", { type: "toggleMute", id: t.id }),
             { key: "copy", title: "Copy URL", kind: "command" as const, run: () => void navigator.clipboard.writeText(t.url).finally(() => { setCommandOpen(false); act({ type: "focusContent" }); }) }]
        : []),
    ...(site && !privateSpace ? [{
      key: "clear-site",
      title: "Clear data for this site",
      subtitle: site,
      kind: "command" as const,
      run: () => {
        setCommandOpen(false);
        send({ kind: "sites", op: "clearSite", site });
      },
    }] : []),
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
  const keys = currentSpace()?.agent ? ["shot", "theme", "settings"]
    : !tab || tab.url.startsWith("mirage://")
    ? currentSpace()?.private ? ["pdf", "theme", "settings"] : ["ov", "bookmarks", "downloads"]
    : tab.url.startsWith("https://mirage.pdf/") ? ["shot", split, "fit"]
    : activeSplit() ? ["swapsplit", "unsplit", "shot"] : ["splitview", "shot", "copy"];
  const icons: Record<string, () => JSX.Element> = {
    splitview: IconSplit, swapsplit: IconSplit, unsplit: IconSplit, shot: IconCamera, fit: IconFilePdf,
    copy: IconCopy, ov: IconGrid, bookmarks: () => <IconStar />, downloads: IconDownload, pdf: IconFilePdf,
  };
  const available = commands();
  return keys.flatMap((key) => {
    const item = available.find((c) => c.key === key);
    const Icon = icons[key] ?? IconGear;
    return item ? [{ ...item, icon: <Icon /> }] : [];
  });
}

export default function CommandBar() {
  let input!: HTMLInputElement;
  const [query, setQuery] = createSignal("");
  const [sel, setSel] = createSignal(0);
  const [closing, setClosing] = createSignal(false);
  const [historyHits, setHistoryHits] = createSignal<HistoryHit[]>([]);
  let historyReqId = 0;

  createEffect(() => {
    const q = query().trim();
    if (!commandOpen() || !q) {
      historyReqId = 0;
      setHistoryHits([]);
      return;
    }
    historyReqId = 0;
    setHistoryHits([]);
    const timer = window.setTimeout(() => {
      historyReqId = nextHistoryRequestId();
      historyOp("suggest", { q, reqId: historyReqId, private: !!currentSpace()?.private });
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
      setClosing(false);
      if (!commandOpen()) {
        setQuery("");
        setSel(0);
      }
      setCommandOpen(true);
      requestAnimationFrame(() => input?.focus());
    }),
  );

  const items = createMemo<Item[]>(() => {
    if (!commandOpen()) return [];
    const q = query().trim();
    const ql = q.toLowerCase();
    const cur = currentProfileKey();
    const inAgent = !!currentSpace()?.agent;
    const privateSpace = currentSpace()?.private ?? false;
    const spaceOk = (id: number) => {
      const s = state.spaces.find((x) => x.id === id);
      return !!s && (privateSpace ? s.private && s.id === state.currentSpace : !s.private && (s.profile ?? null) === cur && (inAgent || !s.agent));
    };
    const inProfile = (t: Tab) => (privateSpace ? !t.essential && t.space === state.currentSpace : t.essential ? (t.essentialProfile ?? null) === cur : spaceOk(t.space));
    const badge = (t: Tab) => (t.essential ? "Essential" : t.space === state.currentSpace ? undefined : state.spaces.find((s) => s.id === t.space)?.name);
    const tabs = state.tabs.filter((t) => t.id !== currentSpace()?.active && inProfile(t));
    const closed = privateSpace ? [] : state.closed.map((c, i) => ({ c, i })).filter(({ c }) => spaceOk(c.space));
    if (!q) {
      const recent = [...tabs].sort((a, b) => b.lastActive - a.lastActive).slice(0, 6);
      return [
        ...suggestions(),
        ...recent.map((t): Item => ({
          key: `t${t.id}`, kind: "tab", title: t.title || host(t.url), subtitle: badge(t) ?? host(t.url),
          icon: <TabIcon tab={t} />, run: run({ type: "activate", id: t.id }),
        })),
        ...closed.slice(0, 3).map(({ c, i }): Item => ({
          key: `c${i}`, kind: "closed", title: c.title || host(c.url), subtitle: "Recently closed",
          icon: <IconGlobe />, run: i === 0 ? run({ type: "reopenClosed" }) : run({ type: "newTab", url: c.url }),
        })),
      ];
    }
    const open: Item = {
      key: "open", kind: "open",
      title: looksLikeUrl(q) ? q : `Search for “${q}”`,
      subtitle: looksLikeUrl(q) ? "Open in new tab" : "Google",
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
    for (const c of commands()) {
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
    setTimeout(() => {
      setClosing(false);
      setCommandOpen(false);
      act({ type: "focusContent" });
    }, 110);
  };
  const choose = (i: number) => items()[i]?.run();

  createEffect(() => {
    const index = sel();
    if (commandOpen()) requestAnimationFrame(() => input?.closest(".cmd")?.querySelectorAll(".cmd-item")[index]?.scrollIntoView({ block: "nearest" }));
  });

  const onKey = (e: KeyboardEvent) => {
    const n = items().length;
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "ArrowDown" || (e.key === "Tab" && !e.shiftKey)) {
      e.preventDefault();
      setSel((sel() + 1) % Math.max(n, 1));
    } else if (e.key === "ArrowUp" || (e.key === "Tab" && e.shiftKey)) {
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
        <div class="cmd" role="dialog" aria-label="Command bar">
          <div class="cmd-input">
            <IconSearch />
            <input
              ref={input}
              value={query()}
              placeholder="Search tabs, commands, or the web"
              spellcheck={false}
              autocomplete="off"
              onInput={(e) => {
                setQuery(e.currentTarget.value);
                setSel(0);
              }}
              onKeyDown={onKey}
              onBlur={() => requestAnimationFrame(() => commandOpen() && document.activeElement === document.body && input.focus())}
            />
          </div>
          <Show when={items().length}>
            <div class="cmd-list" role="listbox">
              <For each={items()}>
                {(it, i) => (
                  <div
                    class="cmd-item"
                    classList={{ selected: sel() === i() }}
                    role="option"
                    aria-selected={sel() === i()}
                    onPointerMove={() => setSel(i())}
                    onClick={() => choose(i())}
                  >
                    <span class="cmd-icon">{it.icon}</span>
                    <span class="cmd-title">{it.title}</span>
                    <Show when={it.subtitle}><span class="cmd-sub">{it.subtitle}</span></Show>
                    <Show when={sel() === i()}><span class="cmd-enter">↵</span></Show>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </div>
      </div>
    </Show>
  );
}
