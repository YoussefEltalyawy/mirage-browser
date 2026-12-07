// Mirage Password Manager content helper (top-level frame only).
// Never holds or receives saved passwords unless the user explicitly clicks Autofill in Mirage's UI.
(() => {
  if (window !== window.top || !window.chrome || !chrome.webview || !/^https?:$/.test(location.protocol)) return;
  if (location.hostname === "mirage.ui" || location.hostname === "mirage.pdf") return;

  const addNativeUiStyle = () => {
    if (!document.documentElement || document.getElementById("mirage-pw-native-ui")) return;
    const style = document.createElement("style");
    style.id = "mirage-pw-native-ui";
    style.textContent = "input::-ms-reveal, input::-ms-clear { display: none !important; }";
    document.documentElement.appendChild(style);
  };
  if (document.documentElement) addNativeUiStyle();
  else document.addEventListener("DOMContentLoaded", addNativeUiStyle, { once: true });

  const post = (msg) => {
    try {
      chrome.webview.postMessage(msg);
    } catch {
      /* ignore */
    }
  };

  const eventTarget = (e) => {
    const path = e.composedPath?.();
    return path && path.length ? path[0] : e.target;
  };

  const deepInputs = (root) => {
    const inputs = [];
    const walk = (node) => {
      if (node instanceof HTMLInputElement) inputs.push(node);
      if (node instanceof Element && node.shadowRoot) walk(node.shadowRoot);
      for (const child of node.childNodes || []) {
        walk(child);
      }
    };
    walk(root);
    return inputs;
  };

  const isVisible = (el) => {
    if (!el || el.disabled || el.readOnly) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 20 || r.height < 10) return false;
    const st = getComputedStyle(el);
    return st.visibility !== "hidden" && st.display !== "none" && parseFloat(st.opacity) > 0.05;
  };

  const deepActiveElement = () => {
    let active = document.activeElement;
    while (active && active.shadowRoot && active.shadowRoot.activeElement) active = active.shadowRoot.activeElement;
    return active;
  };

  const autocompleteTokens = (el) => (el.autocomplete || "").toLowerCase().split(/\s+/);

  const isPasswordInput = (el) =>
    el instanceof HTMLInputElement &&
    (el.type === "password" ||
      (el.type === "text" && autocompleteTokens(el).some((token) => token === "current-password" || token === "new-password")));

  const usernameScore = (el) => {
    if (!(el instanceof HTMLInputElement)) return -1;
    const type = (el.type || "text").toLowerCase();
    if (!/^(text|email|tel|url|hidden)$/.test(type)) return -1;
    const hint = `${el.name} ${el.id} ${el.autocomplete} ${el.placeholder} ${el.getAttribute("aria-label") || ""}`.toLowerCase();
    if (/(search|query|coupon|promo|otp|code|2fa|totp|pin|zip|postal|captcha|amount|qty)/.test(hint) && !/(user|email|login)/.test(hint)) {
      return -1;
    }
    const tokens = autocompleteTokens(el);
    let score = tokens.includes("username")
      ? 100
      : tokens.includes("email")
        ? 90
        : type === "email"
          ? 80
          : /(user|email|login|identifier|account|phone|member|e-mail|mail)/.test(hint)
            ? 60
            : /^(text|tel)$/.test(type)
              ? 10
              : -1;
    if (type === "hidden" && score < 60) return -1;
    if (score >= 0 && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(el.value.trim())) score += 15;
    return score;
  };

  const bestUsername = (inputs, anchor, minScore = 0, requireValue = false) => {
    const anchorIndex = anchor instanceof HTMLInputElement ? inputs.indexOf(anchor) : -1;
    return (
      inputs
        .map((el, index) => {
          const baseScore = usernameScore(el);
          if (baseScore < minScore || (requireValue && !el.value.trim())) return null;
          const after = anchorIndex >= 0 && index > anchorIndex ? 1 : 0;
          return {
            el,
            score: baseScore + (isVisible(el) ? 5 : 0),
            after,
            distance: anchorIndex >= 0 ? Math.abs(index - anchorIndex) : index,
          };
        })
        .filter(Boolean)
        .sort((a, b) => b.score - a.score || a.after - b.after || a.distance - b.distance)[0]?.el || null
    );
  };

  const findUsername = (pw) => {
    const scope = (pw && pw.closest("form")) || document;
    const local = bestUsername(deepInputs(scope), pw, 0, true);
    if (local || scope === document) return local;
    return bestUsername(deepInputs(document), pw, 0, true);
  };

  const findLoginPair = (anchor) => {
    const scope = (anchor && anchor.closest("form")) || document;
    const inputs = deepInputs(scope).filter(isVisible);
    const pwInputs = inputs.filter((i) => i.type === "password");
    const pw = (anchor && isPasswordInput(anchor) ? anchor : pwInputs[0]) || null;
    if (!pw) {
      // Single-step username page (only if it clearly looks like a login/email field inside a form)
      if (anchor && usernameScore(anchor) >= 60 && anchor.closest("form")) {
        return { user: anchor, pw: null, isNew: false };
      }
      return null;
    }
    const user = bestUsername(inputs, pw);
    const ac = `${pw.autocomplete} ${pw.name} ${pw.id}`.toLowerCase();
    const isNew = /new-password|signup|register|create/.test(ac) || pwInputs.length >= 2;
    return { user, pw, isNew };
  };

  let activeInput = null;
  let lastSubmittedKey = "";
  const identifierPostedAt = new Map();
  let justFilledUntil = 0;

  const reportFocus = (el) => {
    if (Date.now() < justFilledUntil) return;
    const pair = findLoginPair(el);
    if (!pair) return;
    if (el !== pair.user && el !== pair.pw) return;
    activeInput = el;
    const r = el.getBoundingClientRect();
    post({
      miragePw: "focus",
      field: el === pair.pw ? (pair.isNew ? "new-password" : "password") : "username",
      rect: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)],
    });
  };

  document.addEventListener(
    "focusin",
    (e) => {
      const target = eventTarget(e);
      if (target instanceof HTMLInputElement) reportFocus(target);
    },
    true,
  );

  document.addEventListener(
    "click",
    (e) => {
      const target = eventTarget(e);
      if (target instanceof HTMLInputElement && deepActiveElement() === target) {
        reportFocus(target);
      }
    },
    true,
  );

  document.addEventListener(
    "focusout",
    (e) => {
      const target = eventTarget(e);
      if (!(target instanceof HTMLInputElement)) return;
      if (!document.hasFocus()) return;
      setTimeout(() => {
        if (!document.hasFocus()) return;
        const cur = deepActiveElement();
        if (!(cur instanceof HTMLInputElement) || !findLoginPair(cur)) {
          post({ miragePw: "blur" });
        }
      }, 140);
    },
    true,
  );

  window.addEventListener(
    "scroll",
    () => activeInput && deepActiveElement() === activeInput && post({ miragePw: "blur" }),
    { passive: true, capture: true },
  );

  const postIdentifier = (root, anchor) => {
    const scope = root || document;
    let user = bestUsername(deepInputs(scope), anchor, 60, true);
    if (!user && scope !== document) user = bestUsername(deepInputs(document), anchor, 60, true);
    const username = user ? user.value.trim() : "";
    if (!username) return;
    const now = Date.now();
    const lastAt = identifierPostedAt.get(username);
    if (lastAt && now - lastAt < 3000) return;
    identifierPostedAt.set(username, now);
    for (const [value, at] of identifierPostedAt) {
      if (now - at >= 3000) identifierPostedAt.delete(value);
    }
    post({ miragePw: "identifier", username });
  };

  const captureCredentials = (root, anchor) => {
    const scope = root || document;
    const pws = deepInputs(scope).filter((i) => isPasswordInput(i) && i.value.trim().length > 0);
    if (!pws.length) {
      postIdentifier(scope, anchor);
      return;
    }
    const newPassword = pws.find((i) => autocompleteTokens(i).includes("new-password"));
    const pw =
      newPassword ||
      (pws.length >= 3
        ? pws[1]
        : pws.length === 2
          ? pws[0].value === pws[1].value
            ? pws[0]
            : pws[1]
          : pws[0]);
    const user = findUsername(pw);
    const username = user ? user.value.trim() : "";
    const password = pw.value;
    const key = `${username}\u0000${password}`;
    if (key === lastSubmittedKey) return;
    lastSubmittedKey = key;
    setTimeout(() => {
      if (lastSubmittedKey === key) lastSubmittedKey = "";
    }, 3000);
    post({ miragePw: "submit", username, password });
  };

  document.addEventListener(
    "submit",
    (e) => {
      const target = eventTarget(e);
      captureCredentials(target instanceof HTMLElement ? target : document, target);
    },
    true,
  );

  document.addEventListener(
    "keydown",
    (e) => {
      const target = eventTarget(e);
      if (e.key === "Enter" && target instanceof HTMLInputElement) {
        captureCredentials(target.closest("form") || document, target);
      }
    },
    true,
  );

  document.addEventListener(
    "click",
    (e) => {
      const target = eventTarget(e);
      const btn = target instanceof Element ? target.closest('button, input[type="submit"], [role="button"]') : null;
      if (btn) captureCredentials(btn.closest("form") || document, target);
    },
    true,
  );

  document.addEventListener(
    "change",
    (e) => {
      const target = eventTarget(e);
      if (
        target instanceof HTMLInputElement &&
        usernameScore(target) >= 60 &&
        target.value.trim()
      ) {
        postIdentifier(target.closest("form") || document, target);
      }
    },
    true,
  );

  const setNativeValue = (el, value) => {
    if (!el) return;
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
    if (setter) setter.call(el, value);
    else el.value = value;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };

  Object.defineProperty(window, "__mirageFillLogin", {
    configurable: false,
    enumerable: false,
    value: (username, password, generatedOnly) => {
      justFilledUntil = Date.now() + 600;
      const focused = deepActiveElement();
      const target =
        (activeInput && activeInput.isConnected ? activeInput : null) ||
        (focused instanceof HTMLInputElement ? focused : null) ||
        deepInputs(document).find(isPasswordInput);
      const pair = findLoginPair(target);
      if (!pair) return false;
      if (generatedOnly) {
        if (pair.pw) {
          const allPws = deepInputs(pair.pw.closest("form") || document).filter((i) => isPasswordInput(i) && isVisible(i));
          for (const p of allPws.length ? allPws : [pair.pw]) setNativeValue(p, password);
        }
        return true;
      }
      if (pair.user && username) setNativeValue(pair.user, username);
      if (pair.pw && password) setNativeValue(pair.pw, password);
      return true;
    },
  });
})();
