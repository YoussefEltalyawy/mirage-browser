// Runs in extension action popups. WebView2 hosts every webview as its own one-tab "window",
// so inside a popup chrome.tabs.query({active:true,currentWindow:true}) would return the popup
// itself. Mirage passes the URL of the page on screen (window.__MIRAGE_TARGET); "current tab"
// queries are answered with that tab instead.
(() => {
  if (location.protocol !== "chrome-extension:" || !window.chrome || !chrome.tabs || window.__mirageShim) return;
  window.__mirageShim = true;
  const tabs = chrome.tabs;
  const query = tabs.query.bind(tabs);
  const want = String(window.__MIRAGE_TARGET || "").split("#")[0];
  const self = new Promise((r) => (tabs.getCurrent ? tabs.getCurrent((t) => r(t || null)) : r(null)));
  const target = Promise.all([query({ active: true }).catch(() => []), self]).then(([all, me]) => {
    const others = (all || []).filter((t) => !me || t.id !== me.id);
    return others.find((t) => (t.url || t.pendingUrl || "").split("#")[0] === want) || (others.length === 1 ? others[0] : null);
  });

  tabs.query = function (q, cb) {
    const p = (async () => {
      if (q && (q.currentWindow || q.lastFocusedWindow || q.windowId === -2)) {
        const t = await target;
        if (t) {
          const rest = Object.assign({}, q);
          delete rest.currentWindow;
          delete rest.lastFocusedWindow;
          rest.windowId = t.windowId;
          return query(rest);
        }
      }
      return query(q);
    })();
    if (typeof cb === "function") {
      p.then(cb, () => cb([]));
      return undefined;
    }
    return p;
  };

  if (chrome.windows && chrome.windows.getCurrent) {
    const getWin = chrome.windows.get.bind(chrome.windows);
    const original = chrome.windows.getCurrent.bind(chrome.windows);
    chrome.windows.getCurrent = function (opts, cb) {
      if (typeof opts === "function") [cb, opts] = [opts, {}];
      const p = target.then((t) => (t ? getWin(t.windowId, opts || {}) : original(opts || {})));
      if (typeof cb === "function") {
        p.then(cb);
        return undefined;
      }
      return p;
    };
  }
})();
