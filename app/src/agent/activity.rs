use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::Path;

use crate::state::{SpaceId, TabId};
use url::Url;

pub const MAX_PER_SPACE: usize = 300;
const MAX_ENTRY_TEXT: usize = 160;
const MAX_LABEL_TEXT: usize = 60;
const MAX_TYPED_TEXT: usize = 60;
const MAX_BUFFER_CHARS: usize = MAX_TYPED_TEXT + 1;

pub const DESCRIBE_JS: &str = r#"(function(x, y) {
  const interactive = 'a,button,input,select,textarea,[role],label,summary,[onclick],[tabindex]';
  const deepActive = (el) => el && el.shadowRoot && el.shadowRoot.activeElement
    ? deepActive(el.shadowRoot.activeElement) : el;
  const deepPoint = (root) => {
    const el = root.elementFromPoint(x, y);
    return el && el.shadowRoot ? deepPoint(el.shadowRoot) : el;
  };
  const closestInteractive = (el) => {
    if (!el) return null;
    const found = el.closest && el.closest(interactive);
    if (found) return found;
    const root = el.getRootNode && el.getRootNode();
    return root && root.host ? closestInteractive(root.host) : el;
  };
  const truncate = (text, max) => {
    const chars = Array.from(text);
    return chars.length > max ? chars.slice(0, max - 1).join('') + '…' : text;
  };
  const text = (value) => String(value || '').replace(/\s+/g, ' ').trim();
  let target = x < 0 || y < 0
    ? deepActive(document.activeElement)
    : deepPoint(document);
  target = closestInteractive(target);
  if (!target) return null;
  const root = target.getRootNode && target.getRootNode();
  const findById = (id) => (root && root.getElementById && root.getElementById(id))
    || document.getElementById(id);
  const labelledBy = text((target.getAttribute('aria-labelledby') || '')
    .split(/\s+/).map((id) => text(findById(id)?.innerText || findById(id)?.textContent)).join(' '));
  const labels = root && root.querySelectorAll ? root.querySelectorAll('label') : document.querySelectorAll('label');
  const labelFor = target.id && Array.from(labels).find((label) => label.htmlFor === target.id);
  const wrappingLabel = target.closest && target.closest('label');
  const tag = target.tagName.toLowerCase();
  const type = tag === 'input' ? String(target.type || '').toLowerCase() : '';
  const buttonValue = tag === 'input' && ['button', 'submit'].includes(type) ? target.value : '';
  const label = [
    target.getAttribute('aria-label'),
    labelledBy,
    labelFor && labelFor.innerText,
    wrappingLabel && wrappingLabel.innerText,
    target.getAttribute('placeholder'),
    target.title,
    target.getAttribute('alt'),
    buttonValue,
    target.innerText,
    target.getAttribute('name'),
    tag
  ].map(text).find(Boolean) || tag;
  const roles = {
    a: 'link', button: 'button', summary: 'button', textarea: 'textbox',
    select: 'combobox'
  };
  const inputRoles = {
    button: 'button', submit: 'button', reset: 'button', image: 'button',
    checkbox: 'checkbox', radio: 'radio', range: 'slider',
    number: 'spinbutton', search: 'searchbox'
  };
  const role = text(target.getAttribute('role'))
    || (tag === 'input' ? inputRoles[type] || 'textbox' : roles[tag] || 'generic');
  const autocomplete = String(target.getAttribute('autocomplete') || '').toLowerCase();
  const sensitiveText = [
    target.getAttribute('name'), target.id, label
  ].map(text).join(' ');
  const sensitive = type === 'password'
    || /(password|cc-|one-time-code)/i.test(autocomplete)
    || /(pass|pwd|pin|otp|cvv|cvc|card.?num|secret|token)/i.test(sensitiveText);
  return { label: truncate(label, 60), role, sensitive };
})"#;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Open,
    Click,
    Type,
    Key,
    Download,
    Dialog,
    Task,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub t: u64,
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Default)]
pub struct Activity {
    by_space: HashMap<SpaceId, VecDeque<Entry>>,
    dirty: bool,
}

impl Activity {
    pub fn load(path: &Path) -> Self {
        let mut by_space = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<HashMap<SpaceId, VecDeque<Entry>>>(&bytes).ok())
            .unwrap_or_default();
        let mut dirty = false;
        for entries in by_space.values_mut() {
            while entries.len() > MAX_PER_SPACE {
                entries.pop_front();
                dirty = true;
            }
            for entry in entries {
                let text = truncate(&entry.text, MAX_ENTRY_TEXT);
                if text != entry.text {
                    entry.text = text;
                    dirty = true;
                }
            }
        }
        Self { by_space, dirty }
    }

    pub fn entries(&self, space: SpaceId) -> Vec<Entry> {
        self.by_space.get(&space).map(|entries| entries.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn count(&self, space: SpaceId) -> usize {
        self.by_space.get(&space).map_or(0, VecDeque::len)
    }

    pub fn last_status(&self, space: SpaceId) -> Option<&str> {
        self.by_space.get(&space)?.iter().rev().find_map(|entry| {
            (entry.kind == Kind::Task && entry.text.starts_with("Status: ")).then_some(entry.text.as_str())
        })
    }

    pub fn push(&mut self, space: SpaceId, mut entry: Entry) -> bool {
        entry.text = truncate(&entry.text, MAX_ENTRY_TEXT);
        let entries = self.by_space.entry(space).or_default();
        if entry.kind == Kind::Open {
            let duplicate = entries.iter().rev().find(|previous| previous.kind == Kind::Open).is_some_and(|previous| {
                previous.url == entry.url && entry.t.saturating_sub(previous.t) <= 2_000
            });
            if duplicate {
                return false;
            }
        }
        if entry.kind == Kind::Key {
            if let Some(previous) = entries.back_mut() {
                if previous.kind == Kind::Key && entry.t.saturating_sub(previous.t) <= 3_000 {
                    if let Some(count) = repeat_count(&previous.text, &entry.text) {
                        previous.text = format!("{} ×{}", entry.text, count + 1);
                        previous.t = entry.t;
                        self.dirty = true;
                        return true;
                    }
                }
            }
        }
        entries.push_back(entry);
        while entries.len() > MAX_PER_SPACE {
            entries.pop_front();
        }
        self.dirty = true;
        true
    }

    pub fn update_open_title(&mut self, space: SpaceId, url: &str, title: &str) -> bool {
        let Some(entry) = self.by_space.get_mut(&space).and_then(|entries| {
            entries.iter_mut().rev().find(|entry| entry.kind == Kind::Open && entry.url.as_deref() == Some(url))
        }) else {
            return false;
        };
        entry.text = truncate(&format!("Opened “{}”", title), MAX_ENTRY_TEXT);
        self.dirty = true;
        true
    }

    pub fn reset(&mut self, space: SpaceId) -> bool {
        let changed = self.by_space.remove(&space).is_some();
        self.dirty |= changed;
        changed
    }

    pub fn retain(&mut self, mut keep: impl FnMut(SpaceId) -> bool) -> Vec<SpaceId> {
        let removed: Vec<_> = self.by_space.keys().copied().filter(|space| !keep(*space)).collect();
        if !removed.is_empty() {
            for space in &removed {
                self.by_space.remove(space);
            }
            self.dirty = true;
        }
        removed
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(&self.by_space).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(".tmp");
        let tmp = path.with_file_name(tmp_name);
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        self.dirty = false;
        Ok(())
    }
}

fn repeat_count(previous: &str, current: &str) -> Option<usize> {
    if previous == current {
        return Some(1);
    }
    previous.strip_prefix(current)?.strip_prefix(" ×")?.parse().ok()
}

pub fn truncate(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        let mut truncated: String = prefix.chars().take(max.saturating_sub(1)).collect();
        truncated.push('…');
        truncated
    } else {
        prefix
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum TextOrigin {
    InsertText,
    KeyDown,
    Char,
    DirectFill,
}

pub struct TypingBuffer {
    pub space: SpaceId,
    pub id: u64,
    pub revision: u64,
    pub last: u64,
    chars: String,
    field: Option<(String, bool)>,
    last_keydown: Option<(String, u64)>,
}

impl TypingBuffer {
    pub fn new(space: SpaceId, id: u64, now: u64) -> Self {
        Self {
            space,
            id,
            revision: 0,
            last: now,
            chars: String::new(),
            field: None,
            last_keydown: None,
        }
    }

    pub fn append(&mut self, text: &str, origin: TextOrigin, now: u64) -> bool {
        if text.is_empty() {
            return false;
        }
        if origin == TextOrigin::Char {
            if self.last_keydown.as_ref().is_some_and(|(key, at)| {
                key == text && now.saturating_sub(*at) <= 500
            }) {
                self.last_keydown = None;
                return false;
            }
            self.last_keydown = None;
        } else if origin == TextOrigin::KeyDown {
            self.last_keydown = Some((text.to_owned(), now));
        } else {
            self.last_keydown = None;
        }
        let current = self.chars.chars().count();
        let mut added = 0;
        for ch in text.chars() {
            if current + added >= MAX_BUFFER_CHARS {
                break;
            }
            self.chars.push(ch);
            added += 1;
        }
        self.last = now;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    pub fn touch(&mut self, now: u64) {
        self.last = now;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn describe(&mut self, label: &str, sensitive: bool) {
        let label = truncate(label.trim(), MAX_LABEL_TEXT);
        self.field = Some((if label.is_empty() { "field".into() } else { label }, sensitive));
    }

    pub fn has_text(&self) -> bool {
        !self.chars.is_empty()
    }

    pub fn entry(self, t: u64) -> Entry {
        let (label, sensitive) = self.field.unwrap_or_else(|| ("field".into(), true));
        let text = if sensitive {
            format!("Typed ●●●● into {}", label)
        } else {
            let value = truncate(&self.chars, MAX_TYPED_TEXT);
            format!("Typed “{}” into {}", value, label)
        };
        Entry { t, kind: Kind::Type, text: truncate(&text, MAX_ENTRY_TEXT), url: None }
    }
}

struct Description {
    label: String,
    role: String,
    sensitive: bool,
}

fn parse_description(raw: &str) -> Option<Description> {
    let response: serde_json::Value = serde_json::from_str(raw).ok()?;
    let value = response
        .pointer("/result/value")
        .or_else(|| response.pointer("/result/result/value"))?;
    Some(Description {
        label: value.get("label")?.as_str()?.to_owned(),
        role: value.get("role")?.as_str()?.to_owned(),
        sensitive: value.get("sensitive")?.as_bool()?,
    })
}

pub fn tab_space(h: &crate::host::Host, tab: TabId) -> Option<SpaceId> {
    let tab = h.state.tab(tab)?;
    let space = h.state.space(tab.space)?;
    (!space.is_private() && space.agent.is_some()).then_some(space.id)
}

pub(crate) fn recording_space(h: &crate::host::Host, space: SpaceId) -> bool {
    h.state.space(space).is_some_and(|space| !space.is_private() && space.agent.is_some())
}

pub fn task_space(h: &crate::host::Host, space: SpaceId) -> bool {
    h.state.space(space).is_some_and(|space| !space.is_private())
}

pub fn entry(t: u64, kind: Kind, text: impl Into<String>, url: Option<String>) -> Entry {
    Entry { t, kind, text: text.into(), url }
}

fn push(h: &mut crate::host::Host, space: SpaceId, kind: Kind, text: String, url: Option<String>) {
    flush_space(h, space);
    if h.activity.push(space, entry(crate::state::now_ms(), kind, text, url)) {
        h.activity_changed(space);
    }
}

pub fn record_tab(h: &mut crate::host::Host, tab: TabId, kind: Kind, text: String, url: Option<String>) {
    if let Some(space) = tab_space(h, tab) {
        push(h, space, kind, text, url);
    }
}

pub fn record_task(h: &mut crate::host::Host, space: SpaceId, text: &str) {
    if !task_space(h, space) {
        return;
    }
    flush_space(h, space);
    let text = truncate(text, MAX_ENTRY_TEXT);
    if text.starts_with("Status: ") && h.activity.last_status(space) == Some(text.as_str()) {
        return;
    }
    push(h, space, Kind::Task, text, None);
}

pub fn reset_task_space(h: &mut crate::host::Host, space: SpaceId) {
    let tabs: Vec<_> = h
        .activity_typing
        .iter()
        .filter_map(|(tab, buffer)| (buffer.space == space).then_some(*tab))
        .collect();
    for tab in tabs {
        h.activity_typing.remove(&tab);
    }
    h.activity.reset(space);
}

pub fn page_opened(h: &mut crate::host::Host, tab: TabId, url: &str) {
    if h.tab_errors.contains_key(&tab) || url.starts_with("about:blank") || url.starts_with("data:") {
        return;
    }
    let Some(space) = tab_space(h, tab) else { return };
    let Ok(parsed) = Url::parse(url) else { return };
    let host = parsed.host_str().map(|host| match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }).unwrap_or_default();
    let path = truncate(parsed.path(), 120);
    let text = truncate(&format!("Opened {host}{path}"), 150);
    push(h, space, Kind::Open, text, Some(url.to_owned()));
    if let Some((title_url, title)) = h.activity_titles.get(&tab).filter(|(title_url, _)| title_url == url).cloned() {
        if h.activity.update_open_title(space, &title_url, &title) {
            h.activity_changed(space);
        }
    }
}

pub fn page_title(h: &mut crate::host::Host, tab: TabId, url: &str, title: &str) {
    if title.trim().is_empty() || h.tab_errors.contains_key(&tab) {
        return;
    }
    let Some(space) = tab_space(h, tab) else { return };
    h.activity_titles.insert(tab, (url.to_owned(), title.to_owned()));
    flush_space(h, space);
    if h.activity.update_open_title(space, url, title) {
        h.activity_changed(space);
    }
}

pub fn click(h: &mut crate::host::Host, tab: TabId, child: Option<&str>, x: f64, y: f64) {
    if tab_space(h, tab).is_none() {
        return;
    }
    if child.is_some() {
        record_tab(h, tab, Kind::Click, "Clicked inside a frame".into(), None);
        return;
    }
    let expression = format!("{}({x},{y})", DESCRIBE_JS);
    let params = serde_json::json!({ "expression": expression, "returnByValue": true }).to_string();
    crate::agent::cdp::wv2_send(h, tab, None, "Runtime.evaluate", &params, move |result| {
        let description = result.ok().and_then(|raw| parse_description(&raw));
        crate::host::defer(move |h| {
            let text = description.map_or_else(
                || format!("Clicked at ({x}, {y})"),
                |description| {
                    if description.label.is_empty() || description.label == description.role {
                        format!("Clicked {}", description.role)
                    } else {
                        format!("Clicked “{}”", truncate(&description.label, MAX_LABEL_TEXT))
                    }
                },
            );
            record_tab(h, tab, Kind::Click, text, None);
        });
    });
}

pub fn input_text(
    h: &mut crate::host::Host,
    tab: TabId,
    child: Option<String>,
    text: &str,
    origin: TextOrigin,
) {
    let Some(space) = tab_space(h, tab) else { return };
    let now = crate::state::now_ms();
    let new_buffer = !h.activity_typing.contains_key(&tab);
    if new_buffer {
        h.activity_seq = h.activity_seq.wrapping_add(1).max(1);
        h.activity_typing.insert(tab, TypingBuffer::new(space, h.activity_seq, now));
    }
    let Some(buffer) = h.activity_typing.get_mut(&tab) else { return };
    if !buffer.append(text, origin, now) {
        return;
    }
    let id = buffer.id;
    let revision = buffer.revision;
    if new_buffer {
        let expression = format!("{}(-1,-1)", DESCRIBE_JS);
        let params = serde_json::json!({ "expression": expression, "returnByValue": true }).to_string();
        crate::agent::cdp::wv2_send(h, tab, child.as_deref(), "Runtime.evaluate", &params, move |result| {
            let description = result.ok().and_then(|raw| parse_description(&raw));
            crate::host::defer(move |h| {
                if let (Some(description), Some(buffer)) = (description, h.activity_typing.get_mut(&tab)) {
                    if buffer.id == id {
                        buffer.describe(&description.label, description.sensitive);
                    }
                }
            });
        });
    }
    schedule_typing_flush(h, tab, id, revision);
}

pub fn printable(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| !character.is_control())
}

pub fn key_down(h: &mut crate::host::Host, tab: TabId, key: &str, modifiers: u32) {
    if tab_space(h, tab).is_none() {
        return;
    }
    if matches!(key, "Backspace" | "Delete") && h.activity_typing.contains_key(&tab) {
        let (id, revision) = if let Some(buffer) = h.activity_typing.get_mut(&tab) {
            buffer.touch(crate::state::now_ms());
            (buffer.id, buffer.revision)
        } else {
            return;
        };
        schedule_typing_flush(h, tab, id, revision);
        return;
    }
    let mut prefix = Vec::new();
    if modifiers & 2 != 0 {
        prefix.push("Ctrl");
    }
    if modifiers & 1 != 0 {
        prefix.push("Alt");
    }
    if modifiers & 8 != 0 {
        prefix.push("Shift");
    }
    if modifiers & 4 != 0 {
        prefix.push("Meta");
    }
    let modifier_key = modifiers & 7 != 0 && key.chars().count() == 1;
    let listed = matches!(
        key,
        "Enter"
            | "Tab"
            | "Escape"
            | "Backspace"
            | "Delete"
            | "ArrowUp"
            | "ArrowDown"
            | "ArrowLeft"
            | "ArrowRight"
            | "PageUp"
            | "PageDown"
            | "Home"
            | "End"
    );
    if !listed && !modifier_key {
        return;
    }
    let key = if modifier_key { key.to_uppercase() } else { key.to_owned() };
    prefix.push(&key);
    record_tab(h, tab, Kind::Key, format!("Pressed {}", prefix.join("+")), None);
}

pub fn flush_tab(h: &mut crate::host::Host, tab: TabId) {
    let Some(buffer) = h.activity_typing.remove(&tab) else { return };
    if !recording_space(h, buffer.space) || !buffer.has_text() {
        return;
    }
    let space = buffer.space;
    if h.activity.push(space, buffer.entry(crate::state::now_ms())) {
        h.activity_changed(space);
    }
}

pub fn flush_space(h: &mut crate::host::Host, space: SpaceId) {
    let tabs: Vec<_> = h
        .activity_typing
        .iter()
        .filter_map(|(tab, buffer)| (buffer.space == space).then_some(*tab))
        .collect();
    for tab in tabs {
        flush_tab(h, tab);
    }
}

fn schedule_typing_flush(h: &mut crate::host::Host, tab: TabId, id: u64, revision: u64) {
    h.after(3_000, move |h| {
        if h.activity_typing.get(&tab).is_some_and(|buffer| buffer.id == id && buffer.revision == revision) {
            flush_tab(h, tab);
        }
    });
}

pub fn dialog_opened(h: &mut crate::host::Host, tab: TabId, kind: &str, message: &str) {
    let message = truncate(message, 100);
    record_tab(h, tab, Kind::Dialog, format!("Dialog ({kind}): “{message}”"), None);
}

pub fn dialog_result(h: &mut crate::host::Host, tab: TabId, accepted: bool) {
    let text = if accepted { "Accepted the dialog" } else { "Dismissed the dialog" };
    record_tab(h, tab, Kind::Dialog, text.into(), None);
}

pub fn download(h: &mut crate::host::Host, tab: TabId, filename: &str, blocked: bool) {
    let text = if blocked {
        format!("Download blocked: {filename}")
    } else {
        format!("Downloaded {filename}")
    };
    record_tab(h, tab, Kind::Download, text, None);
}

pub fn sdk_direct_fill(params: &serde_json::Value) -> Option<String> {
    let function = params["functionDeclaration"].as_str()?;
    if !function.contains("function fillPreparation(value, clearFirst)") || !function.contains("this.value = nextValue") {
        return None;
    }
    params["arguments"].as_array()?.iter().find_map(|argument| argument["value"].as_str().map(str::to_owned))
}

pub fn direct_fill_succeeded(raw: &str) -> bool {
    let Ok(response) = serde_json::from_str::<serde_json::Value>(raw) else { return false };
    response.pointer("/result/result/value/status").and_then(serde_json::Value::as_str) == Some("done")
        && response.pointer("/result/result/value/kind").and_then(serde_json::Value::as_str) == Some("input")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(t: u64, kind: Kind, text: &str, url: Option<&str>) -> Entry {
        Entry { t, kind, text: text.into(), url: url.map(str::to_owned) }
    }

    #[test]
    fn cap_drops_oldest_entries() {
        let mut activity = Activity::default();
        for t in 0..301 {
            activity.push(7, entry(t, Kind::Task, &format!("event {t}"), None));
        }
        let entries = activity.entries(7);
        assert_eq!(entries.len(), 300);
        assert_eq!(entries.first().unwrap().text, "event 1");
        assert_eq!(entries.last().unwrap().text, "event 300");
    }

    #[test]
    fn repeated_open_urls_dedupe_and_titles_update() {
        let mut activity = Activity::default();
        assert!(activity.push(7, entry(1_000, Kind::Open, "Opened example.com/a", Some("https://example.com/a"))));
        assert!(!activity.push(7, entry(2_500, Kind::Open, "Opened example.com/a", Some("https://example.com/a"))));
        assert!(activity.update_open_title(7, "https://example.com/a", "Example title"));
        assert!(activity.push(7, entry(3_001, Kind::Open, "Opened example.com/a", Some("https://example.com/a"))));
        let entries = activity.entries(7);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "Opened “Example title”");
        assert_eq!(entries[1].t, 3_001);
    }

    #[test]
    fn repeated_keys_fold_with_a_count() {
        let mut activity = Activity::default();
        for t in [100, 900, 1_700] {
            activity.push(7, entry(t, Kind::Key, "Pressed ArrowDown", None));
        }
        let entries = activity.entries(7);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text, "Pressed ArrowDown ×3");
        assert_eq!(entries[0].t, 1_700);
    }

    #[test]
    fn sensitive_and_unknown_typing_never_emits_the_raw_buffer() {
        let mut sensitive = TypingBuffer::new(7, 1, 100);
        sensitive.append("private-value", TextOrigin::InsertText, 101);
        sensitive.describe("Password", true);
        assert_eq!(sensitive.entry(200).text, "Typed ●●●● into Password");

        let mut unknown = TypingBuffer::new(7, 2, 100);
        unknown.append("unclassified-value", TextOrigin::InsertText, 101);
        assert_eq!(unknown.entry(200).text, "Typed ●●●● into field");
    }

    #[test]
    fn typing_formats_plain_text_and_deduplicates_keydown_char_pairs() {
        let mut buffer = TypingBuffer::new(7, 1, 100);
        buffer.append("h", TextOrigin::KeyDown, 101);
        assert!(!buffer.append("h", TextOrigin::Char, 102));
        buffer.append("ello", TextOrigin::InsertText, 103);
        buffer.describe("Name", false);
        assert_eq!(buffer.entry(200).text, "Typed “hello” into Name");
    }

    #[test]
    fn descriptions_parse_webview2_bare_results_and_wrapped_results() {
        let bare = parse_description(
            r#"{"result":{"type":"object","value":{"label":"Name","role":"textbox","sensitive":false}}}"#,
        )
        .unwrap();
        assert_eq!(bare.label, "Name");
        assert_eq!(bare.role, "textbox");
        assert!(!bare.sensitive);

        let wrapped = parse_description(
            r#"{"result":{"result":{"type":"object","value":{"label":"Password","role":"textbox","sensitive":true}}}}"#,
        )
        .unwrap();
        assert_eq!(wrapped.label, "Password");
        assert_eq!(wrapped.role, "textbox");
        assert!(wrapped.sensitive);
    }

    #[test]
    fn retain_and_reset_remove_space_entries() {
        let mut activity = Activity::default();
        activity.push(7, entry(1, Kind::Task, "one", None));
        activity.push(8, entry(2, Kind::Task, "two", None));
        assert_eq!(activity.retain(|space| space == 7), vec![8]);
        assert_eq!(activity.count(8), 0);
        assert!(activity.reset(7));
        assert_eq!(activity.count(7), 0);
    }

    #[test]
    fn activity_round_trips_through_serde() {
        let mut activity = Activity::default();
        activity.push(7, entry(123, Kind::Open, "Opened “Example”", Some("https://example.com")));
        activity.push(7, entry(124, Kind::Task, "Finished", None));
        let serialized = serde_json::to_string(&activity.by_space).unwrap();
        let loaded: HashMap<SpaceId, VecDeque<Entry>> = serde_json::from_str(&serialized).unwrap();
        assert_eq!(loaded.get(&7).unwrap().front().unwrap().kind, Kind::Open);
        assert_eq!(loaded.get(&7).unwrap().front().unwrap().url.as_deref(), Some("https://example.com"));
        assert!(serialized.contains("\"7\""));
        assert!(serialized.contains("\"kind\":\"open\""));
        assert!(serialized.contains("\"kind\":\"task\""));
        assert_eq!(loaded.get(&7).unwrap().back().unwrap().url, None);
        assert!(!serialized.contains("\"url\":null"));
    }

    #[test]
    fn entry_text_is_truncated_to_the_limit() {
        let mut activity = Activity::default();
        activity.push(7, entry(1, Kind::Task, &"x".repeat(200), None));
        let text = &activity.entries(7)[0].text;
        assert_eq!(text.chars().count(), MAX_ENTRY_TEXT);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn sdk_direct_fill_is_recognized_only_for_value_assignment_helper() {
        let params = serde_json::json!({
            "functionDeclaration": "function fillPreparation(value, clearFirst) { this.value = nextValue; }",
            "arguments": [{"value": "example"}]
        });
        assert_eq!(sdk_direct_fill(&params).as_deref(), Some("example"));
        assert_eq!(sdk_direct_fill(&serde_json::json!({
            "functionDeclaration": "function other(value) { this.value = value; }",
            "arguments": [{"value": "example"}]
        })), None);
        assert!(direct_fill_succeeded(
            r#"{"result":{"result":{"value":{"status":"done","kind":"input"}}}}"#
        ));
        assert!(!direct_fill_succeeded(r#"{"result":{"result":{"value":{"status":"error"}}}}"#));
    }
}
