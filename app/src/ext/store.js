// Injected into every tab but returns immediately unless on a Chrome Web Store detail page.
// Adds an "Add to Mirage" button; Mirage verifies the message came from the store origin.
(() => {
  if (location.hostname !== "chromewebstore.google.com") return;
  const ID = /\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/;
  let installed = new Set();
  let busy = false;
  const id = () => (location.pathname.match(ID) || [])[1];
  const post = (m) => window.chrome && chrome.webview && chrome.webview.postMessage(m);

  function render() {
    const current = id();
    let btn = document.getElementById("mirage-add");
    if (!current) return btn && btn.remove();
    if (!btn) {
      btn = document.createElement("button");
      btn.id = "mirage-add";
      btn.style.cssText = [
        "position:fixed", "z-index:2147483647", "top:76px", "right:24px", "height:40px", "padding:0 20px",
        "border:0", "border-radius:20px", "font:600 14px/40px 'Segoe UI Variable Text','Segoe UI',sans-serif",
        "color:#fff", "background:linear-gradient(135deg,#6d5bff,#c46bff)", "box-shadow:0 6px 20px rgba(109,91,255,.35)",
        "cursor:pointer", "transition:transform .12s ease, opacity .12s ease",
      ].join(";");
      btn.onmousedown = () => (btn.style.transform = "scale(.97)");
      btn.onmouseup = btn.onmouseleave = () => (btn.style.transform = "");
      btn.onclick = () => {
        const target = id();
        if (!target || busy || installed.has(target)) return;
        busy = true;
        render();
        post({ mirage: "install", id: target });
      };
      document.documentElement.appendChild(btn);
    }
    // The store's own install button only works inside Chrome; hide it to avoid a dead end.
    for (const b of document.querySelectorAll("button")) {
      if (b !== btn && /^(Add to Chrome|Remove from Chrome)$/.test((b.textContent || "").trim())) b.style.visibility = "hidden";
    }
    const done = installed.has(current);
    btn.textContent = done ? "Added to Mirage" : busy ? "Adding…" : "Add to Mirage";
    btn.disabled = done || busy;
    btn.style.opacity = done || busy ? ".75" : "1";
    btn.style.cursor = done || busy ? "default" : "pointer";
  }

  if (window.chrome && chrome.webview) {
    chrome.webview.addEventListener("message", (e) => {
      const d = e.data || {};
      if (Array.isArray(d.installed)) installed = new Set(d.installed);
      busy = !!d.busy;
      render();
    });
  }
  // The store is a single-page app that renders late: keep the button in sync (cheap, store only).
  setInterval(render, 600);
  addEventListener("DOMContentLoaded", () => {
    post({ mirage: "hello" });
    render();
  });
})();
