// Everything interactive: the browser sketch in the hero, the scroll-driven toolbar,
// the hue arc, the keyboard and the agent demo. Sites are fictional (.example domains).
const $ = (id) => document.getElementById(id);
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

const page = (id, h, p) => `<div class="pg ${id}"><canvas data-art="${id}" aria-hidden="true"></canvas><h3>${h}</h3><p>${p}</p></div>`;
const pages = {
  tide: { host: "harbour.example", title: "Tide tables", bar: "#1d3fc4", fg: "#ffffff",
    html: page("tide", "High water at 14:32", "Low again at 20:41. Good light for the causeway until about four.") },
  kiln: { host: "kilnandsalt.example", title: "Kiln & Salt", bar: "#a8431f", fg: "#ffffff",
    html: page("kiln", "Fired on Tuesday, on the shelf by Friday", "Stoneware from a two-person studio.") },
  read: { host: "slowread.example", title: "The lighthouse keeper's radio", bar: "#e9b85c", fg: "#2a2720",
    html: page("read", "The lighthouse keeper's radio", "For eleven winters the only voice on the rock, apart from his own, was the shipping forecast.") },
  moss: { host: "allotment.example", title: "Allotment planner", bar: "#1d6b3f", fg: "#ffffff",
    html: page("moss", "Sow sunflowers this week", "The soil is warm enough. Two seeds to a pot, a thumb deep.") },
  orbit: { host: "board.example", title: "Spring release", bar: "#3b3f58", fg: "#ffffff",
    html: page("orbit", "Spring release", "Five teams, eleven days to go.") },
  home: { host: "", title: "Space Home", bar: "var(--chrome)", fg: "#f3f1fa",
    html: `<div class="home"><h3>Good evening</h3><button type="button" data-cmd>Search tabs and commands</button></div>` },
};

const spaces = [
  { name: "Personal", hue: 262, pinned: ["home"], tabs: ["tide", "kiln", "read"], cur: "tide" },
  { name: "Work", hue: 40, pinned: ["home"], tabs: ["orbit", "tide"], cur: "orbit" },
  { name: "Garden", hue: 155, pinned: ["home"], tabs: ["moss", "kiln"], cur: "moss" },
];
let at = 0;
let split = false;
let flowing = false; // true while the scroll-driven window is on screen

// ---- colour: the scene needs plain RGB ----
const hex = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255);
function oklch(l, c, h) {
  const a = c * Math.cos(h * Math.PI / 180), b = c * Math.sin(h * Math.PI / 180);
  const L = (l + .3963 * a + .2158 * b) ** 3, M = (l - .1056 * a - .0639 * b) ** 3, S = (l - .0895 * a - 1.2915 * b) ** 3;
  return [4.0767 * L - 3.3077 * M + .2310 * S, -1.2685 * L + 2.6098 * M - .3413 * S, -.0042 * L - .7034 * M + 1.7076 * S]
    .map((v) => Math.min(1, Math.max(0, v)) ** (1 / 2.2));
}
let flowSite = pages.tide;
function light() {
  const { hue, cur } = spaces[at], space = oklch(.74, .17, hue);
  scene.space = space;
  scene.win = flowing ? $("frame") : $("win");
  scene.tint = flowing ? hex(flowSite.bar) : cur === "home" ? space.map((v) => v * .5) : hex(pages[cur].bar);
  scene.redraw?.();
}

// ---- the browser sketch ----
const favicon = (id) => `<i class="fav" style="background:${id === "home" ? "linear-gradient(#ff9a44,#d72f9b)" : pages[id].bar}"></i>`;

function render() {
  const s = spaces[at], cur = pages[s.cur];
  document.documentElement.style.setProperty("--hue", s.hue);

  $("space-name").textContent = s.name;
  const tab = (id) => `<button class="tab${id === s.cur ? " on" : ""}" data-tab="${id}"${id === s.cur ? ' aria-current="page"' : ""}>${favicon(id)}<span>${pages[id].title}</span></button>`;
  $("pinned").innerHTML = s.pinned.map(tab).join("");
  $("tabs").innerHTML = s.tabs.map(tab).join("");
  $("dots").innerHTML = spaces.map((x, i) =>
    `<button class="dot${i === at ? " on" : ""}" style="--h:${x.hue}" data-space="${i}" aria-label="${x.name} Space" aria-pressed="${i === at}">${x.name[0]}</button>`).join("");

  $("bar").style.background = cur.bar;
  $("bar").style.color = cur.fg;
  $("host").textContent = cur.host;
  $("title").textContent = cur.title;

  const all = [...s.tabs, ...s.pinned];
  const other = all[(all.indexOf(s.cur) + 1) % all.length];
  $("panes").innerHTML = (split ? [s.cur, other] : [s.cur]).map((id) => `<div class="pane">${pages[id].html}</div>`).join("");
  $("b-split").setAttribute("aria-pressed", split);
  tuned();
  light();
  paintArt();
}
const go = (space, tab) => {
  at = space;
  if (tab) spaces[at].cur = tab;
  render();
};
const toggleSide = () => {
  const hidden = $("win").classList.toggle("wide");
  $("b-side").setAttribute("aria-pressed", !hidden);
};
const toggleSplit = () => { split = !split; render(); };

// ---- command bar ----
let hits = [];
let sel = 0;
let opener = null;

function search() {
  const q = $("cmd-in").value.trim().toLowerCase();
  const items = [
    ...spaces.flatMap((s, i) => [...(i === at ? s.pinned : []), ...s.tabs].map((id) =>
      ({ icon: favicon(id), label: pages[id].title, note: s.name, run: () => go(i, id) }))),
    { label: "Split View", note: "Ctrl + \\", run: toggleSplit },
    { label: "Toggle sidebar", note: "Ctrl + S", run: toggleSide },
    ...spaces.map((s, i) => ({ label: `Go to ${s.name}`, note: `Ctrl + Shift + ${i + 1}`, run: () => go(i) })),
  ];
  hits = items.filter((x) => (x.label + " " + x.note).toLowerCase().includes(q)).slice(0, 7);
  sel = 0;
  drawHits();
}
function drawHits() {
  $("cmd-list").innerHTML = hits.map((x, i) =>
    `<div role="option" id="hit-${i}" data-hit="${i}" aria-selected="${i === sel}">${x.icon ?? '<i class="fav"></i>'}<span>${x.label}</span><small>${x.note}</small></div>`).join("")
    || '<p class="none">Nothing matches in this sketch. Mirage itself would search the web.</p>';
  if (hits.length) $("cmd-in").setAttribute("aria-activedescendant", "hit-" + sel);
  else $("cmd-in").removeAttribute("aria-activedescendant");
}
function openCmd() {
  opener = document.activeElement;
  $("cmd").hidden = false;
  $("cmd-in").value = "";
  search();
  $("cmd-in").focus({ preventScroll: true });
}
function closeCmd(refocus) {
  if ($("cmd").hidden) return;
  $("cmd").hidden = true;
  if (refocus) (opener?.isConnected ? opener : $("b-side")).focus({ preventScroll: true });
}
function run(i) {
  if (!hits[i]) return;
  hits[i].run();
  closeCmd(true);
}
$("cmd-in").addEventListener("input", search);
$("cmd").addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeCmd(true);
  else if (e.key === "Enter") run(sel);
  else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && hits.length) {
    sel = (sel + (e.key === "ArrowDown" ? 1 : hits.length - 1)) % hits.length;
    drawHits();
  } else return;
  e.preventDefault();
});
document.addEventListener("pointerdown", (e) => { if (!$("cmd").contains(e.target)) closeCmd(false); });

$("win").addEventListener("click", (e) => {
  const t = e.target.closest("[data-tab],[data-space],[data-hit],[data-cmd],button");
  if (!t) return;
  const d = t.dataset;
  if (d.hit) run(+d.hit);
  else if (d.tab || d.space) {
    d.tab ? go(at, d.tab) : go(+d.space);
    // render() replaced the button that had focus.
    $("win").querySelector(d.tab ? `[data-tab="${d.tab}"]` : `[data-space="${d.space}"]`)?.focus({ preventScroll: true });
  } else if ("cmd" in d || t.id === "b-search" || t.id === "b-new") openCmd();
  else if (t.id === "b-side") toggleSide();
  else if (t.id === "b-split") toggleSplit();
});

// ---- one window, four sites: the toolbar follows whichever is on screen ----
const flow = ["tide", "read", "moss", "kiln"];
$("reel").innerHTML = flow.map((id) => `<div class="leaf">${pages[id].html}</div>`).join("");
function scrolled() {
  const f = $("flow").getBoundingClientRect(), h = innerHeight, was = flowing;
  const t = Math.min(1, Math.max(0, -f.top / (f.height - h)));
  flowing = f.top < h * .6 && f.bottom > h * .5;
  // Rest on each site for a while, then slide to the next.
  const pos = t * (flow.length - 1), n = Math.min(flow.length - 2, Math.floor(pos));
  const k = Math.min(1, Math.max(0, (pos - n - .22) / .56)), s = n + k * k * (3 - 2 * k);
  $("reel").style.transform = `translateY(${-s * 100 / flow.length}%)`;
  const cur = pages[flow[Math.round(s)]];
  if (cur === flowSite && was === flowing && $("flow-host").textContent) return;
  flowSite = cur;
  $("flow-bar").style.background = cur.bar;
  $("flow-bar").style.color = cur.fg;
  $("flow-host").textContent = cur.host;
  $("flow-title").textContent = cur.title;
  light();
}
addEventListener("scroll", scrolled, { passive: true });
addEventListener("resize", scrolled);

// ---- the sun on the hue arc ----
const arcAt = (f) => [40 + 920 * f, 290 - 960 * f * (1 - f)];
$("arc").innerHTML = Array.from({ length: 72 }, (_, i) =>
  `<path d="M${arcAt(i / 72)}L${arcAt((i + 1) / 72)}" stroke="oklch(.74 .15 ${i * 5})"/>`).join("");
$("pick").innerHTML = spaces.map((s, i) => `<button type="button" data-pick="${i}">${s.name}</button>`).join("");
function tuned() {
  const { hue, name } = spaces[at];
  $("hue").value = hue;
  $("hue").setAttribute("aria-label", `Color of the ${name} Space`);
  $("sun").setAttribute("transform", `translate(${arcAt(hue / 359)})`);
  $("hue-out").textContent = hue + "°";
  [...$("pick").children].forEach((b, i) => {
    b.style.setProperty("--h", spaces[i].hue);
    b.setAttribute("aria-pressed", i === at);
  });
}
$("hue").addEventListener("input", (e) => {
  spaces[at].hue = +e.target.value;
  document.documentElement.style.setProperty("--hue", e.target.value);
  $("dots").children[at].style.setProperty("--h", e.target.value);
  tuned();
  light();
});
$("pick").addEventListener("click", (e) => { if (e.target.dataset.pick) go(+e.target.dataset.pick); });

// ---- keyboard ---- (a trailing space marks the right-hand twin of a key)
const rows = [
  "1 2 3 4 5 6 7 8 9 0 - = Back:2",
  "Tab:1.5 Q W E R T Y U I O P [ ] \\:1.5",
  "Caps:1.8 A S D F G H J K L ; ' Enter:2.2",
  "Shift:2.4 Z X C V B N M , . / Shift_:2.6",
  "Ctrl:1.6 Win:1.3 Alt:1.3 _:6.4 Alt_:1.3 Fn:1.3 Ctrl_:1.6",
];
$("board").innerHTML = rows.map((r) => `<div>${r.split(" ").map((k) => {
  const [name, size = 1] = k.split(":");
  return `<i data-k="${name}" style="flex:${size}">${name.replace("_", "")}</i>`;
}).join("")}</div>`).join("");
const combos = [...document.querySelectorAll("#combos button")];
let combo = 0, held = false;
function press(i) {
  combo = i;
  const keys = combos[i].dataset.keys.split(" ");
  combos.forEach((b, j) => b.setAttribute("aria-pressed", j === i));
  for (const k of $("board").querySelectorAll("i")) k.classList.toggle("down", keys.includes(k.dataset.k));
}
combos.forEach((b, i) => {
  for (const ev of ["pointerenter", "focus", "click"]) b.addEventListener(ev, () => { held = true; press(i); });
  for (const ev of ["pointerleave", "blur"]) b.addEventListener(ev, () => { held = false; });
});
press(0);

// ---- the agent at work: ask, wait, renew three books, finish ----
const says = ["is opening your library", "is waiting for you", "is waiting for you", "is working", "is working", "is working", "is finished"];
let beat = calm ? 1 : 0;
function act() {
  $("agent").dataset.step = beat;
  $("agent-says").textContent = "claude-code " + says[beat];
}
act();
if (!calm) {
  setInterval(() => { beat = (beat + 1) % says.length; act(); }, 1700);
  setInterval(() => { if (!held) press((combo + 1) % combos.length); }, 1900);
}

if (matchMedia("(max-width: 700px)").matches) toggleSide();
scrolled();
render();
