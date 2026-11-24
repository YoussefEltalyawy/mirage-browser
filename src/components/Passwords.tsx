import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, passwordOp, type SavedCredential } from "../ipc";
import {
  activeTab,
  autofill,
  commandOpen,
  openSettings,
  pwPrompt,
  setAutofill,
  settingsOpen,
  siteLogins,
  state,
  vault,
} from "../store";
import { showToast } from "../toast";
import {
  IconClose,
  IconCopy,
  IconEdit,
  IconEye,
  IconEyeOff,
  IconKey,
  IconPlus,
  IconReload,
  IconSearch,
  IconSparkle,
  IconTrash,
} from "./icons";
import { openMenuAt, type MenuItem } from "./Menu";

const [revealedMap, setRevealedMap] = createSignal<Record<number, string>>({});
const [generatedPw, setGeneratedPw] = createSignal("");
let editRevealCb: ((pw: string) => void) | null = null;

/** Global listeners for password reveal/copy/import/export events (mounted once in App). */
export function usePasswordEvents() {
  onCleanup(
    on("pwRevealed", (m) => {
      if (m.purpose === "copy") {
        navigator.clipboard.writeText(m.password).then(
          () => showToast("Password copied to clipboard"),
          () => showToast("Couldn't copy password"),
        );
        return;
      }
      if (m.purpose === "edit") {
        editRevealCb?.(m.password);
        editRevealCb = null;
        return;
      }
      setRevealedMap((prev) => ({ ...prev, [m.id]: m.password }));
      setTimeout(() => {
        setRevealedMap((prev) => {
          if (!(m.id in prev)) return prev;
          const next = { ...prev };
          delete next[m.id];
          return next;
        });
      }, 25000);
    }),
  );
  onCleanup(on("pwGenerated", (m) => setGeneratedPw(m.password)));
  onCleanup(
    on("pwImported", (m) =>
      showToast(m.count > 0 ? `Imported ${m.count} password${m.count === 1 ? "" : "s"}` : "No passwords found in CSV"),
    ),
  );
  onCleanup(on("pwExported", () => showToast("Exported passwords to CSV")));

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && autofill()) {
      setAutofill(null);
      passwordOp("dismissAutofill");
    }
  };
  const onUiPointerDown = (e: PointerEvent) => {
    if (!autofill()) return;
    const el = e.target instanceof Element ? e.target.closest(".autofill-pop") : null;
    if (!el) {
      setAutofill(null);
      passwordOp("dismissAutofill");
    }
  };
  window.addEventListener("keydown", onKey);
  window.addEventListener("pointerdown", onUiPointerDown, true);
  onCleanup(() => {
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("pointerdown", onUiPointerDown, true);
  });
}

/** Floating Autofill Popover anchored directly beneath the focused login input in the page. */
export function AutofillPopover() {
  const pos = createMemo(() => {
    const a = autofill();
    if (!a || settingsOpen() || commandOpen()) return null;
    const w = a.width ?? 240;
    const itemCount = (a.items?.length ?? 0) + (a.suggest ? 1 : 0);
    const estH = itemCount * 42 + 38;
    const left = Math.max(10, Math.min(a.x ?? 100, window.innerWidth - w - 12));
    let top = a.y ?? 120;
    if (top + estH > window.innerHeight - 12 && a.inputTop != null) {
      top = Math.max(44, a.inputTop - estH - 6);
    }
    return { left, top, width: w, items: a.items ?? [], suggest: !!a.suggest };
  });

  return (
    <Show when={Boolean(pos())}>
      <div
        class="autofill-pop"
        data-overlay
        style={{ left: `${pos()!.left}px`, top: `${pos()!.top}px`, width: `${pos()!.width}px` }}
      >
        <For each={pos()?.items ?? []}>
          {(item) => (
            <button
              type="button"
              class="af-item"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                setAutofill(null);
                passwordOp("autofill", { id: item.id });
              }}
            >
              <span class="af-badge"><IconKey /></span>
              <span class="af-meta">
                <strong>{item.username || "Saved password"}</strong>
                <span>{item.host} · ••••••••</span>
              </span>
            </button>
          )}
        </For>

        <Show when={pos()?.suggest}>
          <button
            type="button"
            class="af-item suggest"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              setAutofill(null);
              passwordOp("fillGenerated");
            }}
          >
            <span class="af-badge accent"><IconSparkle /></span>
            <span class="af-meta">
              <strong>Suggest strong password</strong>
              <span>Generate & save to Mirage vault</span>
            </span>
          </button>
        </Show>

        <div class="af-foot">
          <button
            type="button"
            class="af-manage"
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              setAutofill(null);
              passwordOp("dismissAutofill");
              openSettings("passwords");
            }}
          >
            Manage passwords…
          </button>
        </div>
      </div>
    </Show>
  );
}

/** Non-intrusive top-right prompt offering to Save or Update a submitted login. */
export function PasswordPrompt() {
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [showPw, setShowPw] = createSignal(false);

  createEffect(() => {
    const p = pwPrompt();
    if (p) {
      setUsername(p.username ?? "");
      setPassword(p.password ?? "");
      setShowPw(false);
    }
  });

  const save = (e?: Event) => {
    e?.preventDefault();
    const isUpdate = !!pwPrompt()?.update;
    passwordOp("promptSave", { username: username().trim(), password: password() });
    showToast(isUpdate ? "Password updated" : "Password saved");
    act({ type: "focusContent" });
  };

  return (
    <Show when={pwPrompt() && !commandOpen() ? pwPrompt() : null}>
      {(p) => (
        <form class="pw-prompt" data-overlay onSubmit={save}>
          <div class="pw-prompt-head">
            <span class="pw-prompt-icon"><IconKey /></span>
            <div class="pw-prompt-titles">
              <strong>{p().update ? "Update password?" : "Save password?"}</strong>
              <span>{p().host}</span>
            </div>
            <button
              type="button"
              class="icon-btn sm"
              title="Dismiss"
              onClick={() => {
                passwordOp("promptDismiss");
                act({ type: "focusContent" });
              }}
            >
              <IconClose />
            </button>
          </div>

          <label class="pw-field">
            <span>Username</span>
            <input
              type="text"
              spellcheck={false}
              autocomplete="off"
              placeholder="Username or email"
              value={username()}
              onInput={(e) => setUsername(e.currentTarget.value)}
            />
          </label>

          <label class="pw-field">
            <span>Password</span>
            <div class="pw-input-wrap">
              <input
                type={showPw() ? "text" : "password"}
                spellcheck={false}
                autocomplete="off"
                value={password()}
                onInput={(e) => setPassword(e.currentTarget.value)}
              />
              <button
                type="button"
                class="pw-eye"
                title={showPw() ? "Hide password" : "Show password"}
                onClick={() => setShowPw(!showPw())}
              >
                <Show when={showPw()} fallback={<IconEye />}><IconEyeOff /></Show>
              </button>
            </div>
          </label>

          <div class="pw-prompt-actions">
            <button
              type="button"
              class="btn"
              title={`Never save passwords for ${p().host}`}
              onClick={() => {
                passwordOp("promptNever");
                showToast(`Won't ask for ${p().host}`);
                act({ type: "focusContent" });
              }}
            >
              Never
            </button>
            <div class="pw-spacer" />
            <button type="submit" class="btn primary">
              {p().update ? "Update" : "Save"}
            </button>
          </div>
        </form>
      )}
    </Show>
  );
}

/** Key indicator inside the Omnibox when the current site has saved logins. */
export function OmniboxKeyButton() {
  const logins = siteLogins;
  const visible = () => logins().length > 0;

  const openMenu = (e: MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const list = logins();
    const host = list[0]?.host ?? activeTab()?.url ?? "";
    const items: MenuItem[] = [{ heading: `Saved logins · ${host}` }];
    for (const c of list) {
      const label = c.username || "Saved login";
      items.push({
        label: `Fill ${label}`,
        hint: "Autofill",
        onSelect: () => passwordOp("autofill", { id: c.id }),
      });
      items.push({
        label: `Copy password${c.username ? ` (${c.username})` : ""}`,
        onSelect: () => passwordOp("reveal", { id: c.id, purpose: "copy" }),
      });
    }
    items.push({ separator: true });
    items.push({
      label: "Suggest strong password",
      onSelect: () => passwordOp("fillGenerated"),
    });
    items.push({
      label: "Manage passwords…",
      onSelect: () => openSettings("passwords"),
    });
    openMenuAt(Math.max(8, r.right - 220), r.bottom + 6, items);
  };

  return (
    <Show when={visible()}>
      <button
        type="button"
        class="omni-key"
        title={`Saved passwords (${logins().length})`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={openMenu}
      >
        <IconKey />
      </button>
    </Show>
  );
}

/** Full-featured Passwords section inside Mirage Settings. */
export function PasswordsSettings(p: { onClose: () => void }) {
  const [query, setQuery] = createSignal("");
  const [adding, setAdding] = createSignal(false);
  const [editingId, setEditingId] = createSignal<number | null>(null);
  const [site, setSite] = createSignal("");
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [showFormPw, setShowFormPw] = createSignal(false);

  const [genLen, setGenLen] = createSignal(20);
  const [genSymbols, setGenSymbols] = createSignal(true);

  const regenerate = (len = genLen(), sym = genSymbols()) => {
    passwordOp("generate", { length: len, symbols: sym });
  };
  if (!generatedPw()) regenerate(20, true);

  const filtered = createMemo<SavedCredential[]>(() => {
    const q = query().trim().toLowerCase();
    const all = [...vault().items].sort((a, b) => a.host.localeCompare(b.host) || a.username.localeCompare(b.username));
    if (!q) return all;
    return all.filter((c) => c.host.toLowerCase().includes(q) || c.username.toLowerCase().includes(q) || c.origin.toLowerCase().includes(q));
  });

  const startAdd = () => {
    setEditingId(null);
    const curUrl = activeTab()?.url ?? "";
    setSite(curUrl.startsWith("http") ? curUrl : "");
    setUsername("");
    setPassword("");
    setShowFormPw(false);
    setAdding(true);
  };

  const startEdit = (c: SavedCredential) => {
    setAdding(false);
    setEditingId(c.id);
    setSite(c.origin);
    setUsername(c.username);
    setPassword("");
    setShowFormPw(false);
    editRevealCb = (pw) => setPassword(pw);
    passwordOp("reveal", { id: c.id, purpose: "edit" });
  };

  const cancelForm = () => {
    setAdding(false);
    setEditingId(null);
    editRevealCb = null;
  };

  const submitForm = (e: Event) => {
    e.preventDefault();
    if (!site().trim() || !password()) return;
    const editId = editingId();
    if (editId != null) {
      passwordOp("update", { id: editId, site: site().trim(), username: username().trim(), password: password() });
      showToast("Password updated");
    } else {
      passwordOp("add", { site: site().trim(), username: username().trim(), password: password() });
      showToast("Password saved to vault");
    }
    cancelForm();
  };

  const toggleRevealRow = (id: number) => {
    if (revealedMap()[id] != null) {
      setRevealedMap((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
    } else {
      passwordOp("reveal", { id, purpose: "view" });
    }
  };

  return (
    <>
      <div class="st-header">
        <div>
          <h1 class="st-title">Passwords</h1>
          <p class="st-desc">Encrypted on your device with Windows DPAPI. Plaintext never leaves your account.</p>
        </div>
        <div class="pw-header-btns">
          <button class="btn" onClick={() => passwordOp("importCsv")}>Import CSV</button>
          <Show when={vault().items.length > 0}>
            <button class="btn" onClick={() => passwordOp("exportCsv")}>Export CSV</button>
          </Show>
          <button class="btn primary" onClick={startAdd}>
            <IconPlus /> Add Password
          </button>
          <Show when={activeTab()}>
            <button class="icon-btn" title="Close settings (Esc)" onClick={p.onClose}><IconClose /></button>
          </Show>
        </div>
      </div>

      <section class="st-card">
        <div class="st-row-between">
          <div>
            <h2>Offer to Save Passwords</h2>
            <p class="st-sub">Prompt to save or update credentials when you sign in to websites.</p>
          </div>
          <button
            type="button"
            class="pw-switch"
            role="switch"
            aria-checked={state.settings.savePasswords}
            classList={{ on: state.settings.savePasswords }}
            onClick={() => act({ type: "updateSettings", patch: { savePasswords: !state.settings.savePasswords } })}
          >
            <span class="pw-switch-knob" />
          </button>
        </div>
      </section>

      <Show when={adding() || editingId() != null}>
        <form class="st-card pw-edit-card" onSubmit={submitForm}>
          <div class="st-row-between">
            <h2>{editingId() != null ? "Edit Saved Login" : "Add Password"}</h2>
            <button type="button" class="icon-btn sm" onClick={cancelForm}><IconClose /></button>
          </div>
          <div class="pw-form-grid">
            <label class="pw-field">
              <span>Website</span>
              <input
                type="text"
                required
                placeholder="https://github.com"
                value={site()}
                onInput={(e) => setSite(e.currentTarget.value)}
              />
            </label>
            <label class="pw-field">
              <span>Username or Email</span>
              <input
                type="text"
                placeholder="alice@example.com"
                value={username()}
                onInput={(e) => setUsername(e.currentTarget.value)}
              />
            </label>
            <label class="pw-field full">
              <span>Password</span>
              <div class="pw-form-pw-row">
                <div class="pw-input-wrap">
                  <input
                    type={showFormPw() ? "text" : "password"}
                    required
                    placeholder="Password"
                    value={password()}
                    onInput={(e) => setPassword(e.currentTarget.value)}
                  />
                  <button type="button" class="pw-eye" onClick={() => setShowFormPw(!showFormPw())}>
                    <Show when={showFormPw()} fallback={<IconEye />}><IconEyeOff /></Show>
                  </button>
                </div>
                <button
                  type="button"
                  class="btn"
                  onClick={() => {
                    const g = generatedPw();
                    if (g) {
                      setPassword(g);
                      setShowFormPw(true);
                    }
                    regenerate();
                  }}
                >
                  <IconSparkle /> Use Strong
                </button>
              </div>
            </label>
          </div>
          <div class="pw-form-foot">
            <button type="button" class="btn" onClick={cancelForm}>Cancel</button>
            <button type="submit" class="btn primary">{editingId() != null ? "Save Changes" : "Save Password"}</button>
          </div>
        </form>
      </Show>

      <section class="st-card">
        <div class="st-card-head">
          <h2>Password Generator</h2>
          <p>Cryptographically random passwords via Windows CNG (`BCryptGenRandom`).</p>
        </div>
        <div class="pw-gen-box">
          <code class="pw-gen-output">{generatedPw() || "••••••••••••••••••••"}</code>
          <button type="button" class="icon-btn" title="Generate another" onClick={() => regenerate()}>
            <IconReload />
          </button>
          <button
            type="button"
            class="btn"
            onClick={() =>
              navigator.clipboard.writeText(generatedPw()).then(() => showToast("Generated password copied"))
            }
          >
            <IconCopy /> Copy
          </button>
        </div>
        <div class="pw-gen-controls">
          <div class="st-slider-row" style={{ flex: "1" }}>
            <span>Length</span>
            <input
              class="range"
              type="range"
              min="10"
              max="40"
              value={genLen()}
              onInput={(e) => {
                const n = Number(e.currentTarget.value);
                setGenLen(n);
                regenerate(n, genSymbols());
              }}
            />
            <span class="st-val">{genLen()}</span>
          </div>
          <label class="pw-check">
            <input
              type="checkbox"
              checked={genSymbols()}
              onChange={(e) => {
                const s = e.currentTarget.checked;
                setGenSymbols(s);
                regenerate(genLen(), s);
              }}
            />
            <span>Symbols (!@#$)</span>
          </label>
        </div>
      </section>

      <section class="st-card">
        <div class="pw-vault-head">
          <h2>Saved Logins ({vault().items.length})</h2>
          <Show when={vault().items.length > 0}>
            <div class="pw-search">
              <IconSearch />
              <input
                type="text"
                placeholder="Search sites or usernames…"
                value={query()}
                onInput={(e) => setQuery(e.currentTarget.value)}
              />
            </div>
          </Show>
        </div>

        <Show
          when={filtered().length > 0}
          fallback={
            <div class="st-empty-ext">
              <p>{vault().items.length === 0 ? "No saved passwords yet. Sign in to any website or click Add Password." : "No matching logins."}</p>
            </div>
          }
        >
          <div class="pw-list">
            <For each={filtered()}>
              {(c) => {
                const shown = () => revealedMap()[c.id];
                return (
                  <div class="pw-row">
                    <div class="pw-monogram">{(c.host[0] || "?").toUpperCase()}</div>
                    <div class="pw-info">
                      <button
                        type="button"
                        class="pw-site-link"
                        title={`Open ${c.origin}`}
                        onClick={() => {
                          p.onClose();
                          act({ type: "newTab", url: c.origin });
                        }}
                      >
                        {c.host}
                      </button>
                      <button
                        type="button"
                        class="pw-user-copy"
                        title="Click to copy username"
                        onClick={() => {
                          if (!c.username) return;
                          navigator.clipboard.writeText(c.username).then(() => showToast("Username copied"));
                        }}
                      >
                        {c.username || "(No username)"}
                      </button>
                    </div>

                    <code class="pw-secret" classList={{ revealed: shown() != null }}>
                      {shown() ?? "••••••••••••"}
                    </code>

                    <div class="pw-actions">
                      <button
                        type="button"
                        class="icon-btn"
                        title={shown() != null ? "Hide password" : "Show password"}
                        onClick={() => toggleRevealRow(c.id)}
                      >
                        <Show when={shown() != null} fallback={<IconEye />}><IconEyeOff /></Show>
                      </button>
                      <button
                        type="button"
                        class="icon-btn"
                        title="Copy password"
                        onClick={() => passwordOp("reveal", { id: c.id, purpose: "copy" })}
                      >
                        <IconCopy />
                      </button>
                      <button
                        type="button"
                        class="icon-btn"
                        title="Edit login"
                        onClick={() => startEdit(c)}
                      >
                        <IconEdit />
                      </button>
                      <button
                        type="button"
                        class="icon-btn danger-icon"
                        title="Delete password"
                        onClick={() => {
                          passwordOp("remove", { id: c.id });
                          showToast(`Removed login for ${c.host}`);
                        }}
                      >
                        <IconTrash />
                      </button>
                    </div>
                  </div>
                );
              }}
            </For>
          </div>
        </Show>
      </section>

      <Show when={vault().neverSave.length > 0}>
        <section class="st-card">
          <div class="st-card-head">
            <h2>Never Saved Sites</h2>
            <p>Mirage won't offer to save passwords on these websites.</p>
          </div>
          <div class="pw-never-list">
            <For each={vault().neverSave}>
              {(host) => (
                <div class="pw-never-chip">
                  <span>{host}</span>
                  <button
                    type="button"
                    title="Allow saving on this site"
                    onClick={() => passwordOp("allowHost", { host })}
                  >
                    <IconClose />
                  </button>
                </div>
              )}
            </For>
          </div>
        </section>
      </Show>
    </>
  );
}
