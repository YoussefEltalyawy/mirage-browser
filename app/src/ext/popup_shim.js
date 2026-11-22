// Runs in extension action popups. WebView2 hosts each webview as its own "window" with one
// tab, so inside a popup chrome.tabs.query({active:true,currentWindow:true}) would return the
// popup itself. The popup is created without focus, so at load time the last focused window
// is the page the user is looking at: remember it and answer "current tab" queries with it.
(() => {
  if (location.protocol !== "chrome-extension:" || !window.chrome || !chrome.tabs) return;
  const tabs = chrome.tabs;
  const query = tabs.query.bind(tabs);
  const getCurrent = (cb) => (tabs.getCurrent ? tabs.getCurrent(cb) : cb(undefined));
  const self = new Promise((r) => getCurrent((t) => r(t || null)));
  const target = Promise.all([query({ active: true, lastFocusedWindow: true }).catch(() => []), self]).then(
    ([found, me]) => (found || []).find((t) => !me || t.id !== me.id) || null,
  );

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
