// QA helper: drives the running app over CDP (start it with MIRAGE_CDP_PORT=9333).
// Usage:
//   node scripts/drive.mjs pages                      list webviews (ui + tabs)
//   node scripts/drive.mjs eval "<js>"                evaluate in the chrome UI webview
//   node scripts/drive.mjs act '{"type":"newTab","url":"example.com"}'
//   node scripts/drive.mjs key Control+T              press a key chord in the UI webview
import { chromium } from "playwright-core";

const port = process.env.MIRAGE_CDP_PORT || "9333";
const [cmd, arg] = process.argv.slice(2);
const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
const pages = browser.contexts().flatMap((c) => c.pages());
// Playwright emulates a light colour scheme on attach; restore the real system preference.
await Promise.all(pages.map((p) => p.emulateMedia({ colorScheme: null }).catch(() => {})));
const isUi = async (p) =>
  /localhost:1430|mirage\.ui|tauri\.localhost/.test(p.url()) &&
  (await p.evaluate(() => !!document.querySelector(".sidebar")).catch(() => false));
const ui = (await Promise.all(pages.map(async (p) => ((await isUi(p)) ? p : null)))).find(Boolean);
const errors = [];
ui?.on("console", (m) => m.type() === "error" && errors.push(m.text()));

const out = async () => {
  switch (cmd) {
    case "pages":
      return Promise.all(pages.map(async (p) => ({ url: p.url(), title: await p.title() })));
    case "eval":
      return ui.evaluate(arg);
    case "act":
      return ui.evaluate((a) => chrome.webview.postMessage({ kind: "action", action: JSON.parse(a) }), arg);
    case "key":
      await ui.bringToFront();
      return ui.keyboard.press(arg);
    default:
      throw new Error(`unknown command ${cmd}`);
  }
};

try {
  const r = await out();
  if (r !== undefined) console.log(JSON.stringify(r, null, 2));
  if (errors.length) console.log("console errors:", errors);
} finally {
  // Detach without closing the app.
  await browser.close().catch(() => {});
}
