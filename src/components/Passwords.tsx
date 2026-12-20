import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { act, on, passwordOp, type SavedCredential } from "../ipc";
import {
  activeTab,
  autofill,
  commandOpen,
  currentProfileKey,
  openSettings,
  pwPrompt,
  setAutofill,
  settingsOpen,
  siteLogins,
  state,
  vault,
  vaultProfileName,
  windowActive,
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
  IconUser,
} from "./icons";
import { openMenuAt, type MenuItem } from "./Menu";
import { Button, Group, IconButton, Row, Slider, Switch, useInlineConfirm } from "./ui";
import { ManagerSearch } from "./ManagerSearch";
import { matchesQuery, webSite } from "../managerUtils";

let nextReveal = 0;

async function copyValue(value: string, label: string) {
  try {
    await navigator.clipboard.writeText(value);
    showToast(label + " copied");
  } catch {
    showToast("Couldn't copy " + label.toLowerCase());
  }
}

/** Global listeners for password reveal/copy/import/export events (mounted once in App). */
export function usePasswordEvents() {
  onCleanup(
    on("pwRevealed", (m) => {
      if (m.purpose === "copy") {
        void copyValue(m.password, "Password");
      }
    }),
  );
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
  const [viewport, setViewport] = createSignal({ width: window.innerWidth, height: window.innerHeight });
  const resize = () => setViewport({ width: window.innerWidth, height: window.innerHeight });
  window.addEventListener("resize", resize);
  onCleanup(() => window.removeEventListener("resize", resize));
  const pos = createMemo(() => {
    const a = autofill();
    if (!a || (a.tab != null && activeTab()?.id !== a.tab) || settingsOpen() || commandOpen()) return null;
    const { width, height } = viewport();
    const w = Math.min(width - 24, Math.max(240, a.width ?? 240));
    const itemCount = (a.items?.length ?? 0) + (a.suggest ? 1 : 0);
    const estH = Math.min(itemCount * 48 + 44, 330);
    const left = Math.max(10, Math.min(a.x ?? 100, width - w - 12));
    const below = a.y ?? 120;
    const above = (a.inputTop ?? 44) - 6;
    const flip = below + estH > height - 12 && above - 44 > height - 12 - below;
    const available = flip ? above - 44 : height - 12 - below;
    const maxHeight = Math.max(80, Math.min(330, available));
    const top = Math.max(44, Math.min(height - 12 - maxHeight, flip ? above - Math.min(estH, maxHeight) : below));
    return { left, top, maxHeight, width: w, items: a.items ?? [], suggest: !!a.suggest };
  });

  return (
    <Show when={Boolean(pos())}>
      <div
        class="autofill-pop"
        data-overlay
        role="group"
        aria-label="Autofill options"
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          const buttons = [...e.currentTarget.querySelectorAll("button")];
          const index = buttons.indexOf(e.target as HTMLButtonElement);
          buttons[(index + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length]?.focus();
        }}
        style={{ "max-height": pos()!.maxHeight + "px", left: `${pos()!.left}px`, top: `${pos()!.top}px`, width: `${pos()!.width}px` }}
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
              <span>Fill and review before saving</span>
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
    setUsername(p?.username ?? "");
    setPassword(p?.password ?? "");
    setShowPw(false);
  });

  createEffect(() => {
    if (!windowActive() || commandOpen()) setShowPw(false);
  });

  const save = (e?: Event) => {
    e?.preventDefault();
    if (!password()) return;
    const isUpdate = !!pwPrompt()?.update;
    passwordOp("promptSave", { username: username().trim(), password: password() });
    showToast(isUpdate ? "Password updated" : "Password saved");
    act({ type: "focusContent" });
  };

  return (
    <Show when={pwPrompt() && !commandOpen() ? pwPrompt() : null}>
      {(p) => (
        <form class="pw-prompt" aria-label="Save login" data-overlay onSubmit={save} onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          passwordOp("promptDismiss");
          act({ type: "focusContent" });
        }}>
          <div class="pw-prompt-head">
            <span class="pw-prompt-icon"><IconKey /></span>
            <div class="pw-prompt-titles">
              <strong>{p().update ? "Update password?" : "Save password?"}</strong>
              <span dir="ltr">{p().origin || p().host}</span>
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

          <div class="page-prompt-subtitle">Save on this device in <bdi>{vaultProfileName()}</bdi>.</div>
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
            <button type="submit" class="btn primary" disabled={!password()}>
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
  const delCf = useInlineConfirm(15000);
  const [exporting, setExporting] = createSignal(false);
  const [genLen, setGenLen] = createSignal(20);
  const [genSymbols, setGenSymbols] = createSignal(true);
  const [generatedPw, setGeneratedPw] = createSignal("");
  const [generating, setGenerating] = createSignal(false);
  const [revealed, setRevealed] = createSignal<{ id: number; password: string } | null>(null);
  let request: { id: number; purpose: string } | undefined;
  let revealTimer: ReturnType<typeof setTimeout>;
  let generateForEditor = false;
  let generateTimer: ReturnType<typeof setTimeout>;
  const [saving, setSaving] = createSignal(false);
  let saveTimer: ReturnType<typeof setTimeout>;
  let search!: HTMLInputElement;
  let editor!: HTMLFormElement;

  const hide = () => {
    request = undefined;
    clearTimeout(revealTimer);
    setRevealed(null);
    setShowFormPw(false);
  };
  const clearGenerated = () => {
    clearTimeout(generateTimer);
    generateForEditor = false;
    setGenerating(false);
    setGeneratedPw("");
  };
  const cancelForm = () => {
    clearTimeout(saveTimer);
    setSaving(false);
    if (generateForEditor) clearGenerated();
    setAdding(false);
    setEditingId(null);
    setPassword("");
    setSite("");
    setUsername("");
    hide();
  };

  // The host echoes purpose. Only this instance may consume its latest request.
  const toggleRevealRow = (id: number) => {
    const wasVisible = revealed()?.id === id || request?.id === id;
    hide();
    if (wasVisible) return;
    request = { id, purpose: "view-" + ++nextReveal };
    passwordOp("reveal", request);
    revealTimer = setTimeout(hide, 25000);
  };
  onCleanup(on("pwRevealed", (m) => {
    if (request?.purpose !== m.purpose || request.id !== m.id) return;
    request = undefined;
    setRevealed({ id: m.id, password: m.password });
  }));
  const generate = (forEditor = false) => {
    clearGenerated();
    generateForEditor = forEditor;
    setGenerating(true);
    generateTimer = setTimeout(() => {
      clearGenerated();
      showToast("Couldn't generate a password. Try again.");
    }, 5000);
    passwordOp("generate", { length: genLen(), symbols: genSymbols() });
  };
  onCleanup(on("pwGenerated", (m) => {
    if (!generating()) return;
    if (generateForEditor) {
      setShowFormPw(false);
      setPassword(m.password);
      clearGenerated();
      return;
    }
    clearGenerated();
    setGeneratedPw(m.password);
    generateTimer = setTimeout(clearGenerated, 60000);
  }));
  onCleanup(() => {
    clearTimeout(saveTimer);
    clearTimeout(revealTimer);
    clearTimeout(generateTimer);
  });
  createEffect(() => {
    currentProfileKey();
    cancelForm();
    clearGenerated();
    setExporting(false);
    delCf.cancel();
    setQuery("");
  });
  createEffect(() => {
    activeTab()?.id;
    if (!windowActive() || commandOpen()) setExporting(false);
    hide();
    clearGenerated();
  });
  createEffect(() => {
    vault().items;
    hide();
  });

  const filtered = createMemo(() => vault().items
    .filter((c) => matchesQuery(query(), c.origin, c.username))
    .sort((a, b) => a.host.localeCompare(b.host) || a.username.localeCompare(b.username)));
  const startForm = (login?: SavedCredential) => {
    hide();
    delCf.cancel();
    setExporting(false);
    setSite(login?.origin ?? "");
    setUsername(login?.username ?? "");
    setPassword("");
    setEditingId(login?.id ?? null);
    setAdding(!login);
    requestAnimationFrame(() => editor?.querySelector("input")?.focus());
  };
  const website = createMemo(() => webSite(site()));
  const error = createMemo(() => {
    if (!site().trim()) return "";
    const parsed = website();
    if (!parsed) return "Enter a domain or an HTTP or HTTPS address.";
    const host = parsed.hostname.replace(/^www\./, "");
    if (vault().items.some((c) => c.id !== editingId() && c.host === host &&
      c.username.toLowerCase() === username().trim().toLowerCase())) {
      return "This login already exists. Edit it in Saved logins.";
    }
    return "";
  });
  const canSave = () => !saving() && !generating() && !!website() && !error() && (!!password() || editingId() != null);
  const submitForm = (e: Event) => {
    e.preventDefault();
    if (!canSave()) return;
    const id = editingId();
    // Native update preserves the existing password when this field is absent.
    const fields = {
      site: website()!.origin,
      username: username().trim(),
      ...(password() && { password: password() }),
    };
    setSaving(true);
    saveTimer = setTimeout(() => {
      setSaving(false);
      showToast("Couldn't confirm the login was saved. Try again.");
    }, 5000);
    if (id != null) passwordOp("update", { id, ...fields });
    else passwordOp("add", fields);
  };
  onCleanup(on("passwords", (m) => {
    if (!saving() || (m.profile != null && m.profile !== (currentProfileKey() ?? ""))) return;
    const id = editingId();
    if (!m.vault.items.some((item) => (id == null || item.id === id)
      && item.origin === website()?.origin && item.username === username().trim())) return;
    cancelForm();
    setQuery("");
    search.focus();
    showToast(id == null ? "Password saved" : "Login updated");
  }));

  return (
    <>
      <Group>
        <Row label="Offer to save passwords" desc="Prompt to save or update credentials when you sign in.">
          <Switch checked={state.settings.savePasswords} label="Offer to save passwords"
            onChange={(v) => act({ type: "updateSettings", patch: { savePasswords: v } })} />
        </Row>
      </Group>

      <Show when={adding() || editingId() != null}>
        <form class="pw-editor" ref={editor} onSubmit={submitForm} autocomplete="off"
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.stopPropagation();
            cancelForm();
            search.focus();
          }}>
          <fieldset disabled={saving()}>
            <Group title={adding() ? "New login" : "Edit login"}>
              <Row label="Website" desc={website()?.origin}>
                <input class="m-input" aria-label="Website" value={site()} placeholder="example.com"
                  spellcheck={false} onInput={(e) => setSite(e.currentTarget.value)} />
              </Row>
              <Row label="Username or email">
                <input class="m-input" aria-label="Username or email" value={username()} spellcheck={false}
                  onInput={(e) => setUsername(e.currentTarget.value)} />
              </Row>
              <Row label={adding() ? "Password" : "New password"} desc={adding() ? undefined : "Leave blank to keep the current password."}>
                <input class="m-input" aria-label="Password" type={showFormPw() ? "text" : "password"}
                  autocomplete="new-password" value={password()} spellcheck={false}
                  onInput={(e) => { if (generateForEditor) clearGenerated(); setPassword(e.currentTarget.value); }} />
                <IconButton disabled={!password()} title={showFormPw() ? "Hide password" : "Show password"} onClick={() => setShowFormPw(!showFormPw())}>
                  <Show when={showFormPw()} fallback={<IconEye />}><IconEyeOff /></Show>
                </IconButton>
                <Button disabled={generating()} onClick={() => generate(true)}>Generate</Button>
              </Row>
            </Group>
            <Show when={error()}><p class="mgr-error" role="alert">{error()}</p></Show>
            <div class="mgr-tools">
              <Button variant="ghost" onClick={() => { cancelForm(); search.focus(); }}>Cancel</Button>
              <Button variant="primary" type="submit" disabled={!canSave()}>{saving() ? "Saving…" : adding() ? "Save password" : "Save changes"}</Button>
            </div>
          </fieldset>
        </form>
      </Show>

      <Group title="Saved logins" actions={
        <>
          <ManagerSearch value={query()} onInput={(v) => { hide(); delCf.cancel(); setQuery(v); }}
            placeholder="Site or username" ref={(el) => (search = el)} />
          <Button icon={<IconPlus />} disabled={adding() || editingId() != null} onClick={() => startForm()}>Add</Button>
          <Button variant="ghost" onClick={() => passwordOp("importCsv")}>Import CSV…</Button>
          <Button variant="ghost" disabled={!vault().items.length} onClick={() => setExporting(true)}>Export CSV…</Button>
        </>
      }>
        <Show when={exporting()}>
          <Row label="Export all passwords?" desc="Anyone who can open the CSV can read your passwords.">
            <Button variant="ghost" onClick={() => setExporting(false)}>Cancel</Button>
            <Button variant="danger" onClick={() => { setExporting(false); passwordOp("exportCsv"); }}>Export CSV…</Button>
          </Row>
        </Show>
        <For each={filtered()} fallback={
          <Row label={vault().items.length ? "No matching logins" : "No saved passwords yet"}
            desc={vault().items.length ? undefined : "Add a login or import passwords from a CSV."}>
            <Show when={query()}>
              <Button onClick={() => { setQuery(""); search.focus(); }}>Clear search</Button>
            </Show>
          </Row>
        }>
          {(c) => {
            const shown = () => revealed()?.id === c.id;
            const key = "del-" + c.id;
            return (
              <Row label={c.host} desc={c.username || "No username"}
                icon={<span class="m-monogram">{(c.host[0] || "?").toUpperCase()}</span>}>
                <Show when={delCf.armedKey() !== key} fallback={
                  <>
                    <span class="m-confirm-text" role="alert">Delete login?</span>
                    <Button variant="ghost" onClick={delCf.cancel}>Cancel</Button>
                    <Button variant="danger" onClick={() => {
                      delCf.cancel();
                      passwordOp("remove", { id: c.id });
                      search.focus();
                    }}>Delete</Button>
                  </>
                }>
                  <Show when={shown()}><code class="m-mono-val pw-secret">{revealed()?.password}</code></Show>
                  <span class="pw-actions" role="group" aria-label={c.host + " " + c.username}>
                    <Show when={c.username}>
                      <IconButton title="Copy username" onClick={() => void copyValue(c.username, "Username")}><IconUser /></IconButton>
                    </Show>
                    <IconButton title={shown() ? "Hide password" : "Show password"} onClick={() => toggleRevealRow(c.id)}>
                      <Show when={shown()} fallback={<IconEye />}><IconEyeOff /></Show>
                    </IconButton>
                    <IconButton title="Copy password" onClick={() => passwordOp("reveal", { id: c.id, purpose: "copy" })}><IconCopy /></IconButton>
                    <IconButton title="Edit login" disabled={adding() || editingId() != null} onClick={() => startForm(c)}><IconEdit /></IconButton>
                    <IconButton title="Delete login" disabled={editingId() === c.id} onClick={() => { hide(); delCf.arm(key, () => {}); }}><IconTrash /></IconButton>
                  </span>
                </Show>
              </Row>
            );
          }}
        </For>
      </Group>

      <Group title="Password generator" note="Generated on this device. The preview clears after one minute.">
        <Row label="Length">
          <span class="m-mono-val">{genLen()}</span>
          <Slider min={10} max={40} value={genLen()} ariaLabel="Password length"
            onInput={(n) => { clearGenerated(); setGenLen(n); }} />
        </Row>
        <Row label="Symbols" desc="Include !@#$ and other symbols.">
          <Switch checked={genSymbols()} onChange={(v) => { clearGenerated(); setGenSymbols(v); }} label="Symbols" />
        </Row>
        <Row label={generatedPw() ? <code class="m-mono-val pw-secret">{generatedPw()}</code> : "Random password"}>
          <Show when={generatedPw()}>
            <Show when={adding() || editingId() != null}>
              <Button disabled={saving()} onClick={() => {
                setShowFormPw(false);
                setPassword(generatedPw());
                clearGenerated();
                editor.querySelector<HTMLInputElement>('[aria-label="Password"]')?.focus();
              }}>Use password</Button>
            </Show>
            <IconButton title="Copy generated password" onClick={() => void copyValue(generatedPw(), "Password")}><IconCopy /></IconButton>
          </Show>
          <Button icon={<IconReload />} disabled={generating()} onClick={() => generate()}>
            {generating() ? "Generating…" : generatedPw() ? "Regenerate" : "Generate"}
          </Button>
        </Row>
      </Group>
      <Show when={vault().neverSave.length > 0}>
        <Group title="Never saved" note="Remove a website to allow save prompts again.">
          <For each={vault().neverSave}>
            {(host) => (
              <Row label={host}>
                <Button variant="ghost" onClick={() => passwordOp("allowHost", { host })}>Remove</Button>
              </Row>
            )}
          </For>
        </Group>
      </Show>
    </>
  );
}
