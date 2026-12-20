import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import { on } from "../ipc";
import { activeSplit, activeTab, currentSpace } from "../store";
import { showToast } from "../toast";
import { Button, IconButton } from "./ui";
import { IconClose, IconTrash } from "./icons";

const [drawing, setDrawing] = createSignal<{ tab: number; url: string }>();
const drawingExtensions = new Set([
  "jfiihjeimjpkpoaekpdpllpaeichkiod", // Page Marker
  "ngmfehckdahhmlbabjemcepfhgnoddlo", "ihkigomgicpodhicdmpmkoddggecjnii", // Draw on Page
]);

export function startDrawing() {
  const tab = activeTab();
  if (!tab || tab.url.startsWith("mirage://")) return showToast("Open a web page to draw.");
  setDrawing({ tab: tab.id, url: tab.url });
}

export default function PageInk() {
  onCleanup(on("actionUnavailable", ({ tab, id }) => {
    if (tab !== activeTab()?.id || currentSpace()?.private) return;
    if (drawingExtensions.has(id)) {
      startDrawing();
      showToast("WebView2 couldn’t run the extension. Using Mirage’s temporary drawing tool.", 4200);
    } else {
      showToast("WebView2 couldn’t run this extension’s toolbar action.", 4200);
    }
  }));
  createEffect(() => {
    const target = drawing();
    if (target && (target.tab !== activeTab()?.id || target.url !== activeTab()?.url || activeTab()?.loading)) {
      setDrawing(undefined);
    }
  });
  return <Show when={drawing()} keyed>{(_target) => <InkCanvas />}</Show>;
}

function InkCanvas() {
  let svg!: SVGSVGElement;
  let stroke: SVGPathElement | undefined;
  let pointer: number | undefined;
  const [color, setColor] = createSignal("#f43f5e");
  const [count, setCount] = createSignal(0);
  const close = () => setDrawing(undefined);
  const undo = () => {
    svg.lastElementChild?.remove();
    setCount(svg.childElementCount);
  };
  const point = (e: PointerEvent) => {
    const r = svg.getBoundingClientRect();
    return `${Math.round(e.clientX - r.left)} ${Math.round(e.clientY - r.top)}`;
  };
  const begin = (e: PointerEvent) => {
    if (pointer != null || e.button !== 0) return;
    pointer = e.pointerId;
    svg.setPointerCapture(pointer);
    stroke = document.createElementNS("http://www.w3.org/2000/svg", "path");
    stroke.setAttribute("stroke", color());
    stroke.setAttribute("d", `M${point(e)}l0 .1`);
    svg.append(stroke);
    setCount(svg.childElementCount);
  };
  const move = (e: PointerEvent) => {
    if (stroke && e.pointerId === pointer) stroke.setAttribute("d", `${stroke.getAttribute("d")}L${point(e)}`);
  };
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") close();
    else if (e.ctrlKey && e.key.toLowerCase() === "z") undo();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  onMount(() => {
    svg.focus();
    window.addEventListener("keydown", key, true);
    onCleanup(() => window.removeEventListener("keydown", key, true));
  });
  const bounds = () => {
    const split = activeSplit();
    if (!split) return {};
    const left = `calc((100% - 8px) * ${split.ratio})`;
    return activeTab()?.id === split.left ? { width: left } : { left: `calc(${left} + 8px)` };
  };
  return (
    <div class="page-ink" data-overlay style={bounds()}>
      <svg ref={svg} tabindex="0" aria-label="Draw on this page" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-width="4"
        onPointerDown={begin} onPointerMove={move} onLostPointerCapture={() => { pointer = undefined; stroke = undefined; }} />
      <div class="ink-tools" role="group" aria-label="Temporary drawing tools">
        <span>Mirage · Temporary</span>
        <input type="color" aria-label="Ink color" value={color()} onInput={(e) => setColor(e.currentTarget.value)} />
        <Button disabled={!count()} onClick={undo}>Undo</Button>
        <IconButton title="Clear drawing" disabled={!count()} onClick={() => { svg.replaceChildren(); setCount(0); }}><IconTrash /></IconButton>
        <IconButton title="Discard drawing and close (Esc)" onClick={close}><IconClose /></IconButton>
      </div>
    </div>
  );
}
