// Injected into every tab but returns immediately unless on a Chrome Web Store detail page.
// Adds an "Add to Mirage" button; Mirage verifies the message came from the store origin.
(() => {
  if (window !== top || location.origin !== "https://chromewebstore.google.com" || !window.chrome?.webview) return;
  const ID = /\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/;
  let installed = new Set();
  let busy = false;
  const id = () => (location.pathname.match(ID) || [])[1];
  const post = (m) => chrome.webview.postMessage(m);
  const slot = document.createElement("span");
  slot.id = "mirage-add";
  const root = slot.attachShadow({ mode: "closed" });
  const style = new CSSStyleSheet();
  style.replaceSync(`
    :host { display:inline-flex; vertical-align:middle; color-scheme:light dark }
    button {
      display:inline-flex; align-items:center; justify-content:center; gap:8px;
      height:38px; min-width:156px; padding:0 14px; white-space:nowrap; cursor:pointer;
      font:600 13px "Segoe UI Variable Text","Segoe UI",sans-serif;
      border:1px solid transparent; border-radius:10px;
      color:light-dark(white,#19191c); background:light-dark(#232327,#f4f4f5);
      box-shadow:0 1px 2px #0002; transition:transform 140ms ease, background 140ms ease;
    }
    button:enabled:hover { background:light-dark(#39393e,#dedee2) }
    button:enabled:active { transform:scale(.97) }
    button:focus-visible { outline:2px solid Highlight; outline-offset:3px }
    button:disabled {
      cursor:default; box-shadow:none; background:light-dark(#f5f5f7,#303034);
      color:light-dark(#323238,#ededf0); border-color:light-dark(#dddde2,#48484f);
    }
    button[aria-busy=true] { cursor:progress }
    @media (prefers-reduced-motion:reduce) { button,button:enabled:active { transition:none; transform:none } }
  `);
  root.adoptedStyleSheets = [style];
  const btn = document.createElement("button");
  btn.type = "button";
  const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  icon.setAttribute("width", "18");
  icon.setAttribute("height", "18");
  icon.setAttribute("viewBox", "0 0 18 18");
  icon.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(icon.namespaceURI, "path");
  path.setAttribute("stroke-width", "1.4");
  path.setAttribute("stroke-linecap", "round");
  icon.append(path);
  const logo = "M3 8a6 6 0 0 1 12 0ZM0 10Q3 8.5 9 10.5T18 10v2Q15 14 9 12.5T0 12ZM1 15Q5 12.8 10 14.3T17 15Q14.5 17 10 16T1 16Z";
  const label = document.createElement("span");
  label.setAttribute("aria-live", "polite");
  btn.append(icon, label);
  root.append(btn);
  let replaced;
  let displayed;
  btn.onclick = (event) => {
    event.stopPropagation();
    const target = id();
    if (!event.isTrusted || !target || target !== displayed || busy || installed.has(target)) return;
    busy = true;
    render();
    post({ mirage: "install", id: target });
  };

  function render() {
    displayed = id();
    const heading = displayed && document.querySelector("h1");
    const native = heading && [...document.querySelectorAll("button")].find(
      (b) => /^(Add to Chrome|Remove from Chrome)$/.test(b.textContent.trim()),
    );
    if (replaced && replaced !== native) replaced.style.removeProperty("display");
    replaced = native;
    if (!heading) return slot.remove();
    // Stay in the listing's layout, even if the store re-renders or changes locale.
    if (native) {
      native.style.display = "none";
      if (native.nextElementSibling !== slot) native.after(slot);
    } else if (heading.nextElementSibling !== slot) {
      heading.after(slot);
    }
    const done = installed.has(displayed);
    const status = done ? "done" : busy ? "busy" : "ready";
    if (btn.dataset.status === status) return;
    btn.dataset.status = status;
    path.setAttribute("fill", done ? "none" : "currentColor");
    path.setAttribute("stroke", done ? "currentColor" : "none");
    path.setAttribute("d", done ? "M3 9l4 4 8-8" : logo);
    label.textContent = done ? "Added to Mirage" : busy ? "Adding…" : "Add to Mirage";
    btn.setAttribute("aria-busy", String(!done && busy));
    btn.disabled = done || busy;
  }

  chrome.webview.addEventListener("message", (e) => {
    const d = e.data || {};
    if (!Array.isArray(d.installed)) return;
    installed = new Set(d.installed);
    busy = !!d.busy;
    render();
  });
  let queued = false;
  new MutationObserver(() => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      render();
    });
  }).observe(document, { childList: true, subtree: true, characterData: true });
  addEventListener("popstate", render);
  addEventListener("DOMContentLoaded", () => {
    post({ mirage: "hello" });
    render();
  });
})();
