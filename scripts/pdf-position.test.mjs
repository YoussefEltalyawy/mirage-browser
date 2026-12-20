import assert from "node:assert/strict";
import test from "node:test";
import { trackPosition } from "../src/pdf/position.ts";

function reader(t, src = "file:///C:/notes.pdf") {
  globalThis.window = Object.assign(new EventTarget(), { setTimeout, clearTimeout });
  const viewport = Object.assign(new EventTarget(), {
    scrollTop: 0,
    clientHeight: 300,
    getBoundingClientRect: () => ({ top: 40 }),
    querySelectorAll: () => [[18, 600], [632, 800], [1446, 600]].map(([start, height]) => ({
      getBoundingClientRect() {
        const top = start + 40 - viewport.scrollTop;
        return { top, bottom: top + height, height };
      },
    })),
  });
  const messages = [];
  const pages = [];
  const tracking = trackPosition(viewport, src, (page) => pages.push(page), (msg) => messages.push(msg));
  t.after(() => {
    tracking.dispose();
    delete globalThis.window;
  });
  return { viewport, messages, pages, ...tracking };
}

test("resume uses the current page size and does not write back on its own", (t) => {
  const { resume, viewport, messages, pages } = reader(t);
  resume({ page: 2, offset: 0.5 });
  assert.equal(viewport.scrollTop, 1032);
  assert.deepEqual(pages, [2]);
  viewport.dispatchEvent(new Event("scroll"));
  viewport.dispatchEvent(new Event("scrollend"));
  assert.deepEqual(messages, [{ mirage: "pdf-resume" }]);
});

test("scrolling takes priority over a late reply and flushes the latest position", (t) => {
  const { resume, viewport, messages } = reader(t);
  viewport.scrollTop = 632;
  viewport.dispatchEvent(new Event("scroll"));
  viewport.scrollTop = 832;
  viewport.dispatchEvent(new Event("scroll"));
  resume({ page: 1, offset: 0 });
  assert.equal(viewport.scrollTop, 832);
  window.dispatchEvent(new Event("pagehide"));
  assert.deepEqual(messages, [
    { mirage: "pdf-resume" },
    { mirage: "pdf-position", position: { page: 2, offset: 0.25 } },
  ]);
});

test("explicit page links take precedence and stale positions are ignored", (t) => {
  const { viewport, messages, resume } = reader(t, "https://example.org/notes.pdf#page=3");
  assert.deepEqual(messages, []);
  resume({ page: 10, offset: 0 });
  resume({ page: 1, offset: -0.5 });
  assert.equal(viewport.scrollTop, 1446);
});
