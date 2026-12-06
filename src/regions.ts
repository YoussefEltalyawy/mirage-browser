// Tells the host which parts of the window behave natively: [data-drag] elements become the
// window caption (drag, snap, double-click to maximize), [data-max] the maximize button (snap
// layouts), [data-overlay] elements receive input even where they cover the page, and while
// `modal` is set (command bar, dialogs) the UI gets all input.
import { createEffect } from "solid-js";
import { send } from "./ipc";

type Rect = [number, number, number, number];
const rect = (el: Element): Rect => {
  const r = el.getBoundingClientRect();
  return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)];
};

let last = "";
let scheduled = false;
let modal = () => false;

function report() {
  scheduled = false;
  const visible = (el: Element) => (el as HTMLElement).offsetParent !== null || getComputedStyle(el).position === "fixed";
  const sidebarEl = document.querySelector(".sidebar-wrap");
  const active = document.activeElement;
  const focusedInSidebar = !!active && active !== document.body && (active.tagName === "INPUT" || active.tagName === "TEXTAREA") && !!sidebarEl?.contains(active);
  const msg = {
    kind: "regions",
    drag: [...document.querySelectorAll("[data-drag]")].filter(visible).map(rect),
    max: (() => {
      const el = document.querySelector("[data-max]");
      return el && visible(el) ? rect(el) : null;
    })(),
    overlays: [...document.querySelectorAll("[data-overlay]")].filter(visible).map(rect).filter((r) => r[2] > 0 && r[3] > 0),
    modal: modal(),
    keepPeek: !!document.querySelector(".menu") || focusedInSidebar,
    toast: !!document.querySelector(".toast"),
  };
  const json = JSON.stringify(msg);
  if (json !== last) {
    last = json;
    send(msg);
  }
}

export function scheduleRegions() {
  if (!scheduled) {
    scheduled = true;
    setTimeout(report, 0);
    requestAnimationFrame(() => {
      if (!scheduled) report();
    });
  }
}

export function trackRegions(isModal: () => boolean) {
  modal = isModal;
  createEffect(() => {
    isModal();
    scheduleRegions();
  });
  new MutationObserver(scheduleRegions).observe(document.body, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ["class", "style", "data-overlay", "data-drag"],
  });
  addEventListener("resize", scheduleRegions);
  document.addEventListener("focusin", scheduleRegions);
  document.addEventListener("focusout", scheduleRegions);
  document.addEventListener("transitionend", scheduleRegions, true);
  document.addEventListener("animationend", scheduleRegions, true);
}
