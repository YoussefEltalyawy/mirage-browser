// Small motion helpers. Everything animates transform/opacity only (compositor-friendly) and
// respects the system "reduce motion" preference.

export const reduced = () => document.documentElement.classList.contains("reduce-motion") || matchMedia("(prefers-reduced-motion: reduce)").matches;
export const EASE = "cubic-bezier(.2,.8,.2,1)";

type Snapshot = Map<string, number>;

/**
 * FLIP for lists: call `measure()` before the DOM changes and `play()` after. Elements are
 * matched by their `data-flip` key; moved ones glide to their new place, new ones fade in.
 */
export function flipper(root: () => HTMLElement | undefined) {
  let before: Snapshot | null = null;
  const items = () => [...(root()?.querySelectorAll<HTMLElement>("[data-flip]") ?? [])];
  return {
    measure() {
      before = new Map(items().map((el) => [el.dataset.flip!, el.getBoundingClientRect().top]));
    },
    play(opts: { enter?: boolean } = {}) {
      const prev = before;
      before = null;
      if (!prev || reduced()) return;
      for (const el of items()) {
        if (el.classList.contains("lifted")) continue;
        const old = prev.get(el.dataset.flip!);
        const now = el.getBoundingClientRect().top;
        if (old === undefined) {
          if (opts.enter !== false && el.dataset.flip!.startsWith("t")) {
            el.animate([{ opacity: 0, transform: "translateX(-6px)" }, { opacity: 1, transform: "none" }], { duration: 180, easing: EASE });
          }
        } else if (Math.abs(old - now) > 0.5) {
          el.animate([{ transform: `translateY(${old - now}px)` }, { transform: "none" }], { duration: 200, easing: EASE });
        }
      }
    },
  };
}

/** Collapses an element (row close) before it is removed. */
export function collapse(el: HTMLElement, done: () => void) {
  if (reduced()) return done();
  const h = el.getBoundingClientRect().height;
  el.style.pointerEvents = "none";
  const anim = el.animate(
    [
      { height: `${h}px`, opacity: 1, transform: "none" },
      { height: "0px", opacity: 0, transform: "translateX(-10px)", marginTop: "-1px" },
    ],
    { duration: 150, easing: EASE, fill: "forwards" },
  );
  anim.onfinish = done;
}
