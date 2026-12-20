import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { render } from "solid-js/web";
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import { BlendMode, degrees, LineCapStyle, PDFDocument, rgb, StandardFonts } from "pdf-lib";
import "./pdf.css";
import { trackPosition } from "./position";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

type PanelMode = "none" | "draw" | "text";
type DrawTool = "pen" | "highlight" | "eraser";
type Pt = [number, number]; // normalized [0..1, 0..1] in unrotated page space
type Box = [number, number, number, number]; // [x, y, w, h] normalized [0..1]

interface StrokeAnn {
  id: string;
  page: number;
  kind: "pen" | "highlight";
  color: string;
  size: number;
  pts: Pt[];
}

interface TextHighlightAnn {
  id: string;
  page: number;
  kind: "text-highlight";
  color: string;
  rects: Box[];
}

interface TextAnn {
  id: string;
  page: number;
  kind: "text";
  color: string;
  size: number;
  at: Pt;
  text: string;
}

type Ann = StrokeAnn | TextHighlightAnn | TextAnn;

// Chrome PDF viewer highlighter palette (row 1 soft pastels, row 2 vivid pastels — matches screenshot)
const HI_COLORS = [
  "#f6aea9", "#fde293", "#a8dab5", "#aecbfa", "#fcc9ab",
  "#f28b82", "#fdd663", "#81c995", "#8ab4f8", "#fcad70",
];

// Chrome PDF viewer pen & text palette (5 columns × 4 rows)
const PEN_COLORS = [
  "#000000", "#5f6368", "#9aa0a6", "#ffffff", "#f28b82",
  "#fdd663", "#81c995", "#8ab4f8", "#c58af9", "#ff8bcb",
  "#d93025", "#f9ab00", "#1e8e3e", "#1a73e8", "#9334e6",
  "#c5221f", "#e37400", "#137333", "#185abc", "#7627bb",
];

const PEN_SIZES = [1, 2, 3.5, 6, 10];
const HI_SIZES = [10, 14, 18, 24, 32];
const ERASER_SIZES = [8, 14, 22, 32, 44];
const TEXT_SIZES = [11, 14, 17, 22, 28];

const uid = () => Math.random().toString(36).slice(2, 10);

function hexToRgb01(hex: string): [number, number, number] {
  const h = hex.replace("#", "");
  const n = parseInt(h.length === 3 ? h.split("").map((c) => c + c).join("") : h, 16) || 0;
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    bin += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(bin);
}

const webview = (window as unknown as {
  chrome?: {
    webview?: {
      postMessage(m: unknown): void;
      addEventListener(t: "message", f: (e: { data: unknown }) => void): void;
      removeEventListener(t: "message", f: (e: { data: unknown }) => void): void;
    };
  };
}).chrome?.webview;

function drawStrokePath(ctx: CanvasRenderingContext2D, pts: Pt[], w: number, h: number) {
  if (!pts.length) return;
  ctx.beginPath();
  ctx.moveTo(pts[0][0] * w, pts[0][1] * h);
  if (pts.length === 1) {
    ctx.lineTo(pts[0][0] * w + 0.1, pts[0][1] * h + 0.1);
  } else {
    for (let i = 1; i < pts.length - 1; i++) {
      const mx = ((pts[i][0] + pts[i + 1][0]) / 2) * w;
      const my = ((pts[i][1] + pts[i + 1][1]) / 2) * h;
      ctx.quadraticCurveTo(pts[i][0] * w, pts[i][1] * h, mx, my);
    }
    const last = pts[pts.length - 1];
    ctx.lineTo(last[0] * w, last[1] * h);
  }
  ctx.stroke();
}

/** Merges character/fragment ClientRects on the same text line into clean continuous bars. */
function rectsFromRange(range: Range, pageRect: DOMRect): Box[] {
  const raw = [...range.getClientRects()]
    .filter((r) => r.width > 1 && r.height > 2)
    .map((r) => ({
      x: Math.max(0, (r.left - pageRect.left) / pageRect.width),
      y: Math.max(0, (r.top - pageRect.top) / pageRect.height),
      w: Math.min(1, r.width / pageRect.width),
      h: Math.min(1, r.height / pageRect.height),
    }))
    .filter((r) => r.w > 0.001 && r.h > 0.002);

  if (!raw.length) return [];
  raw.sort((a, b) => (Math.abs(a.y - b.y) < Math.min(a.h, b.h) * 0.55 ? a.x - b.x : a.y - b.y));
  const merged: typeof raw = [];
  for (const r of raw) {
    const prev = merged[merged.length - 1];
    if (
      prev &&
      Math.abs(prev.y + prev.h / 2 - (r.y + r.h / 2)) < Math.min(prev.h, r.h) * 0.55 &&
      r.x <= prev.x + prev.w + 0.018
    ) {
      const right = Math.max(prev.x + prev.w, r.x + r.w);
      const top = Math.min(prev.y, r.y);
      const bot = Math.max(prev.y + prev.h, r.y + r.h);
      prev.x = Math.min(prev.x, r.x);
      prev.y = top;
      prev.w = right - prev.x;
      prev.h = bot - top;
    } else {
      merged.push({ ...r });
    }
  }
  return merged.map((m) => [m.x, m.y, m.w, m.h]);
}

function caretAtPoint(hitEl: HTMLElement, textLayer: HTMLElement, cx: number, cy: number): { range: Range; nearText: boolean } | null {
  hitEl.style.pointerEvents = "none";
  const under = document.elementFromPoint(cx, cy);
  const range = document.caretRangeFromPoint ? document.caretRangeFromPoint(cx, cy) : null;
  hitEl.style.pointerEvents = "";
  if (!range || !textLayer.contains(range.startContainer)) return null;
  const onSpan = !!under?.closest(".textLayer span");
  if (onSpan) return { range, nearText: true };
  // Also check proximity to the caret box so clicking slightly between letters still snaps to text.
  const rects = range.getClientRects();
  if (rects.length) {
    const r = rects[0];
    const dx = cx < r.left ? r.left - cx : cx > r.right ? cx - r.right : 0;
    const dy = cy < r.top ? r.top - cy : cy > r.bottom ? cy - r.bottom : 0;
    if (dx <= 10 && dy <= 6) return { range, nearText: true };
  }
  return { range, nearText: false };
}

function expandToWord(r: Range): Range {
  const node = r.startContainer;
  if (node.nodeType !== Node.TEXT_NODE) return r;
  const text = node.textContent || "";
  let s = r.startOffset;
  let e = r.startOffset;
  while (s > 0 && /\S/.test(text[s - 1])) s--;
  while (e < text.length && /\S/.test(text[e])) e++;
  const out = document.createRange();
  out.setStart(node, s);
  out.setEnd(node, e);
  return out;
}

function hitAnn(a: Ann, p: Pt, tol: number): boolean {
  switch (a.kind) {
    case "pen":
    case "highlight": {
      const r = tol + (a.kind === "highlight" ? 0.014 : 0.007);
      return a.pts.some(([x, y]) => Math.hypot(x - p[0], y - p[1]) < r);
    }
    case "text-highlight":
      return a.rects.some(([x, y, w, h]) => p[0] >= x - tol && p[0] <= x + w + tol && p[1] >= y - tol && p[1] <= y + h + tol);
    case "text":
      return Math.abs(p[0] - a.at[0]) < 0.07 && Math.abs(p[1] - a.at[1]) < 0.035;
  }
}

interface PageMeta {
  num: number;
  width: number;
  height: number;
}

function ThumbItem(p: { doc: pdfjs.PDFDocumentProxy; meta: PageMeta; current: boolean; onSelect: () => void }) {
  let cv!: HTMLCanvasElement;
  onMount(() => {
    let alive = true;
    p.doc.getPage(p.meta.num).then((page) => {
      if (!alive) return;
      const scale = 124 / p.meta.width;
      const vp = page.getViewport({ scale: scale * (window.devicePixelRatio || 1) });
      cv.width = Math.ceil(vp.width);
      cv.height = Math.ceil(vp.height);
      cv.style.width = `${Math.round(p.meta.width * scale)}px`;
      cv.style.height = `${Math.round(p.meta.height * scale)}px`;
      page.render({ canvasContext: cv.getContext("2d")!, canvas: cv, viewport: vp }).promise.catch(() => {});
    });
    onCleanup(() => {
      alive = false;
    });
  });

  return (
    <div class="thumb-item" classList={{ current: p.current }} onClick={p.onSelect}>
      <div class="thumb-box">
        <canvas ref={cv} class="thumb-cv" />
      </div>
      <span>{p.meta.num}</span>
    </div>
  );
}

function TextNote(p: {
  note: TextAnn;
  editing?: boolean;
  zoom: number;
  erasing: boolean;
  edit: (note: TextAnn) => void;
  finish: () => void;
  commit: (note: TextAnn) => void;
}) {
  let box!: HTMLDivElement;
  const [preview, setPreview] = createSignal<Pt>();
  const at = () => preview() ?? p.note.at;
  const remove = () => p.commit({ ...p.note, text: "" });

  const drag = (e: PointerEvent) => {
    if (e.button !== 0 || !e.isPrimary) return;
    if (p.erasing) return remove();
    if (p.editing && !(e.target as Element).closest(".note-grip")) return;
    e.preventDefault();
    const page = box.parentElement!.getBoundingClientRect();
    const rect = box.getBoundingClientRect();
    const start = p.note.at;
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== e.pointerId) return;
      const dx = ev.clientX - e.clientX;
      const dy = ev.clientY - e.clientY;
      if (!preview() && Math.hypot(dx, dy) < 3) return;
      setPreview([
        Math.max(0, Math.min(1 - rect.width / page.width, start[0] + dx / page.width)),
        Math.max(0, Math.min(1 - rect.height / page.height, start[1] + dy / page.height)),
      ]);
    };
    const end = (ev: PointerEvent) => {
      if (ev.pointerId !== e.pointerId) return;
      if (ev.type === "pointerup") move(ev);
      box.removeEventListener("pointermove", move);
      box.removeEventListener("pointerup", end);
      box.removeEventListener("pointercancel", end);
      box.removeEventListener("lostpointercapture", end);
      const pos = preview();
      setPreview(undefined);
      if (pos && ev.type === "pointerup") {
        const moved = { ...p.note, at: pos };
        if (p.editing) p.edit(moved);
        else p.commit(moved);
      }
    };
    box.setPointerCapture(e.pointerId);
    box.addEventListener("pointermove", move);
    box.addEventListener("pointerup", end);
    box.addEventListener("pointercancel", end);
    box.addEventListener("lostpointercapture", end);
  };

  return (
    <div
      ref={box}
      class="pdf-note"
      classList={{ editing: p.editing, moving: !!preview() }}
      style={{
        left: `${at()[0] * 100}%`,
        top: `${at()[1] * 100}%`,
        "max-width": `${(1 - at()[0]) * 100}%`,
        color: p.note.color,
        "font-size": `${p.note.size * p.zoom}px`,
      }}
      onPointerDown={drag}
      onDblClick={() => !p.editing && !p.erasing && p.edit(p.note)}
      onFocusOut={e => {
        if (p.editing && !box.contains(e.relatedTarget as Node | null)) p.finish();
      }}
    >
      <Show when={p.editing} fallback={<span title="Drag to move · Double-click to edit">{p.note.text}</span>}>
        <textarea
          rows={1}
          aria-label="Annotation text"
          placeholder="Add text…"
          ref={el => queueMicrotask(() => el.focus())}
          value={p.note.text}
          onInput={e => p.edit({ ...p.note, text: e.currentTarget.value })}
          onKeyDown={e => {
            if (e.isComposing) return;
            if (e.key === "Escape" || (e.key === "Enter" && e.ctrlKey)) {
              e.preventDefault();
              e.stopPropagation();
              p.finish();
            }
          }}
        />
        <div class="note-actions" classList={{ below: at()[1] < 0.1 }} onMouseDown={e => e.preventDefault()}>
          <span class="note-grip" title="Drag to move">
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="2.5">
              <path d="M6 3h.1M10 3h.1M6 8h.1M10 8h.1M6 13h.1M10 13h.1" />
            </svg>
          </span>
          <button title="Delete text" onClick={remove}>
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4">
              <path d="M2 4h12M6 4V2h4v2M4 4l.7 10h6.6L12 4M7 6v6M9 6v6" />
            </svg>
          </button>
          <button title="Done (Ctrl+Enter)" onClick={p.finish}>
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7">
              <path d="m2 8 4 4 8-8" />
            </svg>
          </button>
        </div>
      </Show>
    </div>
  );
}

function PageView(p: {
  doc: pdfjs.PDFDocumentProxy;
  meta: PageMeta;
  zoom: () => number;
  rotation: () => number;
  panel: () => PanelMode;
  drawTool: () => DrawTool;
  color: () => string;
  size: () => number;
  eraserRadius: () => number;
  anns: () => Ann[];
  addAnn: (a: Ann) => void;
  editing: () => TextAnn | null;
  edit: (note: TextAnn) => void;
  finish: () => void;
  commit: (note: TextAnn) => void;
  eraseAt: (page: number, pt: Pt, radius: number) => void;
}) {
  let wrap!: HTMLDivElement;
  let pdfCv!: HTMLCanvasElement;
  let textDiv!: HTMLDivElement;
  let hiCv!: HTMLCanvasElement;
  let drawCv!: HTMLCanvasElement;
  let hitDiv!: HTMLDivElement;
  const [visible, setVisible] = createSignal(p.meta.num <= 3);
  const [draft, setDraft] = createSignal<Ann | null>(null);
  const [overText, setOverText] = createSignal(false);

  const dims = () => {
    const rot = ((p.rotation() % 360) + 360) % 360;
    const swapped = rot === 90 || rot === 270;
    const bw = swapped ? p.meta.height : p.meta.width;
    const bh = swapped ? p.meta.width : p.meta.height;
    return { w: Math.round(bw * p.zoom()), h: Math.round(bh * p.zoom()) };
  };

  onMount(() => {
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) {
            setVisible(true);
          }
        }
      },
      { rootMargin: "500px 0px", threshold: [0.01, 0.4] },
    );
    io.observe(wrap);
    onCleanup(() => io.disconnect());
  });

  // Render PDF page + selectable TextLayer.
  let renderTask: pdfjs.RenderTask | null = null;
  let textLayerInstance: pdfjs.TextLayer | null = null;
  createEffect(() => {
    if (!visible()) return;
    const scale = p.zoom();
    const rot = p.rotation();
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    let cancelled = false;
    p.doc.getPage(p.meta.num).then(async (page) => {
      if (cancelled) return;
      renderTask?.cancel();
      textLayerInstance?.cancel();
      const totalRot = (((page.rotate + rot) % 360) + 360) % 360;
      const vpHi = page.getViewport({ scale: scale * dpr, rotation: totalRot });
      pdfCv.width = Math.ceil(vpHi.width);
      pdfCv.height = Math.ceil(vpHi.height);
      const ctx = pdfCv.getContext("2d")!;
      renderTask = page.render({ canvasContext: ctx, canvas: pdfCv, viewport: vpHi });
      renderTask.promise.catch(() => {});

      const vpCss = page.getViewport({ scale, rotation: totalRot });
      textDiv.innerHTML = "";
      textDiv.style.setProperty("--total-scale-factor", String(scale * page.userUnit));
      const tc = await page.getTextContent();
      if (cancelled) return;
      textLayerInstance = new pdfjs.TextLayer({
        textContentSource: tc,
        container: textDiv,
        viewport: vpCss,
      });
      textLayerInstance.render().catch(() => {});
    });
    onCleanup(() => {
      cancelled = true;
      renderTask?.cancel();
      textLayerInstance?.cancel();
    });
  });

  // Render highlights (both text-snapped bars and freehand strokes) + pen ink.
  createEffect(() => {
    const { w: cw, h: ch } = dims();
    const dpr = Math.min(window.devicePixelRatio || 1, 2.5);
    const list = [...p.anns(), ...(draft() ? [draft()!] : [])];

    for (const [cv, layer] of [[hiCv, "hi"], [drawCv, "draw"]] as const) {
      cv.width = Math.max(1, Math.round(cw * dpr));
      cv.height = Math.max(1, Math.round(ch * dpr));
      const ctx = cv.getContext("2d")!;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, cw, ch);
      ctx.lineCap = "round";
      ctx.lineJoin = "round";

      for (const a of list) {
        if (layer === "hi" && a.kind === "text-highlight") {
          ctx.save();
          ctx.globalAlpha = 0.58;
          ctx.fillStyle = a.color;
          for (const [rx, ry, rw, rh] of a.rects) {
            ctx.beginPath();
            ctx.roundRect(rx * cw - 1, ry * ch - 0.5, rw * cw + 2, rh * ch + 1, 2);
            ctx.fill();
          }
          ctx.restore();
        } else if (layer === "hi" && a.kind === "highlight") {
          ctx.save();
          ctx.globalAlpha = 0.52;
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          drawStrokePath(ctx, a.pts, cw, ch);
          ctx.restore();
        } else if (layer === "draw" && a.kind === "pen") {
          ctx.strokeStyle = a.color;
          ctx.lineWidth = a.size * p.zoom();
          drawStrokePath(ctx, a.pts, cw, ch);
        }
      }
    }
  });

  const relPt = (e: PointerEvent): Pt => {
    const r = wrap.getBoundingClientRect();
    return [
      Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)),
      Math.max(0, Math.min(1, (e.clientY - r.top) / r.height)),
    ];
  };

  const onHoverMove = (e: PointerEvent) => {
    if (p.panel() === "draw" && p.drawTool() === "highlight" && e.buttons === 0) {
      const hit = caretAtPoint(hitDiv, textDiv, e.clientX, e.clientY);
      setOverText(!!hit?.nearText);
    }
  };

  const onDown = (e: PointerEvent) => {
    const mode = p.panel();
    if (e.button !== 0 || mode === "none") return;
    const pt = relPt(e);

    if (mode === "text") {
      e.preventDefault();
      const { w, h } = dims();
      const at: Pt = [
        Math.min(pt[0], Math.max(0, 1 - 110 / w)),
        Math.min(pt[1], Math.max(0, 1 - p.size() * p.zoom() * 1.3 / h)),
      ];
      p.edit({ id: uid(), page: p.meta.num, kind: "text", color: p.color(), size: p.size(), at, text: "" });
      return;
    }

    const tool = p.drawTool();
    hitDiv.setPointerCapture(e.pointerId);

    if (tool === "eraser") {
      const tol = p.eraserRadius() / Math.max(dims().w, 400);
      p.eraseAt(p.meta.num, pt, tol);
      const mv = (ev: PointerEvent) => p.eraseAt(p.meta.num, relPt(ev), tol);
      const up = () => {
        hitDiv.removeEventListener("pointermove", mv);
        hitDiv.removeEventListener("pointerup", up);
        hitDiv.removeEventListener("pointercancel", up);
      };
      hitDiv.addEventListener("pointermove", mv);
      hitDiv.addEventListener("pointerup", up);
      hitDiv.addEventListener("pointercancel", up);
      return;
    }

    // Smart Highlighter: snap to PDF text if pointerdown starts on/near text; otherwise freehand draw!
    if (tool === "highlight") {
      const startCaret = caretAtPoint(hitDiv, textDiv, e.clientX, e.clientY);
      if (startCaret?.nearText) {
        const id = uid();
        const startR = startCaret.range;
        const startPt = { x: e.clientX, y: e.clientY };
        let dragged = false;

        const updateSelection = (cx: number, cy: number) => {
          const endCaret = caretAtPoint(hitDiv, textDiv, cx, cy);
          if (!endCaret) return;
          const r = document.createRange();
          const cmp = startR.compareBoundaryPoints(Range.START_TO_START, endCaret.range);
          if (cmp <= 0) {
            r.setStart(startR.startContainer, startR.startOffset);
            r.setEnd(endCaret.range.startContainer, endCaret.range.startOffset);
          } else {
            r.setStart(endCaret.range.startContainer, endCaret.range.startOffset);
            r.setEnd(startR.startContainer, startR.startOffset);
          }
          const boxes = rectsFromRange(r, wrap.getBoundingClientRect());
          if (boxes.length) {
            setDraft({ id, page: p.meta.num, kind: "text-highlight", color: p.color(), rects: boxes });
          }
        };

        const mv = (ev: PointerEvent) => {
          if (Math.hypot(ev.clientX - startPt.x, ev.clientY - startPt.y) > 4) dragged = true;
          if (dragged) updateSelection(ev.clientX, ev.clientY);
        };
        const up = () => {
          hitDiv.removeEventListener("pointermove", mv);
          hitDiv.removeEventListener("pointerup", up);
          hitDiv.removeEventListener("pointercancel", up);
          let d = draft() as TextHighlightAnn | null;
          if (!dragged) {
            // Single click on a word highlights that word cleanly.
            const wordBoxes = rectsFromRange(expandToWord(startR), wrap.getBoundingClientRect());
            if (wordBoxes.length) {
              d = { id, page: p.meta.num, kind: "text-highlight", color: p.color(), rects: wordBoxes };
            }
          }
          setDraft(null);
          if (d && d.rects.length) p.addAnn(d);
        };
        hitDiv.addEventListener("pointermove", mv);
        hitDiv.addEventListener("pointerup", up);
        hitDiv.addEventListener("pointercancel", up);
        return;
      }
    }

    // Freehand Pen (or Freehand Highlighter when no text is underneath).
    const id = uid();
    const cur: StrokeAnn = { id, page: p.meta.num, kind: tool, color: p.color(), size: p.size(), pts: [pt] };
    setDraft(cur);
    const mv = (ev: PointerEvent) => {
      const np = relPt(ev);
      const last = cur.pts[cur.pts.length - 1];
      if (Math.hypot(np[0] - last[0], np[1] - last[1]) > 0.0014) {
        cur.pts = [...cur.pts, np];
        setDraft({ ...cur });
      }
    };
    const up = () => {
      hitDiv.removeEventListener("pointermove", mv);
      hitDiv.removeEventListener("pointerup", up);
      hitDiv.removeEventListener("pointercancel", up);
      const d = draft();
      setDraft(null);
      if (d) p.addAnn(d);
    };
    hitDiv.addEventListener("pointermove", mv);
    hitDiv.addEventListener("pointerup", up);
    hitDiv.addEventListener("pointercancel", up);
  };

  const editingId = createMemo(() => {
    const note = p.editing();
    return note?.page === p.meta.num ? note.id : undefined;
  });
  const textNotes = createMemo(() => p.anns().filter((a): a is TextAnn => a.kind === "text" && a.id !== editingId()));
  const erasing = () => p.panel() === "draw" && p.drawTool() === "eraser";
  const interactive = () => p.panel() !== "none";
  const cursorClass = () => {
    if (p.panel() === "text") return "cursor-text";
    if (p.panel() !== "draw") return "";
    if (p.drawTool() === "eraser") return "cursor-eraser";
    if (p.drawTool() === "highlight" && overText()) return "cursor-text";
    return "cursor-pen";
  };

  return (
    <div ref={wrap} class="pdf-page" data-page={p.meta.num} style={{ width: `${dims().w}px`, height: `${dims().h}px` }}>
      <canvas ref={pdfCv} class="pdf-canvas" />
      <canvas ref={hiCv} class="pdf-ink-highlight" />
      <div ref={textDiv} class="textLayer" classList={{ noSelect: interactive() }} />
      <canvas ref={drawCv} class="pdf-ink-draw" />
      <div
        ref={hitDiv}
        class="pdf-hit"
        classList={{
          interactive: interactive(),
          "cursor-text": cursorClass() === "cursor-text",
          "cursor-pen": cursorClass() === "cursor-pen",
          "cursor-eraser": cursorClass() === "cursor-eraser",
        }}
        onPointerMove={onHoverMove}
        onPointerDown={onDown}
      />
      <For each={textNotes()}>
        {note => <TextNote note={note} zoom={p.zoom()} erasing={erasing()} edit={p.edit} finish={p.finish} commit={p.commit} />}
      </For>
      <Show when={editingId() ? p.editing() : null}>
        {note => <TextNote editing note={note()} zoom={p.zoom()} erasing={false} edit={p.edit} finish={p.finish} commit={p.commit} />}
      </Show>
    </div>
  );
}

// Wrap at the page edge in document units, independent of the current tab width.
function wrapNote(note: TextAnn, width: number) {
  const ctx = document.createElement("canvas").getContext("2d")!;
  ctx.font = `${note.size}px Arial, sans-serif`;
  const measure = (s: string) => ctx.measureText(s).width;
  const lines: string[] = [];
  for (const paragraph of note.text.split("\n")) {
    let line = "";
    for (const word of paragraph.match(/\S+|[^\S\n]+/gu) ?? []) {
      if (line && word.trim() && measure(line + word) > width) {
        lines.push(line);
        line = "";
      }
      if (word.trim() && measure(word) > width) {
        for (const char of word) {
          if (line && measure(line + char) > width) {
            lines.push(line);
            line = "";
          }
          line += char;
        }
      } else line += word;
    }
    lines.push(line);
  }
  return lines.join("\n");
}

async function rasterizeUnicodeText(text: string, color: string, fontSizePt: number): Promise<{ png: Uint8Array; w: number; h: number }> {
  const scale = 3;
  const lines = text.split("\n");
  const cv = document.createElement("canvas");
  const ctx = cv.getContext("2d")!;
  const px = fontSizePt * scale;
  const lh = px * 1.25;
  ctx.font = `${px}px Arial, sans-serif`;
  const maxW = Math.max(...lines.map((l) => ctx.measureText(l).width), px);
  cv.width = Math.ceil(maxW + px * 0.4);
  cv.height = Math.ceil(lines.length * lh + px * 0.3);
  ctx.font = `${px}px Arial, sans-serif`;
  ctx.fillStyle = color;
  ctx.textBaseline = "top";
  lines.forEach((l, i) => ctx.fillText(l, 0, i * lh));
  const blob: Blob = await new Promise((res) => cv.toBlob((b) => res(b!), "image/png"));
  return { png: new Uint8Array(await blob.arrayBuffer()), w: cv.width / scale, h: cv.height / scale };
}

async function exportPdfBytes(rawBytes: Uint8Array, doc: pdfjs.PDFDocumentProxy, anns: Ann[], extraRotation: number): Promise<Uint8Array> {
  const pdf = await PDFDocument.load(rawBytes, { ignoreEncryption: true });
  const pages = pdf.getPages();
  const font = await pdf.embedFont(StandardFonts.Helvetica);

  if (extraRotation % 360 !== 0) {
    for (const pg of pages) {
      pg.setRotation(degrees((pg.getRotation().angle + extraRotation) % 360));
    }
  }

  for (const a of anns) {
    const page = pages[a.page - 1];
    if (!page) continue;
    const { width, height } = page.getSize();
    const [cr, cg, cb] = hexToRgb01(a.color);
    const col = rgb(cr, cg, cb);

    if (a.kind === "text-highlight") {
      for (const [rx, ry, rw, rh] of a.rects) {
        page.drawRectangle({
          x: rx * width,
          y: (1 - ry - rh) * height,
          width: rw * width,
          height: rh * height,
          color: col,
          opacity: 0.48,
          blendMode: BlendMode.Multiply,
        });
      }
    } else if (a.kind === "pen" || a.kind === "highlight") {
      const isHi = a.kind === "highlight";
      const pts = a.pts.map(([px, py]) => [+(px * width).toFixed(2), +(py * height).toFixed(2)] as const);
      if (!pts.length) continue;
      let d = `M ${pts[0][0]} ${pts[0][1]}`;
      if (pts.length === 1) {
        d += ` L ${(pts[0][0] + 0.2).toFixed(2)} ${(pts[0][1] + 0.2).toFixed(2)}`;
      } else {
        for (let i = 1; i < pts.length - 1; i++) {
          const mx = +((pts[i][0] + pts[i + 1][0]) / 2).toFixed(2);
          const my = +((pts[i][1] + pts[i + 1][1]) / 2).toFixed(2);
          d += ` Q ${pts[i][0]} ${pts[i][1]} ${mx} ${my}`;
        }
        const last = pts[pts.length - 1];
        d += ` L ${last[0]} ${last[1]}`;
      }
      page.drawSvgPath(d, {
        x: 0,
        y: height,
        borderColor: col,
        borderWidth: a.size,
        borderOpacity: isHi ? 0.44 : 1,
        borderLineCap: LineCapStyle.Round,
        blendMode: isHi ? BlendMode.Multiply : BlendMode.Normal,
      });
    } else if (a.kind === "text" && a.text.trim()) {
      const source = await doc.getPage(a.page);
      const rotation = (source.rotate + extraRotation) % 360;
      const vp = source.getViewport({ scale: 1, rotation });
      const left = a.at[0] * vp.width;
      const top = a.at[1] * vp.height;
      const text = wrapNote(a, vp.width - left);
      const ascii = /^[\x09\x0a\x0d\x20-\x7e]*$/.test(text);
      if (ascii) {
        const [x, y] = vp.convertToPdfPoint(left, top + a.size);
        const size = a.size / source.userUnit;
        page.drawText(text, {
          x, y, size,
          rotate: degrees(rotation),
          font,
          color: col,
          lineHeight: size * 1.25,
        });
      } else {
        const { png, w, h } = await rasterizeUnicodeText(text, a.color, a.size);
        const img = await pdf.embedPng(png);
        const [x, y] = vp.convertToPdfPoint(left, top + h);
        page.drawImage(img, {
          x, y,
          rotate: degrees(rotation),
          width: w / source.userUnit,
          height: h / source.userUnit,
        });
      }
    }
  }
  return pdf.save();
}

/** Diagonal stroke-thickness glyph matching Chrome's 5 thickness buttons. */
function ThicknessIcon(p: { index: number }) {
  const widths = [1.4, 2.4, 3.8, 5.4, 7.2];
  const w = widths[p.index] ?? 3;
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none">
      <line x1="5" y1="15" x2="15" y2="5" stroke="currentColor" stroke-width={w} stroke-linecap="square" />
    </svg>
  );
}

function PdfApp() {
  const srcUrl = new URLSearchParams(location.search).get("src") || "";
  const fileName = (() => {
    try {
      const u = new URL(srcUrl);
      const last = decodeURIComponent(u.pathname.split("/").pop() || "");
      return last.toLowerCase().endsWith(".pdf") ? last : `${last || "document"}.pdf`;
    } catch {
      return "document.pdf";
    }
  })();

  let viewport!: HTMLDivElement;
  const [doc, setDoc] = createSignal<pdfjs.PDFDocumentProxy | null>(null);
  const [rawBytes, setRawBytes] = createSignal<Uint8Array | null>(null);
  const [pages, setPages] = createSignal<PageMeta[]>([]);
  const [error, setError] = createSignal<string | null>(null);

  const [thumbsOpen, setThumbsOpen] = createSignal(false);
  const [panel, setPanel] = createSignal<PanelMode>("none");
  const [drawTool, setDrawTool] = createSignal<DrawTool>("highlight");
  const [penColor, setPenColor] = createSignal("#d93025");
  const [hiColor, setHiColor] = createSignal("#81c995");
  const [textColor, setTextColor] = createSignal("#000000");
  const [penSizeIdx, setPenSizeIdx] = createSignal(1);
  const [hiSizeIdx, setHiSizeIdx] = createSignal(2);
  const [eraserSizeIdx, setEraserSizeIdx] = createSignal(2);
  const [textSizeIdx, setTextSizeIdx] = createSignal(1);

  const [zoom, setZoom] = createSignal(1.25);
  const [fitMode, setFitMode] = createSignal<"width" | "page" | "manual">("width");
  const [rotation, setRotation] = createSignal(0);
  const [curPage, setCurPage] = createSignal(1);
  const [moreOpen, setMoreOpen] = createSignal(false);

  const [history, setHistory] = createSignal<Ann[][]>([[]]);
  const [histIdx, setHistIdx] = createSignal(0);
  const [saved, setSaved] = createSignal({ annotations: history()[0], rotation: 0 });
  let pendingSave: { revision: string; annotations: Ann[]; rotation: number } | undefined;
  const [saving, setSaving] = createSignal(false);

  const anns = () => history()[histIdx()] ?? [];
  const [editing, setEditing] = createSignal<TextAnn | null>(null);
  const changed = (note: TextAnn) => {
    const old = anns().find(a => a.id === note.id);
    if (!old || old.kind !== "text") return !!note.text.trim();
    return old.text !== note.text || old.size !== note.size || old.color !== note.color || old.at !== note.at;
  };
  const dirty = createMemo(() => {
    const note = editing();
    return anns() !== saved().annotations || rotation() !== saved().rotation || (!!note && changed(note));
  });
  createEffect(() => webview?.postMessage({ mirage: "pdf-dirty", dirty: dirty() }));

  const pushAnns = (next: Ann[]) => {
    const base = history().slice(0, histIdx() + 1);
    base.push(next);
    setHistory(base);
    setHistIdx(base.length - 1);
  };

  // Keep the live textarea out of immutable history until the edit is complete.
  const commitText = (note: TextAnn) => {
    setEditing(null);
    if (!changed(note)) return;
    if (!note.text.trim()) pushAnns(anns().filter(a => a.id !== note.id));
    else if (anns().some(a => a.id === note.id)) pushAnns(anns().map(a => a.id === note.id ? note : a));
    else pushAnns([...anns(), note]);
  };
  const finishText = () => {
    const note = editing();
    if (note) commitText(note);
  };
  const editText = (note: TextAnn) => {
    if (editing()?.id !== note.id) {
      finishText();
      setPanel("text");
      setTextColor(note.color);
      setTextSizeIdx(TEXT_SIZES.indexOf(note.size));
    }
    setEditing(note);
  };

  const activeColor = () => {
    if (panel() === "text") return textColor();
    return drawTool() === "highlight" ? hiColor() : penColor();
  };
  const setActiveColor = (c: string) => {
    if (panel() === "text") {
      setTextColor(c);
      setEditing(note => note && { ...note, color: c });
    } else if (drawTool() === "highlight") setHiColor(c);
    else setPenColor(c);
  };
  const activeSize = () => {
    if (panel() === "text") return TEXT_SIZES[textSizeIdx()];
    return drawTool() === "highlight" ? HI_SIZES[hiSizeIdx()] : PEN_SIZES[penSizeIdx()];
  };
  const activeSizeIdx = () => {
    if (drawTool() === "highlight") return hiSizeIdx();
    if (drawTool() === "eraser") return eraserSizeIdx();
    return penSizeIdx();
  };
  const setActiveSizeIdx = (i: number) => {
    if (drawTool() === "highlight") setHiSizeIdx(i);
    else if (drawTool() === "eraser") setEraserSizeIdx(i);
    else setPenSizeIdx(i);
  };

  const undo = () => histIdx() > 0 && setHistIdx(histIdx() - 1);
  const redo = () => histIdx() + 1 < history().length && setHistIdx(histIdx() + 1);

  /** If the user selected PDF text in normal mode and clicks Draw, highlight that selection immediately. */
  const applyPendingSelectionHighlight = (): boolean => {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return false;
    const r = sel.getRangeAt(0);
    const startPage = (r.startContainer instanceof Element ? r.startContainer : r.startContainer.parentElement)?.closest<HTMLElement>(".pdf-page");
    if (!startPage) return false;
    const pageNum = Number(startPage.dataset.page);
    const boxes = rectsFromRange(r, startPage.getBoundingClientRect());
    if (!boxes.length || !pageNum) return false;
    pushAnns([...anns(), { id: uid(), page: pageNum, kind: "text-highlight", color: hiColor(), rects: boxes }]);
    sel.removeAllRanges();
    return true;
  };

  const toggleDrawPanel = () => {
    if (panel() === "draw") {
      setPanel("none");
    } else {
      applyPendingSelectionHighlight();
      setPanel("draw");
    }
  };

  const refit = () => {
    const p0 = pages()[curPage() - 1] ?? pages()[0];
    if (!p0 || fitMode() === "manual" || !viewport.clientWidth || !viewport.clientHeight) return;
    const swapped = rotation() % 180 !== 0;
    const pw = swapped ? p0.height : p0.width;
    const ph = swapped ? p0.width : p0.height;
    const width = (viewport.clientWidth - 40) / pw;
    const scale = fitMode() === "page" ? Math.min(width, (viewport.clientHeight - 36) / ph) : width;
    const next = Math.max(0.05, Math.min(2.2, Math.floor(scale * 100) / 100));
    if (next === zoom()) return;
    const page = viewport.querySelector<HTMLElement>(`[data-page="${p0.num}"]`);
    const top = viewport.getBoundingClientRect().top;
    const before = page?.getBoundingClientRect();
    setZoom(next);
    if (page && before?.height && viewport.scrollTop > 0) {
      const after = page.getBoundingClientRect();
      viewport.scrollTop += after.top - top + (top - before.top) * after.height / before.height;
    }
  };

  const toggleFit = (widthOnly = false) => {
    setFitMode(!widthOnly && fitMode() === "width" ? "page" : "width");
    refit();
  };

  const zoomBy = (delta: number) => {
    setFitMode("manual");
    setZoom(z => Math.max(0.05, Math.min(4, Math.round((z + delta) * 100) / 100)));
  };

  const save = async (mode: "save" | "save-as") => {
    const bytes = rawBytes();
    const source = doc();
    if (!bytes || saving()) return;
    finishText();
    setSaving(true);
    try {
      const snapshot = { annotations: anns(), rotation: rotation(), revision: crypto.randomUUID() };
      const out = source ? await exportPdfBytes(bytes, source, snapshot.annotations, snapshot.rotation) : bytes;
      if (webview) {
        pendingSave = snapshot;
        webview.postMessage({
          mirage: "pdf-save",
          revision: snapshot.revision,
          mode,
          src: srcUrl,
          name: mode === "save" ? fileName : fileName.replace(/\.pdf$/i, "-annotated.pdf"),
          base64: bytesToBase64(out),
        });
      } else {
        const blob = new Blob([out as BlobPart], { type: "application/pdf" });
        const a = document.createElement("a");
        a.href = URL.createObjectURL(blob);
        a.download = fileName;
        a.click();
        setSaved(snapshot);
      }
    } finally {
      setSaving(false);
    }
  };

  onMount(async () => {
    document.title = fileName;
    let resizeTimer: number;
    const observer = new ResizeObserver(() => {
      clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(refit, 80);
    });
    observer.observe(viewport);
    let reading: ReturnType<typeof trackPosition> | undefined;
    let disposed = false;
    const onMessage = (e: { data: unknown }) => {
      const d = e.data as { saved?: boolean; revision?: string; fitWidth?: boolean; mirage?: string; position?: { page: number; offset: number } } | null;
      if (d?.mirage === "pdf-resume" && d.position) reading?.resume(d.position);
      if (d?.fitWidth) toggleFit(true);
      if (d?.saved && pendingSave && d.revision === pendingSave.revision) {
        setSaved(pendingSave);
        pendingSave = undefined;
      }
    };
    webview?.addEventListener("message", onMessage);

    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as HTMLElement;
      if (moreOpen() && !target.closest(".tb-right")) setMoreOpen(false);
      if (editing() && !target.closest(".pdf-note.editing, .side-panel")) finishText();
    };
    window.addEventListener("pointerdown", onPointerDown, true);

    const onKey = (e: KeyboardEvent) => {
      const tag = (document.activeElement as HTMLElement | null)?.tagName;
      const typing = tag === "TEXTAREA" || tag === "INPUT";
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void save(e.shiftKey ? "save-as" : "save");
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") {
        e.preventDefault();
        window.print();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z" && !typing) {
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "y" && !typing) {
        e.preventDefault();
        redo();
        return;
      }
      if (e.key === "Escape" && !typing && panel() !== "none") {
        setPanel("none");
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      disposed = true;
      observer.disconnect();
      clearTimeout(resizeTimer);
      reading?.dispose();
      webview?.removeEventListener("message", onMessage);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPointerDown, true);
    });

    if (!srcUrl) {
      setError("Open a PDF file to view or annotate.");
      return;
    }
    try {
      const fetchUrl = webview ? `/__doc?src=${encodeURIComponent(srcUrl)}` : srcUrl;
      const resp = await fetch(fetchUrl);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const buf = new Uint8Array(await resp.arrayBuffer());
      setRawBytes(buf.slice());
      const loaded = await pdfjs.getDocument({ data: buf }).promise;
      const metas: PageMeta[] = [];
      for (let i = 1; i <= loaded.numPages; i++) {
        const pg = await loaded.getPage(i);
        const vp = pg.getViewport({ scale: 1 });
        metas.push({ num: i, width: vp.width, height: vp.height });
      }
      setPages(metas);
      refit();
      setDoc(loaded);
      if (!disposed) reading = trackPosition(viewport, srcUrl, setCurPage, (message) => webview?.postMessage(message));
    } catch (err) {
      setError(`Couldn't load PDF: ${(err as Error).message}`);
    }
  });

  const jumpToPage = (num: number) => {
    const n = Math.max(1, Math.min(pages().length || 1, num));
    setCurPage(n);
    const behavior = window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth";
    viewport?.querySelector<HTMLElement>(`[data-page="${n}"]`)?.scrollIntoView({ behavior, block: "start" });
  };

  const swatches = () => (panel() === "draw" && drawTool() === "highlight" ? HI_COLORS : PEN_COLORS);

  return (
    <div class="pdf-shell">
      <header class="pdf-topbar">
        <div class="tb-left">
          <button
            class="ibtn"
            classList={{ active: thumbsOpen() }}
            title="Page thumbnails"
            onClick={() => setThumbsOpen(!thumbsOpen())}
          >
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 6h18M3 12h18M3 18h18" /></svg>
          </button>
          <span class="tb-title" title={fileName}>{fileName}</span>
        </div>

        <Show when={pages().length > 0}>
          <div class="page-counter">
            <input
              class="dark-box page-in"
              value={curPage()}
              aria-label="Page number"
              onChange={(e) => jumpToPage(Number(e.currentTarget.value) || 1)}
            />
            <span>/ {pages().length}</span>
          </div>

          <div class="tb-center">
            <button class="ibtn" title="Zoom out" onClick={() => zoomBy(-0.15)}>
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14" /></svg>
            </button>
            <span class="dark-box zoom-readout">{Math.round(zoom() * 100)}%</span>
            <button class="ibtn" title="Zoom in" onClick={() => zoomBy(0.15)}>
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 5v14M5 12h14" /></svg>
            </button>

            <div class="tb-sep" />

            <button class="ibtn" title={fitMode() === "width" ? "Fit to page" : "Fit to width"} onClick={() => toggleFit()}>
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="4" y="3" width="16" height="18" rx="2" /><path d="M8 10h8M8 14h8" /></svg>
            </button>
            <button class="ibtn" title="Rotate counterclockwise" onClick={() => { setRotation((r) => (r + 270) % 360); refit(); }}>
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M3 12a9 9 0 1 0 3-6.7L3 8" /><path d="M3 3v5h5" /></svg>
            </button>

            <div class="tb-sep" />

            <button
              class="ibtn"
              classList={{ active: panel() === "text" }}
              title="Add text"
              onClick={() => setPanel(panel() === "text" ? "none" : "text")}
            >
              <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 6h10M9 6v12M14 11h6M17 11v7" /></svg>
            </button>
            <button
              class="ibtn"
              classList={{ active: panel() === "draw" }}
              title="Annotate (Pen & Highlighter)"
              onClick={toggleDrawPanel}
            >
              <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M4 17c2.5-3.5 5-5 6.5-2.5S13 19 16 14s3.5-8 4-9" /></svg>
            </button>

            <Show when={panel() !== "none" || history().length > 1}>
              <div class="tb-sep" />
              <button class="ibtn" title="Undo (Ctrl+Z)" disabled={histIdx() === 0} onClick={undo}>
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M9 14 4 9l5-5" /><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11" /></svg>
              </button>
              <button class="ibtn" title="Redo (Ctrl+Y)" disabled={histIdx() + 1 >= history().length} onClick={redo}>
                <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="m15 14 5-5-5-5" /><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13" /></svg>
              </button>
            </Show>
          </div>
        </Show>

        <div class="tb-right">
          <button
            class="ibtn"
            title={dirty() ? "Save PDF with annotations (Ctrl+S)" : "Save / Download PDF (Ctrl+S)"}
            disabled={!rawBytes() || saving()}
            onClick={() => void save("save")}
          >
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 3v12m0 0-4-4m4 4 4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" /></svg>
            <Show when={dirty()}><span class="save-dot" /></Show>
          </button>
          <button class="ibtn" title="Print (Ctrl+P)" disabled={!doc()} onClick={() => window.print()}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M6 9V3h12v6M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2" /><rect x="6" y="14" width="12" height="7" /></svg>
          </button>
          <button class="ibtn" title="More actions" onClick={() => setMoreOpen(!moreOpen())}>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="5" r="1.8" /><circle cx="12" cy="12" r="1.8" /><circle cx="12" cy="19" r="1.8" /></svg>
          </button>

          <Show when={moreOpen()}>
            <div class="more-menu">
              <button class="more-item" onClick={() => { setMoreOpen(false); webview?.postMessage({ mirage: "open-pdf" }); }}>
                <span>Open PDF…</span>
                <span class="more-hint">Ctrl+O</span>
              </button>
              <button class="more-item" disabled={!rawBytes() || saving()} onClick={() => { setMoreOpen(false); void save("save-as"); }}>
                <span>Save as…</span>
              </button>
              <Show when={anns().length > 0}>
                <button class="more-item" onClick={() => { setMoreOpen(false); pushAnns([]); }}>
                  <span>Clear all annotations</span>
                </button>
              </Show>
            </div>
          </Show>
        </div>
      </header>

      <div class="pdf-body">
        <Show when={thumbsOpen() && doc()}>
          {(d) => (
            <aside class="thumb-sidebar">
              <For each={pages()}>
                {(meta) => (
                  <ThumbItem doc={d()} meta={meta} current={curPage() === meta.num} onSelect={() => jumpToPage(meta.num)} />
                )}
              </For>
            </aside>
          )}
        </Show>

        <div
          ref={viewport}
          class="pdf-viewport"
          onWheel={(e) => {
            if (e.ctrlKey) {
              e.preventDefault();
              zoomBy(-Math.sign(e.deltaY) * 0.12);
            }
          }}
        >
          <Show
            when={doc()}
            fallback={
              <div class="pdf-status">
                <p>{error() ?? "Loading PDF…"}</p>
                <Show when={error()}>
                  <button class="status-btn" onClick={() => webview?.postMessage({ mirage: "open-pdf" })}>
                    Open PDF file…
                  </button>
                </Show>
              </div>
            }
          >
            {(d) => (
              <For each={pages()}>
                {(meta) => (
                  <PageView
                    doc={d()}
                    meta={meta}
                    zoom={zoom}
                    rotation={rotation}
                    panel={panel}
                    drawTool={drawTool}
                    color={activeColor}
                    size={activeSize}
                    eraserRadius={() => ERASER_SIZES[eraserSizeIdx()]}
                    anns={() => anns().filter((a) => a.page === meta.num)}
                    addAnn={(a) => pushAnns([...anns(), a])}
                    editing={editing}
                    edit={editText}
                    finish={finishText}
                    commit={commitText}
                    eraseAt={(pg, pt, tol) => {
                      const next = anns().filter((a) => a.page !== pg || !hitAnn(a, pt, tol));
                      if (next.length !== anns().length) pushAnns(next);
                    }}
                  />
                )}
              </For>
            )}
          </Show>
        </div>

        <Show when={panel() !== "none"}>
          <aside class="side-panel" aria-label={panel() === "text" ? "Text tools" : "Drawing tools"}
            onMouseDown={e => { if (editing()) e.preventDefault(); }}>
            <Show
              when={panel() === "draw"}
              fallback={
                <>
                  <div class="panel-section">
                    <p class="panel-label">Text size</p>
                    <div class="text-size-row">
                      <For each={TEXT_SIZES}>
                        {(sz, idx) => (
                          <button class="text-size-pill" classList={{ active: textSizeIdx() === idx() }} onClick={() => {
                            setTextSizeIdx(idx());
                            setEditing(note => note && { ...note, size: sz });
                          }}>
                            {sz}
                          </button>
                        )}
                      </For>
                    </div>
                  </div>
                  <div class="panel-divider" />
                  <div class="panel-section">
                    <p class="panel-label">Color</p>
                    <div class="color-grid">
                      <For each={PEN_COLORS}>
                        {(c) => (
                          <button
                            class="swatch-dot"
                            classList={{ active: activeColor().toLowerCase() === c }}
                            style={{ background: c }}
                            title={c}
                            onClick={() => setActiveColor(c)}
                          />
                        )}
                      </For>
                    </div>
                  </div>
                  <p class="text-tip">Click the page to add text. Drag a note to move it, or double-click to edit.</p>
                </>
              }
            >
              <div class="draw-tools-row">
                <button
                  class="draw-tool-btn"
                  classList={{ active: drawTool() === "pen" }}
                  title="Pen"
                  onClick={() => setDrawTool("pen")}
                >
                  <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M17 3a2.8 2.8 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z" /></svg>
                </button>
                <button
                  class="draw-tool-btn"
                  classList={{ active: drawTool() === "highlight" }}
                  title="Highlighter (highlights text, or draws on blank areas)"
                  onClick={() => setDrawTool("highlight")}
                >
                  <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="m9 11-6 6v3h9l3-3" /><path d="m22 12-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4" /></svg>
                </button>
                <button
                  class="draw-tool-btn"
                  classList={{ active: drawTool() === "eraser" }}
                  title="Eraser"
                  onClick={() => setDrawTool("eraser")}
                >
                  <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21" /><path d="M22 21H7" /><path d="m5 11 9 9" /></svg>
                </button>
              </div>

              <div class="panel-divider" />

              <div class="panel-section">
                <p class="panel-label">Size</p>
                <div class="size-row">
                  <For each={[0, 1, 2, 3, 4]}>
                    {(i) => (
                      <button
                        class="size-btn"
                        classList={{ active: activeSizeIdx() === i }}
                        title={`Size ${i + 1}`}
                        onClick={() => setActiveSizeIdx(i)}
                      >
                        <ThicknessIcon index={i} />
                      </button>
                    )}
                  </For>
                </div>
              </div>

              <Show when={drawTool() !== "eraser"}>
                <div class="panel-section">
                  <p class="panel-label">Color</p>
                  <div class="color-grid">
                    <For each={swatches()}>
                      {(c) => (
                        <button
                          class="swatch-dot"
                          classList={{ active: activeColor().toLowerCase() === c }}
                          style={{ background: c }}
                          title={c}
                          onClick={() => setActiveColor(c)}
                        />
                      )}
                    </For>
                  </div>
                </div>
              </Show>
            </Show>
          </aside>
        </Show>
      </div>
    </div>
  );
}

render(() => <PdfApp />, document.getElementById("root")!);
