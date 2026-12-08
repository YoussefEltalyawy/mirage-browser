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
  IconSparkle,
  IconTrash,
} from "./icons";
import { openMenuAt, type MenuItem } from "./Menu";
import { Button, Group, IconButton, Row, SearchField, Slider, Switch, TextInput, useInlineConfirm } from "./ui";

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
    if (!a || (a.tab != null && activeTab()?.id !== a.tab) || settingsOpen() || commandOpen()) return null;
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

/** Full-featured Passwords section inside Mirage Settings (Ask-style rows). */
export function PasswordsSettings() {
  const [query, setQuery] = createSignal("");
  const [adding, setAdding] = createSignal(false);
  const [editingId, setEditingId] = createSignal<number | null>(null);
  const [site, setSite] = createSignal("");
  const [username, setUsername] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [showFormPw, setShowFormPw] = createSignal(false);
  const delCf = useInlineConfirm();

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

  const submitForm = () => {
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

  const overflowMenu = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openMenuAt(r.right - 200, r.bottom + 6, [
      { label: "Import CSV…", onSelect: () => passwordOp("importCsv") },
      { label: "Export CSV…", disabled: vault().items.length === 0, onSelect: () => passwordOp("exportCsv") },
    ]);
  };

  const strength = () => (genLen() >= 20 && genSymbols() ? "Very strong" : genLen() >= 14 ? "Strong" : "Weak");

  return (
    <>
      <Group>
        <Row label="Offer to save passwords" desc="Prompt to save or update credentials when you sign in to websites.">
          <Switch
            checked={state.settings.savePasswords}
            onChange={(v) => act({ type: "updateSettings", patch: { savePasswords: v } })}
            label="Offer to save passwords"
          />
        </Row>
      </Group>

      <Show when={adding() || editingId() != null}>
        <Group
          title={editingId() != null ? "Edit login" : "New login"}
          note={
            <span style={{ display: "inline-flex", gap: "6px", "margin-top": "6px" }}>
              <Button variant="ghost" onClick={cancelForm}>Cancel</Button>
              <Button variant="primary" disabled={!site().trim() || !password()} onClick={submitForm}>
                {editingId() != null ? "Save changes" : "Save password"}
              </Button>
            </span>
          }
        >
          <Row label="Website">
            <TextInput value={site()} onInput={setSite} placeholder="https://github.com" />
          </Row>
          <Row label="Username or email">
            <TextInput value={username()} onInput={setUsername} placeholder="alice@example.com" />
          </Row>
          <Row label="Password">
            <TextInput value={password()} onInput={setPassword} type={showFormPw() ? "text" : "password"} placeholder="Password" />
            <IconButton title={showFormPw() ? "Hide password" : "Show password"} onClick={() => setShowFormPw(!showFormPw())}>
              <Show when={showFormPw()} fallback={<IconEye />}><IconEyeOff /></Show>
            </IconButton>
            <Button
              variant="ghost"
              onClick={() => {
                const g = generatedPw();
                if (g) {
                  setPassword(g);
                  setShowFormPw(true);
                }
                regenerate();
              }}
            >
              Generate
            </Button>
          </Row>
        </Group>
      </Show>

      <Group
        title="Saved logins"
        actions={
          <>
            <SearchField value={query()} onInput={setQuery} placeholder="Search" width={200} />
            <Button icon={<IconPlus />} onClick={startAdd}>Add</Button>
            <IconButton title="More" onClick={overflowMenu}>
              <svg width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><circle cx="4" cy="8" r="1.2" /><circle cx="8" cy="8" r="1.2" /><circle cx="12" cy="8" r="1.2" /></svg>
            </IconButton>
          </>
        }
      >
        <Show
          when={filtered().length > 0}
          fallback={
            <Row
              label={vault().items.length === 0 ? "No saved passwords yet" : "No matching logins"}
              desc={vault().items.length === 0 ? "Sign in to any website, or click Add." : undefined}
            />
          }
        >
          <For each={filtered()}>
            {(c) => {
              const shown = () => revealedMap()[c.id];
              const key = `del-${c.id}`;
              return (
                <Row
                  label={c.host}
                  desc={
                    delCf.armedKey() === key ? (
                      <span class="m-confirm-text">Delete the login for {c.host}?</span>
                    ) : (
                      c.username || undefined
                    )
                  }
                  icon={<span class="m-monogram">{(c.host[0] || "?").toUpperCase()}</span>}
                >
                  <Show
                    when={delCf.armedKey() !== key}
                    fallback={
                      <>
                        <Button variant="ghost" onClick={() => delCf.cancel()}>Cancel</Button>
                        <Button
                          variant="danger"
                          onClick={() => {
                            delCf.cancel();
                            passwordOp("remove", { id: c.id });
                            showToast(`Removed login for ${c.host}`);
                          }}
                        >
                          Delete
                        </Button>
                      </>
                    }
                  >
                    <code class="m-mono-val">{shown() ?? "••••••••••"}</code>
                    <span class="m-row-actions">
                      <IconButton title={shown() != null ? "Hide password" : "Show password"} onClick={() => toggleRevealRow(c.id)}>
                        <Show when={shown() != null} fallback={<IconEye />}><IconEyeOff /></Show>
                      </IconButton>
                      <IconButton title="Copy password" onClick={() => passwordOp("reveal", { id: c.id, purpose: "copy" })}>
                        <IconCopy />
                      </IconButton>
                      <IconButton title="Edit login" onClick={() => startEdit(c)}>
                        <IconEdit />
                      </IconButton>
                      <IconButton title="Delete password" onClick={() => delCf.arm(key, () => {})}>
                        <IconTrash />
                      </IconButton>
                    </span>
                  </Show>
                </Row>
              );
            }}
          </For>
        </Show>
      </Group>

      <Show when={vault().neverSave.length > 0}>
        <Group title="Never saved" note="Mirage won't offer to save passwords on these websites.">
          <For each={vault().neverSave}>
            {(host) => (
              <Row label={host}>
                <Button variant="ghost" onClick={() => passwordOp("allowHost", { host })}>Remove</Button>
              </Row>
            )}
          </For>
        </Group>
      </Show>

      <Group title="Password generator" note="Cryptographically random, via Windows CNG (BCryptGenRandom).">
        <Row label="Generated password" desc={strength()}>
          <code class="m-mono-val" style={{ "font-size": "13px", color: "var(--m-text)", "user-select": "all" }}>
            {generatedPw() || "••••••••••••••••"}
          </code>
          <IconButton title="Generate another" onClick={() => regenerate()}>
            <IconReload />
          </IconButton>
          <IconButton title="Copy" onClick={() => navigator.clipboard.writeText(generatedPw()).then(() => showToast("Generated password copied"))}>
            <IconCopy />
          </IconButton>
        </Row>
        <Row label="Length">
          <span class="m-mono-val">{genLen()}</span>
          <Slider
            min={10}
            max={40}
            value={genLen()}
            ariaLabel="Password length"
            onInput={(n) => {
              setGenLen(n);
              regenerate(n, genSymbols());
            }}
          />
        </Row>
        <Row label="Symbols" desc="Include !@#$ and other symbols.">
          <Switch
            checked={genSymbols()}
            onChange={(v) => {
              setGenSymbols(v);
              regenerate(genLen(), v);
            }}
            label="Symbols"
          />
        </Row>
      </Group>
    </>
  );
}
