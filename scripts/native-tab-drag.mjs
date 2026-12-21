// Windows interactive desktop: npm run build && cargo build -p mirage && node scripts/native-tab-drag.mjs
// Keep the desktop free while running. CDP sets up fixtures and observes chrome,
// but every drag and click goes through Win32 and Mirage's WebView2 input router.
import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";
import { chromium } from "playwright-core";

const execute = promisify(execFile);
const root = join(import.meta.dirname, "..");

async function listen(server) {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return `http://127.0.0.1:${server.address().port}`;
}

async function waitForChrome(child, endpoint) {
  for (let i = 0; i < 120; i++) {
    assert.equal(child.exitCode, null, "Mirage exited before chrome loaded");
    const targets = await fetch(endpoint + "/json/list", { signal: AbortSignal.timeout(1000) })
      .then((res) => res.json()).catch(() => []);
    if (targets.some((page) => page.url.startsWith("https://mirage.ui/"))) return;
    await delay(250);
  }
  throw new Error("Embedded chrome unavailable. Check the debug build and WebView2 runtime.");
}

async function run(ui, pid, origin) {
  ui.setDefaultTimeout(5000);
  await ui.locator(".sidebar").waitFor();
  await ui.evaluate(() => {
    chrome.webview.addEventListener("message", ({ data }) => {
      if (data.kind === "state") window.snapshot = data.state;
    });
  });
  const setup = (action) => ui.evaluate((action) => chrome.webview.postMessage({ kind: "action", action }), action);
  const state = () => ui.evaluate(() => window.snapshot);
  const tab = (id) => `[data-tab-id="${id}"]`;
  const point = (selector, x = 0.5, y = 0.5) => ui.locator(selector).evaluate((el, [x, y]) => {
    const r = el.getBoundingClientRect();
    return [Math.round((r.left + r.width * x) * devicePixelRatio), Math.round((r.top + r.height * y) * devicePixelRatio)];
  }, [x, y]);
  function input(kind, coords, ...flags) {
    return execute("powershell.exe", [
      "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(root, "scripts/input.ps1"),
      "-ProcId", String(pid), kind, coords.join(","), ...flags,
    ], { windowsHide: true, timeout: 15000 });
  }
  async function drag(id, to, expected) {
    const from = await point(tab(id));
    // WebView2 can coalesce the final move with pointerup on a busy desktop.
    // Hold the mouse until the actual destination preview is rendered.
    const motion = input("-Drag", [...from, ...to], "-WaitForDrop");
    const { child } = motion;
    try {
      await Promise.race([once(child.stdout, "data"), motion]);
      const preview = expected === "insertion" ? ".drop-line"
        : expected.startsWith("Split ") ? ".tab-drop-pane" : ".tab-drop-space";
      await ui.locator(preview).waitFor();
      assert.equal(await ui.locator(preview).textContent() || "insertion", expected);
      if (expected === "insertion") {
        const scrollbar = await ui.locator(".tabs").evaluate((list) => {
          const style = getComputedStyle(list);
          return ["auto", "scroll"].includes(style.overflowY) && list.scrollHeight > list.clientHeight;
        });
        assert.equal(scrollbar, false, "dragging two tabs must not create a scrollbar");
      }
    } finally {
      child.stdin.end("drop\n");
      await motion;
    }
    await ui.locator(".lifted").waitFor({ state: "detached" });
  }
  async function undo() {
    const button = ".tab-drop-undo button:first-of-type";
    assert.equal(await ui.locator(button).innerText(), "Undo");
    await input("-Click", await point(button));
    await ui.waitForFunction(() => !window.snapshot.tabUndo && !document.querySelector(".tab-drop-undo"));
  }

  await setup({ type: "newSpace", name: "Drag source" });
  await ui.waitForFunction(() => window.snapshot?.spaces.length === 2);
  const { currentSpace: source, spaces } = await state();
  const destination = spaces.find((space) => space.id !== source);
  for (const name of ["one", "two"]) {
    await setup({ type: "newTab", url: origin + "/" + name });
    await ui.waitForFunction((name) => window.snapshot.tabs.some((t) => t.url.endsWith("/" + name)), name);
  }
  await ui.locator(".content.live").waitFor();
  await ui.waitForFunction(() => {
    const titles = document.querySelectorAll('[data-section="today"] .tab-title');
    return titles.length === 2 && [...titles].every((t) => t.textContent === "Native drag fixture");
  });
  const rows = () => ui.locator('[data-section="today"] [data-tab-id]')
    .evaluateAll((els) => els.map((el) => Number(el.dataset.tabId)));
  const original = await rows();
  assert.equal(original.length, 2);
  const active = (await state()).spaces.find((s) => s.id === source).active;
  const other = original.find((id) => id !== active);
  // Dropping after the last row used to make the preview itself scrollable.
  for (const [from, to, fraction] of [[0, 1, 0.85], [1, 0, 0.2]]) {
    await drag(original[from], await point(tab(original[to]), 0.5, fraction), "insertion");
    await ui.locator(".tab-drop-undo").waitFor();
    assert.deepEqual(await rows(), [...original].reverse());
    await undo();
    assert.deepEqual(await rows(), original);
  }
  console.log("PASS reorder in both directions without a scrollbar and Undo over a live page");

  async function moveAndUndo(id, remaining) {
    const dot = await point(`[data-space-id="${destination.id}"]`);
    await drag(id, dot, "Move to " + destination.name);
    await ui.locator(".tab-drop-undo").waitFor();
    const moved = await state();
    assert.equal(moved.currentSpace, source);
    assert.equal(moved.tabs.find((t) => t.id === id).space, destination.id);
    assert.deepEqual(await rows(), [remaining]);
    assert.equal(moved.splits.length, 0);
    await undo();
    assert.equal((await state()).tabs.find((t) => t.id === id).space, source);
  }
  await moveAndUndo(active, other);
  assert.deepEqual(await rows(), original);
  await ui.locator(tab(active) + '[aria-selected="true"]').waitFor();
  console.log("PASS move active tab to another Space and Undo restoring selection");

  async function checkSplit(left, right) {
    await ui.locator(".split-divider").waitFor();
    const { splits } = await state();
    assert.equal(splits.length, 1);
    assert.deepEqual([splits[0].left, splits[0].right], [left, right]);
  }
  await drag(other, await point(".content", 0.04), "Split left");
  await checkSplit(other, active);
  console.log("PASS left edge preview and split");
  await moveAndUndo(other, active);
  await checkSplit(other, active);
  console.log("PASS move split half to another Space and Undo restoring split");

  await setup({ type: "unsplit", id: other });
  await ui.locator(".split-divider").waitFor({ state: "detached" });
  await setup({ type: "activate", id: active });
  await ui.locator(tab(active) + '[aria-selected="true"]').waitFor();
  await drag(other, await point(".content", 0.96), "Split right");
  await checkSplit(active, other);
  console.log("PASS right edge preview and split");

  // Clear Today spares visible pages. Put the pair in the background first.
  await setup({ type: "newTab", url: origin + "/keep" });
  await ui.locator(".split-divider").waitFor({ state: "detached" });
  const keep = (await state()).tabs.find((t) => t.url === origin + "/keep").id;
  await input("-Click", await point(".divider-clear"));
  await ui.waitForFunction(() => window.snapshot.tabUndo?.cleared === 2);
  assert.deepEqual(await rows(), [keep]);
  await undo();
  const restored = await state();
  assert.equal(restored.tabs.length, 3);
  assert.ok(restored.tabs.every((t) => !original.includes(t.id) && t.space === source));
  const url = (id) => restored.tabs.find((t) => t.id === id).url;
  assert.deepEqual(restored.splits.map((s) => [url(s.left), url(s.right)]), [[origin + "/two", origin + "/one"]]);
  console.log("PASS Clear Today and Undo with fresh IDs and remapped split");
}

if (process.platform !== "win32") throw new Error("Requires an interactive Windows desktop");
const fixture = createServer((req, res) => {
  res.writeHead(200, { "Content-Type": "text/html" });
  res.end("<title>Native drag fixture</title><p>Live WebView2 page</p>");
});
const data = await mkdtemp(join(tmpdir(), "mirage-drag-"));
let child, browser;
try {
  const origin = await listen(fixture);
  const probe = createServer();
  const endpoint = await listen(probe);
  await new Promise((resolve) => probe.close(resolve));
  child = spawn(join(root, "target/debug/mirage.exe"), [], {
    cwd: root,
    env: { ...process.env, MIRAGE_UI: "embedded", MIRAGE_DATA: data, MIRAGE_CDP_PORT: new URL(endpoint).port },
    stdio: "inherit",
  });
  await once(child, "spawn");
  await waitForChrome(child, endpoint);
  browser = await chromium.connectOverCDP(endpoint);
  // On cold starts WebView2 can publish the target before navigation commits.
  const [context] = browser.contexts();
  const ui = context.pages()[0] ?? await context.waitForEvent("page", { timeout: 5000 });
  await ui.waitForURL("https://mirage.ui/**", { timeout: 5000, waitUntil: "commit" });
  await ui.emulateMedia({ colorScheme: null });
  await run(ui, child.pid, origin);
} finally {
  fixture.close();
  await browser?.close().catch(() => {});
  if (child?.pid && child.exitCode === null) {
    await execute("taskkill", ["/PID", String(child.pid), "/T", "/F"], { windowsHide: true });
  }
  await rm(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 });
}
