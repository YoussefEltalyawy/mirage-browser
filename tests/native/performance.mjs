// node tests/native/performance.mjs after a debug build. Uses only the chrome
// target. The fixture server also detects unexpected transient background loads.
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import { isolated, launch, listen, powershell, until } from "./host.mjs";

const unexpected = [];
const server = createServer((req, res) => {
  if (req.url.startsWith("/sleep/")) unexpected.push(req.url);
  res.writeHead(200, { "Cache-Control": "no-store", "Content-Type": "text/html" });
  res.end("<title>Fixture</title>Ready");
});
const base = await listen(server);

// Measure inside chrome, excluding CDP transport. Two animation frames allow
// chrome to paint after the host confirms the switch. This is a UI latency
// proxy, not a measurement of GPU presentation of the underlying page.
async function switchTabs(ids) {
  const activation = [];
  const paint = [];
  const current = ids.indexOf(qa.state.spaces[0].active);
  if (current === -1) throw new Error("Active tab missing from live set");
  for (let i = 0; i < 30; i++) {
    const id = ids[(current + 1 + i) % ids.length];
    const tab = qa.state.tabs.find(t => t.id === id);
    if (tab.life !== "live") throw new Error("Benchmark target went to sleep");
    const start = performance.now();
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Tab did not activate")), 2000);
      function activated({ data }) {
        if (data.kind !== "state" || data.state.spaces[0].active !== id) return;
        clearTimeout(timer);
        chrome.webview.removeEventListener("message", activated);
        resolve();
      }
      chrome.webview.addEventListener("message", activated);
      chrome.webview.postMessage({ kind: "action", action: { type: "activate", id } });
    });
    activation.push(performance.now() - start);
    await new Promise(requestAnimationFrame);
    await new Promise(requestAnimationFrame);
    paint.push(performance.now() - start);
  }
  return { activation, paint };
}

function stats(samples) {
  const sorted = samples.toSorted((a, b) => a - b);
  const mid = sorted.length / 2;
  return {
    samples,
    median: (sorted[mid - 1] + sorted[mid]) / 2,
    p95: sorted[Math.ceil(sorted.length * 0.95) - 1],
  };
}

async function benchmark(root) {
  const profile = join(root, "Mirage");
  await mkdir(profile);
  const tabs = Array.from({ length: 46 }, (_, i) => ({
    id: i + 2, space: 1, title: "Fixture " + i,
    url: base + (i ? "/sleep/" : "/live/") + i,
  }));
  await writeFile(join(profile, "session.json"), JSON.stringify({
    spaces: [{ id: 1, name: "Benchmark", hue: 210, active: 2 }],
    currentSpace: 1, nextId: 48, tabs,
  }));
  const app = await launch(root);
  try {
    const ui = await app.window();
    for (let i = 0; i < 5; i++) {
      const url = base + "/live/" + i;
      if (i) await ui.act("newTab", { url });
      await until(url, async () => (await ui.state()).tabs.some(
        t => t.url === url && t.title === "Fixture" && !t.loading && t.life === "live"));
    }
    async function sample() {
      const { tabs } = await ui.state();
      assert.equal(tabs.length, 50);
      const live = tabs.filter(t => t.life === "live").map(t => t.id);
      assert.equal(live.length, 5);
      assert.equal(tabs.filter(t => t.life === "discarded" && t.url.startsWith(base + "/sleep/")).length, 45);
      const memory = JSON.parse(powershell("mem.ps1", "-ProcId", app.pid, "-Json"));
      return { live, memory };
    }
    const before = await sample();
    const samples = await ui.evaluate("(" + switchTabs + ")(" + JSON.stringify(before.live) + ")");
    const after = await sample();
    assert.deepEqual(after.live, before.live);
    const wheelTarget = await ui.evaluate(`(() => {
      const list = document.querySelector(".tabs");
      const r = list.getBoundingClientRect();
      return {
        at: [r.x + r.width / 2, r.y + r.height / 2].map(v => Math.round(v * devicePixelRatio)).join(","),
        top: list.scrollTop,
        overflow: list.scrollHeight > list.clientHeight,
      };
    })()`);
    if (wheelTarget.overflow) {
      powershell("input.ps1", "-ProcId", app.pid, "-Wheel", wheelTarget.top ? 240 : -240, "-At", wheelTarget.at);
      await until("50-tab sidebar wheel scroll", async () =>
        await ui.evaluate(`document.querySelector(".tabs").scrollTop`) !== wheelTarget.top);
      console.log("PASS wheel scrolling in the overflowing sidebar");
    }
    assert.deepEqual(unexpected, [], "A discarded tab was loaded");
    const report = {
      build: "debug", tabs: 50, live: 5, discarded: 45, unexpectedLoads: unexpected.length,
      activationMs: stats(samples.activation),
      twoFrameMs: stats(samples.paint),
      before: before.memory, after: after.memory,
    };
    await app.quit(ui);
    await writeFile("target/native-performance.json", JSON.stringify(report, null, 2));
    console.log(report);
  } finally {
    app.dispose();
  }
}

try {
  await isolated(benchmark);
} finally {
  server.close();
}
