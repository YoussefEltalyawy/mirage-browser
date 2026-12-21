// node tests/native/regression.mjs (dedicated interactive desktop, real OS input)
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { PDFDocument, rgb } from "pdf-lib";
import { isolated, launch, listen, powershell, until } from "./host.mjs";

const bytes = Buffer.from("Mirage native download\r\n");
const pdf = await PDFDocument.create();
pdf.addPage([200, 200]).drawRectangle({ width: 200, height: 200, color: rgb(1, 0, 0) });
pdf.addPage([200, 200]);
const documentBytes = await pdf.save();
const server = createServer((req, res) => {
  res.setHeader("Cache-Control", "no-store");
  if (req.url === "/file") {
    res.writeHead(200, {
      "Content-Disposition": 'attachment; filename="fixture.txt"',
      "Content-Type": "application/octet-stream",
      "Content-Length": bytes.length,
    });
    return res.end(bytes);
  }
  if (req.url === "/fixture.pdf") {
    res.writeHead(200, { "Content-Type": "application/pdf" });
    return res.end(documentBytes);
  }
  res.setHeader("Content-Type", "text/html");
  if (req.url === "/form") {
    return res.end('<title>Form</title><form action="/submitted"><input name="query" required style="width:200px;height:48px"></form>');
  }
  if (req.url === "/submitted?query=mirage") {
    return res.end('<title>Submitted</title><a href="/file" style="display:block;padding:30px">Download</a>');
  }
  res.end("<title>Fixture</title>Ready");
});
const base = await listen(server);

async function loaded(ui, url) {
  return until("loaded " + url, async () => (await ui.state()).tabs.find(
    t => t.url === base + url && t.title && !t.loading && t.life === "live"));
}

async function open(ui, path) {
  await ui.act("newTab", { url: base + path });
  return loaded(ui, path);
}

async function history(ui, query = "") {
  return ui.evaluate(`new Promise(resolve => {
    const reqId = 987654;
    const q = ${JSON.stringify(query)};
    function receive({data}) {
      if (data.reqId !== reqId || data.kind !== (q ? 'suggest' : 'historyList')) return;
      const hits = q ? data.history : data.items;
      if (!hits) return;
      chrome.webview.removeEventListener('message', receive);
      resolve(hits.map(item => item.url));
    }
    chrome.webview.addEventListener('message', receive);
    chrome.webview.postMessage({kind:'history', op:q ? 'suggest' : 'list', q, reqId});
  })`);
}

async function privateHistory(app, ui) {
  const url = base + "/form";
  await until("saved visit", async () => (await history(ui)).includes(url));
  assert.ok((await history(ui, url)).includes(url));
  await ui.act("newPrivateWindow");
  const other = await app.window();
  const snapshot = await other.state();
  assert.ok(snapshot.spaces.find(space => space.id === snapshot.currentSpace)?.private);
  assert.deepEqual(await history(other), []);
  assert.deepEqual(await history(other, url), []);
  await other.post({ kind: "history", op: "clear", range: "all" });
  assert.ok((await history(ui)).includes(url));
  await other.act("openInternal", { url: "mirage://history" });
  await until("private History page", () => other.evaluate(
    "document.querySelector('.history-page h2')?.textContent === 'History is off in this Space'"));
  assert.equal(await other.evaluate("document.querySelectorAll('.history-page input, .history-row').length"), 0);
  console.log("Passed private History page, suggestion isolation and clear protection");
}

async function browse(app, ui, root) {
  const downloadDir = join(root, "downloads");
  await mkdir(downloadDir);
  await ui.act("updateSettings", { patch: { downloadDir, downloadOpenPanel: false } });
  await until("isolated downloads", async () => (await ui.state()).settings.downloadDir === downloadDir);
  const input = (...args) => powershell("input.ps1", "-ProcId", app.pid, ...args);
  const initial = await open(ui, "/form");
  input("-Keys", "ctrl+k");
  await until("focused launcher", () => ui.evaluate("document.activeElement.matches('.cmd input')"));
  assert.equal(await ui.evaluate("document.querySelector('.cmd input').value"), "");
  input("-Keys", "down tab");
  await until("launcher action focus", () => ui.evaluate("document.activeElement.matches('.cmd-foot button')"));
  assert.equal(await ui.evaluate("document.querySelector('.cmd input').getAttribute('aria-activedescendant')"), "cmd-1");
  input("-Keys", "shift+tab");
  await until("launcher search focus", () => ui.evaluate("document.activeElement.matches('.cmd input')"));
  input("-Type", "mountain springs");
  await until("single search result", () => ui.evaluate(`
    document.querySelectorAll('.cmd-item').length === 1 &&
    document.querySelector('.cmd-item.selected .cmd-title')?.textContent.includes('mountain springs')
  `));
  input("-Keys", "esc");
  await until("launcher dismissed", () => ui.evaluate("!document.querySelector('.cmd')"));
  assert.equal((await ui.state()).tabs.length, 2);
  console.log("Passed native launcher shortcut, selection, focus, typing and dismissal");

  for (const style of ["classic", "afterglow", "current"]) {
    await ui.act("updateSettings", { patch: { commandPalette: style } });
    await until(style + " preference", async () => (await ui.state()).settings.commandPalette === style);
    input("-Keys", "ctrl+k");
    await until(style + " palette", () => ui.evaluate(`document.activeElement.matches('.cmd[data-palette="${style}"] input')`));
    assert.equal(await ui.evaluate("!!document.querySelector('.cmd-sunset')"), style === "afterglow");
    assert.equal(await ui.evaluate("!!document.querySelector('.cmd-foot')"), style !== "classic");
    input("-Keys", "up");
    await until("wrap to final option", () => ui.evaluate("document.querySelector('.cmd-item:last-child').matches('.selected')"));
    input("-Keys", "esc");
    await until("palette closed", () => ui.evaluate("!document.querySelector('.cmd')"));
  }
  console.log("Passed switching command palette styles and wrapping selection");

  input("-Keys", "ctrl+l");
  await until("Ctrl+L to focus omnibox", () => ui.evaluate("!!document.activeElement.closest('.omnibox')"));
  const click = await ui.evaluate(`(() => {
    const { x, y } = document.querySelector(".content").getBoundingClientRect();
    return [x + 60, y + 30].map(n => Math.round(n * devicePixelRatio)).join(",");
  })()`);
  input("-Click", click, "-Type", "mirage", "-Keys", "enter");
  const submitted = "/submitted?query=mirage";
  const result = await loaded(ui, submitted);
  assert.equal(result.id, initial.id);
  assert.equal(result.title, "Submitted");
  await ui.act("back");
  assert.equal((await loaded(ui, "/form")).id, initial.id);
  await ui.act("forward");
  assert.equal((await loaded(ui, submitted)).id, initial.id);
  console.log("Passed OS shortcut, page focus, typing, form submission and back/forward");

  input("-Click", click);
  const download = await until("download completion", () => ui.evaluate(
    "qa.downloads?.find(d => d.name === 'fixture.txt' && d.state === 'completed')"));
  assert.equal(download.tab, initial.id);
  assert.equal(download.path, join(downloadDir, "fixture.txt"));
  // The host can report all bytes received before WebView2 renames the temp file.
  const contents = await until("download file on disk", async () => {
    try {
      return await readFile(download.path);
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
  });
  assert.deepEqual(contents, bytes);
  const source = await app.page("original page after download", t => t.url === base + submitted);
  assert.equal(await source.evaluate("document.querySelector('a')?.textContent"), "Download");
  console.log("Passed native download, exact bytes and retained document");

  await ui.act("newTab", { url: base + "/fixture.pdf" });
  const editor = await app.page("built-in PDF viewer", t =>
    t.url.startsWith("https://mirage.pdf/") && new URL(t.url).searchParams.get("src") === base + "/fixture.pdf");
  await until("two pages and painted PDF pixels", () => editor.evaluate(`(() => {
    const pages = document.querySelectorAll(".pdf-page");
    const canvas = pages[0]?.querySelector(".pdf-canvas");
    if (pages.length !== 2 || !canvas?.width) return false;
    const [r, g, b] = canvas.getContext("2d").getImageData(canvas.width / 2, canvas.height / 2, 1, 1).data;
    return r > 200 && g < 40 && b < 40;
  })()`));
  console.log("Passed PDF interception, page count and canvas rendering");
  await editor.post({ mirage: "pdf-dirty", dirty: true });
  await ui.act("closeTab");
  await until("PDF close warning", () => ui.evaluate("document.activeElement.matches('.close-warning button')"));
  input("-Keys", "esc");
  await until("cancel PDF close", () => ui.evaluate("!document.querySelector('.close-warning')"));
  assert.equal(await editor.evaluate("document.querySelectorAll('.pdf-page').length"), 2);
  await editor.post({ mirage: "pdf-dirty", dirty: false });
  console.log("Passed cancellation of a dirty PDF close");
}

async function session(root) {
  let app = await launch(root);
  try {
    const ui = await app.window();
    const hidden = await open(ui, "/background");
    await ui.act("updateSettings", { patch: { commandPalette: "afterglow" } });
    await ui.act("newSpace", { name: "Research" });
    await until("Research Space", async () => (await ui.state()).spaces.some(s => s.name === "Research"));
    const right = await open(ui, "/right");
    const left = await open(ui, "/left");
    await ui.act("splitWith", { id: right.id });
    await ui.act("setSplitRatio", { ratio: 0.4 });
    await until("resized split", async () => Math.abs((await ui.state()).splits[0]?.ratio - 0.4) < 0.001);
    await ui.act("newWindow");
    const other = await app.window();
    const second = await open(other, "/secondary");
    const firstWindow = await ui.state();
    const secondWindow = await other.state();
    assert.notEqual(firstWindow.windowId, secondWindow.windowId);
    assert.notEqual(firstWindow.currentSpace, secondWindow.currentSpace);
    assert.equal(left.space, firstWindow.currentSpace);
    assert.equal(second.space, secondWindow.currentSpace);
    assert.equal(firstWindow.splits[0].left, left.id);
    assert.equal(firstWindow.splits[0].right, right.id);
    await app.quit(other);
    app.dispose();

    app = await launch(root);
    const windows = [await app.window(), await app.window()];
    const snapshots = await Promise.all(windows.map(w => w.state()));
    for (const before of [firstWindow, secondWindow]) {
      const after = snapshots.find(s => s.windowId === before.windowId);
      assert.equal(after.currentSpace, before.currentSpace);
      assert.equal(after.settings.commandPalette, "afterglow");
      assert.deepEqual(after.spaces, before.spaces);
      assert.deepEqual(after.splits, before.splits);
      assert.deepEqual(after.otherWindowSpaces, before.otherWindowSpaces);
    }
    const research = windows[snapshots.findIndex(s => s.windowId === firstWindow.windowId)];
    assert.equal((await research.state()).tabs.find(t => t.id === hidden.id).life, "discarded");
    for (const tab of [left, right, second]) {
      const page = await app.page("restored " + tab.url, t => t.url === tab.url);
      await until("restored content", () => page.evaluate("document.body?.textContent === 'Ready'"));
    }
    await research.act("switchSpace", { id: hidden.space });
    assert.equal((await loaded(research, "/background")).id, hidden.id);
    await app.quit(research);
    console.log("Passed multi-window restart, Spaces, split panes, ratio and deferred tab loading");
  } finally {
    app.dispose();
  }
}

try {
  await isolated(async root => {
    // Start with an existing active tab. Locate each fixture by URL and ID
    // regardless of the default start page or the number of other tabs.
    const profile = join(root, "Mirage");
    await mkdir(profile);
    await writeFile(join(profile, "session.json"), JSON.stringify({
      spaces: [{ id: 1, name: "Personal", hue: 210, active: 2 }],
      currentSpace: 1, nextId: 3,
      tabs: [{ id: 2, space: 1, url: base + "/existing" }],
    }));
    const app = await launch(root);
    try {
      const ui = await app.window();
      await loaded(ui, "/existing");
      await browse(app, ui, root);
      await privateHistory(app, ui);
      await app.quit(ui);
    } finally {
      app.dispose();
    }
  });
  await isolated(session);
} finally {
  server.close();
  server.closeAllConnections();
}
