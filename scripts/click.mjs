// Real OS click on a chrome-UI element by CSS selector (app running with MIRAGE_CDP_PORT).
//   node scripts/click.mjs ".ext-btn"            center of the first match
//   node scripts/click.mjs ".tab" 2 --right      third match, right click
import { chromium } from "playwright-core";
import { execFileSync } from "node:child_process";

const [selector, nth = "0", ...flags] = process.argv.slice(2);
const b = await chromium.connectOverCDP(`http://127.0.0.1:${process.env.MIRAGE_CDP_PORT || 9333}`);
const pages = b.contexts().flatMap((c) => c.pages());
let ui;
for (const p of pages) {
  if (/localhost:1430|mirage\.ui/.test(p.url()) && (await p.evaluate(() => !!document.querySelector(".sidebar")).catch(() => false))) ui = p;
}
const pt = await ui.evaluate(([sel, i]) => {
  const el = document.querySelectorAll(sel)[Number(i)];
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return [Math.round((r.left + r.width / 2) * devicePixelRatio), Math.round((r.top + r.height / 2) * devicePixelRatio)];
}, [selector, nth]);
await b.close();
if (!pt) {
  console.error(`no element for ${selector}[${nth}]`);
  process.exit(1);
}
const args = ["-ExecutionPolicy", "Bypass", "-File", "scripts/input.ps1", "-Proc", "mirage", "-Click", `${pt[0]},${pt[1]}`];
if (flags.includes("--right")) args.push("-Right");
execFileSync("powershell", args, { stdio: "inherit" });
console.log(`clicked ${selector}[${nth}] at ${pt}`);
