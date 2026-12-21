// Downloads UI: top-bar popover panel, the mirage://downloads page and the
// completion toast/badge wiring. Rows are shared between panel and page.
import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { downloadOp, on, type DownloadEntry } from "../ipc";
import {
  downloads,
  isDownloadsTab,
  downloadsPanelOpen,
  openSettings,
  setDownloadsPanelOpen,
  setDownloadsUnseen,
  toggleDownloadsPage,
} from "../store";
import { showToast } from "../toast";
import {
  IconClose,
  IconCopy,
  IconDownload,
  IconFileApp,
  IconFileArchive,
  IconFileAudio,
  IconFileDoc,
  IconFileGeneric,
  IconFileImage,
  IconFilePdf,
  IconFileVideo,
  IconFolder,
  IconGear,
  IconPause,
  IconPlay,
  IconReload,
  IconTrash,
} from "./icons";
import { openMenu } from "./Menu";
import { Button, IconButton, Select } from "./ui";
import { ManagerSearch } from "./ManagerSearch";
import { downloadCategory, matchesQuery } from "../managerUtils";
import "./manager-pages.css";

export function fmtBytes(n: number): string {
  if (n < 0) return "";
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return "";
  }
}

const EXTS: Record<string, string> = {
  zip: "archive", "7z": "archive", rar: "archive", tar: "archive", gz: "archive", "tar.gz": "archive",
  png: "image", jpg: "image", jpeg: "image", gif: "image", webp: "image", svg: "image", bmp: "image", ico: "image",
  mp4: "video", mkv: "video", webm: "video", mov: "video", avi: "video",
  mp3: "audio", wav: "audio", flac: "audio", ogg: "audio", m4a: "audio",
  pdf: "pdf",
  doc: "doc", docx: "doc", xls: "doc", xlsx: "doc", ppt: "doc", pptx: "doc", txt: "doc", md: "doc", csv: "doc",
  exe: "exe", msi: "exe", dll: "exe", bat: "exe", ps1: "exe", "": "other",
};

function fileKind(name: string): string {
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return EXTS[ext] ?? (EXTS[name.toLowerCase()] ?? "other");
}

/** Monochrome file-kind glyph tile. */
export function FileIcon(p: { name: string; small?: boolean }) {
  const kind = () => fileKind(p.name);
  const glyph = () => {
    switch (kind()) {
      case "image": return <IconFileImage />;
      case "video": return <IconFileVideo />;
      case "audio": return <IconFileAudio />;
      case "archive": return <IconFileArchive />;
      case "pdf": return <IconFilePdf />;
      case "doc": return <IconFileDoc />;
      case "exe": return <IconFileApp />;
      default: return <IconFileGeneric />;
    }
  };
  return <span class="dl-tile" classList={{ sm: !!p.small }}>{glyph()}</span>;
}

function fmtDur(s: number): string {
  s = Math.max(0, Math.round(s));
  if (s < 60) return `${s} sec`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.round(m / 60)} hr`;
}

/** Remaining-time estimate: WV2's estimatedEndTime first, then the observed
 *  transfer rate; empty when neither is usable. */
function etaText(d: DownloadEntry): string {
  const t = Date.parse(d.estEnd);
  if (d.estEnd && !Number.isNaN(t)) {
    const s = (t - Date.now()) / 1000;
    if (s > 0) return `${fmtDur(s)} left`;
  }
  if (d.state === "inProgress" && d.total > 0 && d.received > 0) {
    const elapsed = (Date.now() - d.started) / 1000;
    if (elapsed > 2) {
      const left = ((d.total - d.received) / d.received) * elapsed;
      if (left > 0) return `~${fmtDur(left)} left`;
    }
  }
  return "";
}

/** Sub-line under the filename, per the Ask-style spec. */
export function statusLine(d: DownloadEntry): string {
  switch (d.state) {
    case "inProgress": {
      const size = d.total > 0 ? `${fmtBytes(d.received)} of ${fmtBytes(d.total)}` : fmtBytes(d.received) || "…";
      const eta = etaText(d);
      return eta ? `${size} · ${eta}` : size;
    }
    case "paused":
      return `Paused · ${d.total > 0 ? `${fmtBytes(d.received)} of ${fmtBytes(d.total)}` : fmtBytes(d.received)}`;
    case "completed":
      return fmtBytes(d.total > 0 ? d.total : d.received) || hostOf(d.url);
    case "failed":
      return d.reason || "Download failed";
    case "interrupted":
      return d.reason || "Interrupted";
    case "canceled":
      return "Canceled";
  }
}

function progressOf(d: DownloadEntry): number {
  if (d.state !== "inProgress" && d.state !== "paused") return d.state === "completed" ? 1 : 0;
  if (d.total <= 0) return -1; // indeterminate
  return Math.max(0, Math.min(1, d.received / d.total));
}

function timeOf(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

async function copyDownloadUrl(url: string) {
  try {
    await navigator.clipboard.writeText(url);
    showToast("Download link copied");
  } catch {
    showToast("Couldn't copy the link");
  }
}

function rowMenu(e: MouseEvent, d: DownloadEntry) {
  const items = [];
  if (d.state === "completed" && !d.deleted) {
    items.push({ label: "Open", onSelect: () => downloadOp("open", d.id) });
    items.push({ label: "Show in folder", onSelect: () => downloadOp("showInFolder", d.id) });
  }
  items.push({
    label: "Copy download link",
    onSelect: () => copyDownloadUrl(d.url),
  });
  if (["failed", "interrupted", "canceled"].includes(d.state)) {
    items.push({ label: "Retry", onSelect: () => downloadOp("retry", d.id) });
  }
  if (downloadCategory(d.state) !== "Active") {
    items.push({ separator: true as const });
    items.push({ label: "Remove from list", onSelect: () => downloadOp("remove", d.id) });
  }
  openMenu(e, items);
}

/** Keep the file action and transfer controls independent keyboard targets. */
export function DownloadRow(p: { d: DownloadEntry; compact?: boolean }) {
  const d = () => p.d;
  const pct = () => progressOf(d());
  const active = () => downloadCategory(d().state) === "Active";
  const openable = () => d().state === "completed" && !d().deleted;
  const unfinished = () => downloadCategory(d().state) === "Unfinished";
  const status = () => {
    const text = d().deleted ? "File missing" : statusLine(d());
    const host = hostOf(d().url);
    return p.compact || !host || text === host ? text : text + " · " + host;
  };
  return (
    <div class="dl-row" classList={{ deleted: d().deleted }} data-state={d().state}
      onContextMenu={(e) => rowMenu(e, d())} title={d().path}>
      <FileIcon name={d().name} small={p.compact} />
      <div class="dl-meta">
        <Show when={openable()} fallback={<span class="dl-name">{d().name}</span>}>
          <button type="button" class="dl-name dl-open" aria-label={"Open " + d().name}
            onClick={() => downloadOp("open", d().id)}>{d().name}</button>
        </Show>
        <span class="dl-sub" classList={{ err: unfinished() || d().deleted }} title={status()}>{status()}</span>
        <Show when={active()}>
          <div class="dl-progress" classList={{ indeterminate: pct() < 0, paused: d().state === "paused" }}
            role="progressbar" aria-label={d().name}
            aria-valuenow={pct() < 0 ? undefined : Math.round(pct() * 100)} aria-valuetext={statusLine(d())}>
            <div class="dl-progress-fill" style={pct() >= 0 ? { width: Math.round(pct() * 100) + "%" } : {}} />
          </div>
        </Show>
      </div>
      <div class="dl-right" role="group" aria-label={d().name}>
        <Show when={!p.compact}><span class="dl-time" title={new Date(d().started).toLocaleString()}>{timeOf(d().started)}</span></Show>
        <Show when={active()}>
          <IconButton title={d().state === "paused" ? "Resume" : "Pause"}
            onClick={() => downloadOp(d().state === "paused" ? "resume" : "pause", d().id)}>
            <Show when={d().state === "paused"} fallback={<IconPause />}><IconPlay /></Show>
          </IconButton>
          <IconButton title="Cancel download" onClick={() => downloadOp("cancel", d().id)}><IconClose /></IconButton>
        </Show>
        <Show when={unfinished()}>
          <IconButton title="Retry download" onClick={() => downloadOp("retry", d().id)}><IconReload /></IconButton>
        </Show>
        <Show when={openable()}>
          <IconButton title="Show in folder" onClick={() => downloadOp("showInFolder", d().id)}><IconFolder /></IconButton>
        </Show>
        <Show when={!p.compact}>
          <IconButton title="Copy download link" onClick={() => void copyDownloadUrl(d().url)}><IconCopy /></IconButton>
        </Show>
        <Show when={!active()}>
          <IconButton title="Remove from list" onClick={() => downloadOp("remove", d().id)}><IconTrash /></IconButton>
        </Show>
      </div>
    </div>
  );
}

/** Aggregate progress for the top-bar ring; -1 = indeterminate, null = idle. */
export function aggregateProgress(): number | null {
  const act = downloads().filter((d) => d.state === "inProgress" || d.state === "paused");
  if (!act.length) return null;
  const total = act.reduce((s, d) => s + Math.max(0, d.total), 0);
  if (act.some((d) => d.total <= 0)) return -1;
  return Math.min(1, act.reduce((s, d) => s + Math.max(0, d.received), 0) / total);
}

const PANEL_N = 6;

/** Anchored popover under the top-bar downloads button. */
export function DownloadsPanel() {
  // keep mounted through the 100ms exit animation
  const [closing, setClosing] = createSignal(false);
  const [render, setRender] = createSignal(false);
  createEffect(() => {
    if (downloadsPanelOpen()) {
      setRender(true);
      setClosing(false);
    } else if (render()) {
      setClosing(true);
      const t = setTimeout(() => {
        setRender(false);
        setClosing(false);
      }, 110);
      onCleanup(() => clearTimeout(t));
    }
  });
  const close = () => {
    setDownloadsPanelOpen(false);
    setDownloadsUnseen(false);
  };
  const recent = () => downloads().slice(0, PANEL_N);
  return (
    <Show when={render()}>
      <div class="dl-panel" classList={{ closing: closing() }} data-overlay>
        <div class="dl-panel-head">
          <span>Downloads</span>
          <IconButton title="Open downloads folder" onClick={() => downloadOp("openDir")}>
            <IconFolder />
          </IconButton>
        </div>
        <Show when={recent().length} fallback={<div class="dl-panel-empty">No downloads yet</div>}>
          <For each={recent()}>{(d) => <DownloadRow d={d} compact />}</For>
        </Show>
        <div class="dl-panel-foot">
          <button type="button" class="m-btn ghost" style={{ width: "100%", "justify-content": "center" }} onClick={() => { close(); toggleDownloadsPage(); }}>
            Show all downloads
          </button>
        </div>
      </div>
    </Show>
  );
}

function dayKey(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const yest = new Date(today);
  yest.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === yest.toDateString()) return "Yesterday";
  return "Earlier";
}

/** Full-page downloads manager (mirage://downloads, Ctrl+J). */
export function DownloadsPage() {
  const [query, setQuery] = createSignal("");
  const [filter, setFilter] = createSignal("All");
  const [clearing, setClearing] = createSignal(false);
  let search!: HTMLInputElement;
  const filtered = createMemo(() => downloads().filter((d) =>
    (filter() === "All" || filter() === downloadCategory(d.state)) &&
    (!query().trim() || matchesQuery(query(), d.name, d.url, d.path, fileKind(d.name), d.state, d.reason)),
  ));
  const activeCount = createMemo(() => downloads().filter((d) => downloadCategory(d.state) === "Active").length);
  const groups = createMemo(() => {
    const byDay = new Map<string, DownloadEntry[]>();
    for (const d of filtered()) {
      const day = dayKey(d.started);
      if (!byDay.has(day)) byDay.set(day, []);
      byDay.get(day)!.push(d);
    }
    return byDay;
  });
  const reset = () => {
    setQuery("");
    setFilter("All");
    search.focus();
  };
  return (
    <div class="downloads-page library-page" data-overlay onKeyDown={(e) => {
      if (e.key === "Escape") setClearing(false);
    }}>
      <div class="dl-col">
        <header class="library-head">
          <span class="library-mark" aria-hidden="true"><IconDownload /></span>
          <div class="library-heading">
            <h1>Downloads</h1>
            <span role="status">
              {downloads().length} {downloads().length === 1 ? "file" : "files"}
              <Show when={activeCount()}> · {activeCount()} active</Show>
            </span>
          </div>
          <div class="library-actions">
            <Button icon={<IconFolder />} onClick={() => downloadOp("openDir")}>Open folder</Button>
            <IconButton title="Download settings" onClick={() => openSettings("downloads")}><IconGear /></IconButton>
          </div>
        </header>
        <div class="mgr-tools">
          <ManagerSearch value={query()} onInput={setQuery} primary={isDownloadsTab}
            ref={(el) => (search = el)} placeholder="Search files or sites" />
          <Select ariaLabel="Filter downloads" value={filter()} onChange={setFilter}
            options={["All", "Active", "Completed", "Unfinished"].map((value) =>
              ({ value, label: value === "All" ? "All downloads" : value }))} />
        </div>
        <Show when={downloads().length}>
          <div class="library-list-actions">
            <Show when={query().trim() || filter() !== "All"}>
              <span role="status">{filtered().length} of {downloads().length}</span>
            </Show>
            <Button variant="ghost" disabled={!downloads().some((d) => d.state === "completed")}
              title="Clear completed downloads from the list and keep the files"
              onClick={() => { setClearing(false); downloadOp("clearCompleted"); }}>Clear completed</Button>
            <Button variant="ghost" onClick={() => setClearing(!clearing())}>Clear all…</Button>
          </div>
          <Show when={clearing()}>
            <div class="mgr-confirm">
              <span role="alert">Clear the entire list? This cancels active downloads and keeps downloaded files.</span>
              <Button variant="ghost" onClick={() => setClearing(false)}>Keep list</Button>
              <Button variant="danger" onClick={() => {
                setClearing(false);
                downloadOp("clearAll");
                reset();
              }}>{activeCount() ? "Cancel downloads and clear" : "Clear list"}</Button>
            </div>
          </Show>
        </Show>
        <For each={[...groups().keys()]} fallback={
          <div class="library-empty" role="status">
            <svg class="library-art" viewBox="0 0 196 108" aria-hidden="true">
              <path class="art-trail" d="M12 65c19-42 70-28 51-44-14-11-21 18 12 17M133 49q36 11 49-18" />
              <path d="M45 89h108m-119 0h4m122 0h9" opacity=".35" />
              <path class="art-shade" d="M57 71 69 50h58l12 21v10q0 6-6 6H63q-6 0-6-6Z" />
              <path class="art-paper" d="M76 63V24q0-6 6-6h32l7 7v38" />
              <path class="art-accent" d="M114 18v8h7M98 31v23m-9-9 9 9 9-9" />
              <path class="art-paper" d="M57 69h26l5 7h20l5-7h26v12q0 6-6 6H63q-6 0-6-6Z" />
              <path class="art-accent" d="M145 23v10m-5-5h10M38 58v6m-3-3h6" />
            </svg>
            <Show when={downloads().length} fallback={
              <>
                <h2>No downloads yet</h2>
                <p>Files you download will appear here. You can pause transfers and find finished files in their folder.</p>
              </>
            }>
              <h2>No matching downloads</h2>
              <Button onClick={reset}>Clear filters</Button>
            </Show>
          </div>
        }>
          {(day) => (
            <section>
              <h2 class="library-day">{day}</h2>
              <For each={groups().get(day)}>{(d) => <DownloadRow d={d} />}</For>
            </section>
          )}
        </For>
      </div>
    </div>
  );
}

/** Wires host download pushes to the store signals, page toggle, toast and badge. */
export function useDownloadEvents() {
  const seen = new Map<number, string>();
  const offs = [
    on("ui-action", (m) => {
      if (m.name === "downloads-page") toggleDownloadsPage();
      if (m.name === "downloads-panel") {
        setDownloadsPanelOpen(true);
        setDownloadsUnseen(false);
      }
    }),
    on("downloads", (m) => {
      const now = new Map(m.list.map((d) => [d.id, d.state] as const));
      for (const d of m.list) {
        const prev = seen.get(d.id);
        // Fresh completion (this session or a state flip to completed).
        if (d.state === "completed" && prev !== "completed" && prev !== undefined) {
          if (!downloadsPanelOpen()) {
            showToast({
              text: `${d.name} downloaded`,
              action: { label: "Open", run: () => downloadOp("open", d.id) },
            });
          }
          setDownloadsUnseen(true);
        }
      }
      seen.clear();
      now.forEach((v, k) => seen.set(k, v));
    }),
  ];
  const onDown = (e: PointerEvent) => {
    if (!downloadsPanelOpen()) return;
    const t = e.target as HTMLElement;
    if (!t.closest(".dl-wrap") && !t.closest(".dl-panel")) setDownloadsPanelOpen(false);
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    if (downloadsPanelOpen()) {
      e.preventDefault();
      e.stopPropagation();
      setDownloadsPanelOpen(false);
    }
  };
  window.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey, true);
  onCleanup(() => {
    offs.forEach((off) => off());
    window.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey, true);
  });
}
