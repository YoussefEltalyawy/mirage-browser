// Downloads UI: top-bar popover panel, the mirage://downloads page and the
// completion toast/badge wiring. Rows are shared between panel and page.
import { createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { downloadOp, on, type DownloadEntry } from "../ipc";
import {
  downloads,
  downloadsDir,
  downloadsPageOpen,
  downloadsPanelOpen,
  setDownloadsPageOpen,
  setDownloadsPanelOpen,
  setDownloadsUnseen,
  toggleDownloadsPage,
} from "../store";
import { showToast } from "../toast";
import { IconClose, IconFolder, IconPause, IconPlay, IconTrash } from "./icons";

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

/** Small letter tile keyed by file kind (archive/image/pdf/exe/…). */
export function FileIcon(p: { name: string }) {
  const kind = () => fileKind(p.name);
  return <span class="dl-kind" data-kind={kind()}>{kind()[0].toUpperCase()}</span>;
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

export function statusLine(d: DownloadEntry): string {
  const size = d.total > 0 ? `${fmtBytes(d.received)} of ${fmtBytes(d.total)}` : fmtBytes(d.received) || "…";
  switch (d.state) {
    case "inProgress": {
      const eta = etaText(d);
      const host = hostOf(d.url);
      return eta ? `${size} · ${eta}` : host ? `${size} · ${host}` : size;
    }
    case "paused":
      return `Paused · ${size}`;
    case "completed":
      return `Completed · ${fmtBytes(d.total > 0 ? d.total : d.received)}${hostOf(d.url) ? ` · ${hostOf(d.url)}` : ""}`;
    case "failed":
      return `Failed: ${d.reason || "Download failed"}`;
    case "interrupted":
      return "Interrupted";
    case "canceled":
      return "Canceled";
  }
}

function progressOf(d: DownloadEntry): number {
  if (d.state !== "inProgress" && d.state !== "paused") return d.state === "completed" ? 1 : 0;
  if (d.total <= 0) return -1; // indeterminate
  return Math.min(1, d.received / d.total);
}

/** One download row: icon, name, status, progress, hover actions. */
export function DownloadRow(p: { d: DownloadEntry }) {
  const d = () => p.d;
  const pct = () => progressOf(d());
  const active = () => d().state === "inProgress" || d().state === "paused";
  const openable = () => d().state === "completed" && !d().deleted;
  const open = () => {
    if (openable()) downloadOp("open", d().id);
  };
  return (
    <div class="dl-row" classList={{ done: d().state === "completed", deleted: d().deleted }}>
      <button class="dl-main" onClick={open} title={d().path}>
        <FileIcon name={d().name} />
        <span class="dl-text">
          <span class="dl-name">{d().name}</span>
          <span class="dl-status">{d().deleted ? "Deleted" : statusLine(d())}</span>
        </span>
      </button>
      <Show when={active() && pct() >= 0}>
        <div class="dl-bar"><div class="dl-bar-fill" style={{ width: `${Math.round(pct() * 100)}%` }} /></div>
      </Show>
      <Show when={active() && pct() < 0}>
        <div class="dl-bar indeterminate"><div class="dl-bar-fill" /></div>
      </Show>
      <div class="dl-actions">
        <Show when={d().state === "inProgress"}>
          <button class="dl-act" title="Pause" onClick={() => downloadOp("pause", d().id)}><IconPause /></button>
        </Show>
        <Show when={d().state === "paused"}>
          <button class="dl-act" title="Resume" onClick={() => downloadOp("resume", d().id)}><IconPlay /></button>
        </Show>
        <Show when={active()}>
          <button class="dl-act" title="Cancel" onClick={() => downloadOp("cancel", d().id)}><IconClose /></button>
        </Show>
        <Show when={["failed", "interrupted", "canceled"].includes(d().state)}>
          <button class="dl-act" title="Retry" onClick={() => downloadOp("retry", d().id)}><IconPlay /></button>
        </Show>
        <Show when={d().state !== "inProgress" && d().state !== "paused" && !d().deleted}>
          <button class="dl-act" title="Show in folder" onClick={() => downloadOp("showInFolder", d().id)}><IconFolder /></button>
        </Show>
        <button class="dl-act" title="Remove" onClick={() => downloadOp("remove", d().id)}><IconTrash /></button>
      </div>
    </div>
  );
}

/** Aggregate progress for the top-bar ring; -1 = indeterminate, null = idle. */
export function aggregateProgress(): number | null {
  const act = downloads().filter((d) => d.state === "inProgress" || d.state === "paused");
  if (!act.length) return null;
  const total = act.reduce((s, d) => s + Math.max(0, d.total), 0);
  if (total <= 0) return -1;
  return Math.min(1, act.reduce((s, d) => s + Math.max(0, d.received), 0) / total);
}

const PANEL_N = 6;

/** Anchored popover under the top-bar downloads button. */
export function DownloadsPanel() {
  const close = () => {
    setDownloadsPanelOpen(false);
    setDownloadsUnseen(false);
  };
  const recent = () => downloads().slice(0, PANEL_N);
  return (
    <Show when={downloadsPanelOpen()}>
      <div class="dl-panel" data-overlay>
        <div class="dl-panel-head">
          <span>Downloads</span>
          <button class="dl-act" title="Open downloads folder" onClick={() => downloadOp("openDir")}><IconFolder /></button>
        </div>
        <Show
          when={recent().length}
          fallback={<div class="dl-empty">No downloads yet</div>}
        >
          <For each={recent()}>{(d) => <DownloadRow d={d} />}</For>
        </Show>
        <div class="dl-panel-foot">
          <button class="dl-link" onClick={() => downloadOp("openDir")}>Open downloads folder</button>
          <button class="dl-link" onClick={() => { close(); toggleDownloadsPage(); }}>See all downloads</button>
        </div>
      </div>
    </Show>
  );
}

function dayKey(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  const yest = new Date(today.getTime() - 86400_000);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === yest.toDateString()) return "Yesterday";
  return "Earlier";
}

/** Full-page downloads manager (mirage://downloads, Ctrl+J). */
export function DownloadsPage() {
  const [query, setQuery] = createSignal("");
  const list = () => downloads();
  const filtered = createMemo(() => {
    const q = query().trim().toLowerCase();
    const l = list();
    return q ? l.filter((d) => d.name.toLowerCase().includes(q) || d.url.toLowerCase().includes(q)) : l;
  });
  const groups = createMemo(() => {
    const out: { label: string; items: DownloadEntry[] }[] = [];
    for (const d of filtered()) {
      const label = dayKey(d.started);
      let g = out.find((x) => x.label === label);
      if (!g) out.push((g = { label, items: [] }));
      g.items.push(d);
    }
    return out;
  });
  const clearAll = () => downloadOp("clearAll");
  const clearDone = () => downloadOp("clearCompleted");
  return (
    <Show when={downloadsPageOpen()}>
      <div class="downloads-page" data-overlay>
        <header class="dl-page-head">
          <h1>Downloads</h1>
          <div class="dl-page-tools">
            <input
              class="dl-search"
              placeholder="Search downloads"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value)}
            />
            <Show when={list().some((d) => d.state === "completed")}>
              <button class="dl-btn" onClick={clearDone}>Clear completed</button>
            </Show>
            <Show when={list().length}>
              <button class="dl-btn danger" onClick={clearAll}>Clear all</button>
            </Show>
          </div>
        </header>
        <div class="dl-page-dir">{downloadsDir() || "Downloads"}</div>
        <div class="dl-page-list">
          <For
            each={groups()}
            fallback={<div class="dl-empty">{query() ? "No matching downloads" : "No downloads yet"}</div>}
          >
            {(g) => (
              <section class="dl-group">
                <h2>{g.label}</h2>
                <For each={g.items}>{(d) => <DownloadRow d={d} />}</For>
              </section>
            )}
          </For>
        </div>
      </div>
    </Show>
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
    } else if (downloadsPageOpen()) {
      e.preventDefault();
      e.stopPropagation();
      setDownloadsPageOpen(false);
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
