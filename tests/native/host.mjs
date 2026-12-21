// Run on an interactive Windows desktop with Node 22+ and an embedded debug build.
// Attach to individual targets. Browser-wide CDP clients change background visibility.
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export async function until(label, probe, timeout = 20000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const result = await probe();
    if (result) return result;
    await delay(50);
  }
  throw new Error("Timed out waiting for " + label);
}

export async function listen(server) {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return "http://127.0.0.1:" + server.address().port;
}

export function powershell(script, ...args) {
  return execFileSync("powershell.exe", [
    "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
    resolve("scripts", script), ...args.map(String),
  ], { encoding: "utf8", timeout: 30000 });
}

async function attach(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  const signal = AbortSignal.timeout(10000);
  try {
    await once(socket, "open", { signal });
  } catch (error) {
    socket.close();
    throw error;
  }
  let id = 0;
  // One command in flight per target.
  async function evaluate(expression) {
    socket.send(JSON.stringify({
      id: ++id, method: "Runtime.evaluate",
      params: { expression, returnByValue: true, awaitPromise: true },
    }));
    const signal = AbortSignal.timeout(20000);
    for (;;) {
      const [event] = await once(socket, "message", { signal });
      const reply = JSON.parse(event.data);
      if (reply.id !== id) continue;
      if (reply.error) throw new Error(reply.error.message);
      if (reply.result.exceptionDetails) throw new Error(reply.result.result.description);
      return reply.result.result.value;
    }
  }
  const post = message => evaluate("chrome.webview.postMessage(" + JSON.stringify(message) + ")");
  return {
    id: target.id, evaluate, post, close: () => socket.close(),
    state: () => evaluate("window.qa.state"),
    act: (type, fields = {}) => post({ kind: "action", action: { type, ...fields } }),
  };
}

function observeHost() {
  const qa = window.qa = {};
  chrome.webview.addEventListener("message", ({ data }) => {
    if (data.kind === "state") qa.state = data.state;
    if (data.kind === "tab" && qa.state) {
      const tab = qa.state.tabs.find(t => t.id === data.tab.id);
      if (tab) Object.assign(tab, data.tab);
    }
    if (data.kind === "downloads") qa.downloads = data.list;
    if (data.kind === "appUpdate") qa.update = data;
  });
  chrome.webview.postMessage({ kind: "ready" });
}

export async function launch(root, { exe = "target/debug/mirage.exe", env = {} } = {}) {
  const reservation = createServer();
  const endpoint = await listen(reservation);
  reservation.close();
  const child = spawn(resolve(exe), [], {
    env: { ...process.env, LOCALAPPDATA: root, MIRAGE_DATA: join(root, "Mirage"),
      MIRAGE_CDP_PORT: new URL(endpoint).port, MIRAGE_UI: "embedded", ...env },
    stdio: "inherit",
  });
  await once(child, "spawn");
  const connections = [];
  async function targets() {
    assert.equal(child.exitCode, null, "Mirage exited prematurely");
    const response = await fetch(endpoint + "/json/list", {
      signal: AbortSignal.timeout(2000),
    }).catch(() => null);
    if (!response?.ok) return [];
    return response.json();
  }
  async function page(label, match) {
    const target = await until(label, async () => (await targets()).find(match), 45000);
    const connection = await attach(target);
    connections.push(connection);
    return connection;
  }
  async function window() {
    const ui = await page("new chrome window", target =>
      target.url.startsWith("https://mirage.ui/") && !connections.some(c => c.id === target.id));
    await until("chrome mounted", () => ui.evaluate("!!document.querySelector('.sidebar')"), 60000);
    await ui.evaluate("(" + observeHost + ")()");
    await until("host snapshot", ui.state);
    return ui;
  }
  async function exited() {
    await until("clean shutdown", () => child.exitCode !== null);
    assert.equal(child.exitCode, 0);
  }
  async function quit(ui) {
    // The host may destroy its WebView before returning the CDP reply.
    void ui.act("quit").catch(() => {});
    await exited();
  }
  function dispose() {
    for (const connection of connections) connection.close();
    if (child.exitCode === null) {
      execFileSync("taskkill.exe", ["/pid", String(child.pid), "/t", "/f"], { timeout: 15000 });
    }
  }
  return { pid: child.pid, targets, page, window, quit, exited, dispose };
}

export async function isolated(test) {
  const root = await mkdtemp(join(tmpdir(), "mirage-native-"));
  try {
    await test(root);
  } finally {
    await rm(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  }
}
