// Mirage Password Manager content helper (top-level frame only).
// Never holds or receives saved passwords unless the user explicitly clicks Autofill in Mirage's UI.
(() => {
  if (window !== window.top || !window.chrome || !chrome.webview) return;
  if (location.hostname === "mirage.ui" || location.hostname === "mirage.pdf") return;

  const post = (msg) => {
    try {
      chrome.webview.postMessage(msg);
    } catch {
      /* ignore */
    }
  };

  const isVisible = (el) => {
    if (!el || el.disabled || el.readOnly) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 20 || r.height < 10) return false;
    const st = getComputedStyle(el);
    return st.visibility !== "hidden" && st.display !== "none" && parseFloat(st.opacity) > 0.05;
  };

  const isPasswordInput = (el) =>
    el instanceof HTMLInputElement &&
    (el.type === "password" ||
      (el.type === "text" && /^(current-password|new-password)$/i.test(el.autocomplete || "")));

  const isUsernameInput = (el) => {
    if (!(el instanceof HTMLInputElement)) return false;
    if (!/^(text|email|tel|search|url)$/i.test(el.type || "text")) return false;
    const hint = `${el.name} ${el.id} ${el.autocomplete} ${el.placeholder} ${el.getAttribute("aria-label") || ""}`.toLowerCase();
    if (/search|query|coupon|promo|otp|code|2fa|totp|pin|zip|postal/.test(hint) && !/user|email|login/.test(hint)) {
      return false;
    }
    return /user|email|login|identifier|account|phone|member/.test(hint);
  };

  const findLoginPair = (anchor) => {
    const scope = (anchor && anchor.closest("form")) || document;
    const inputs = [...scope.querySelectorAll("input")].filter(isVisible);
    const pwInputs = inputs.filter((i) => i.type === "password");
    const pw = (anchor && isPasswordInput(anchor) ? anchor : pwInputs[0]) || null;
    if (!pw) {
      // Single-step username page (only if it clearly looks like a login/email field inside a form)
      if (anchor && isUsernameInput(anchor) && anchor.closest("form")) {
        return { user: anchor, pw: null, isNew: false };
      }
      return null;
    }
    const pwIdx = inputs.indexOf(pw);
    let user = null;
    for (let i = pwIdx - 1; i >= 0; i--) {
      const cand = inputs[i];
      if (/^(text|email|tel)$/i.test(cand.type || "text")) {
        user = cand;
        break;
      }
    }
    if (!user) user = inputs.find(isUsernameInput) || null;
    const ac = `${pw.autocomplete} ${pw.name} ${pw.id}`.toLowerCase();
    const isNew = /new-password|signup|register|create/.test(ac) || pwInputs.length >= 2;
    return { user, pw, isNew };
  };

  let activeInput = null;
  let lastSubmittedKey = "";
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
      if (e.target instanceof HTMLInputElement) reportFocus(e.target);
    },
    true,
  );

  document.addEventListener(
    "click",
    (e) => {
      if (e.target instanceof HTMLInputElement && document.activeElement === e.target) {
        reportFocus(e.target);
      }
    },
    true,
  );

  document.addEventListener(
    "focusout",
    () => {
      if (!document.hasFocus()) return;
      setTimeout(() => {
        if (!document.hasFocus()) return;
        const cur = document.activeElement;
        if (!(cur instanceof HTMLInputElement) || !findLoginPair(cur)) {
          post({ miragePw: "blur" });
        }
      }, 140);
    },
    true,
  );

  window.addEventListener("scroll", () => activeInput && document.activeElement === activeInput && post({ miragePw: "blur" }), {
    passive: true,
    capture: true,
  });

  const captureCredentials = (root) => {
    const scope = root || document;
    const pws = [...scope.querySelectorAll('input[type="password"]')].filter((i) => i.value && i.value.length > 0);
    if (!pws.length) return;
    // Prefer the new password if changing/registering, otherwise the primary password input.
    const pw = pws[pws.length > 1 ? 1 : 0];
    const pair = findLoginPair(pw);
    const username = pair && pair.user ? pair.user.value.trim() : "";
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
      captureCredentials(e.target instanceof HTMLElement ? e.target : document);
    },
    true,
  );

  document.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
        captureCredentials(e.target.closest("form") || document);
      }
    },
    true,
  );

  document.addEventListener(
    "click",
    (e) => {
      const btn = e.target instanceof Element ? e.target.closest('button, input[type="submit"], [role="button"]') : null;
      if (btn) captureCredentials(btn.closest("form") || document);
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
      const target =
        (activeInput && activeInput.isConnected ? activeInput : null) ||
        (document.activeElement instanceof HTMLInputElement ? document.activeElement : null) ||
        document.querySelector('input[type="password"]');
      const pair = findLoginPair(target);
      if (!pair) return false;
      if (generatedOnly) {
        if (pair.pw) {
          const allPws = [...((pair.pw.closest("form") || document).querySelectorAll('input[type="password"]'))].filter(isVisible);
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
