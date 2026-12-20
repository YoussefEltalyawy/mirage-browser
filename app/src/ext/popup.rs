//! Extension action popups, hosted as a composited view above the page, anchored to the
//! extensions button in the sidebar. Sized to the popup's content like Chrome does.

use serde_json::json;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::RECT;

use crate::host::view::{self, View};
use crate::host::{defer, Host, Target};
use crate::state::{Action, WindowId};

const SHIM: &str = include_str!("popup_shim.js");
const MIN: (i32, i32) = (25, 25);
const MAX: (i32, i32) = (800, 600);
const MEASURE: &str = "(() => { const b = document.body, d = document.documentElement; if (!b) return [0, 0]; \
    const r = b.getBoundingClientRect(), s = getComputedStyle(b); \
    const w = Math.max(r.width + parseFloat(s.marginLeft) + parseFloat(s.marginRight), b.scrollWidth); \
    const h = Math.max(r.height + parseFloat(s.marginTop) + parseFloat(s.marginBottom), b.scrollHeight > d.clientHeight ? b.scrollHeight : 0); \
    return [Math.ceil(w), Math.ceil(h)]; })()";

pub struct Popup {
    pub view: View,
    pub ext: String,
    panel: bool,
    token: u64,
    /// Logical anchor (top-left) and logical size.
    anchor: (f64, f64),
    size: (f64, f64),
}

impl Popup {
    /// Keeps the popup inside the window after resizes.
    pub fn clamp(&mut self, scale: f64, client: (i32, i32)) -> Option<[f64; 4]> {
        self.place(scale, client);
        self.view.visible.then(|| self.rect(scale))
    }

    fn rect(&self, scale: f64) -> [f64; 4] {
        let r = self.view.rect;
        [r.left as f64 / scale, r.top as f64 / scale, (r.right - r.left) as f64 / scale, (r.bottom - r.top) as f64 / scale]
    }

    fn place(&mut self, scale: f64, client: (i32, i32)) {
        self.view.set_rect(surface_rect(self.panel, self.anchor, self.size, scale, client), (10.0 * scale) as f32);
    }
}

fn surface_rect(panel: bool, anchor: (f64, f64), size: (f64, f64), scale: f64, (cw, ch): (i32, i32)) -> RECT {
    let gap = (8.0 * scale) as i32;
    let top = if panel { (44.0 * scale) as i32 } else { gap };
    let w = ((if panel { 400.0 } else { size.0 } * scale) as i32).min(cw - 2 * gap).max(1);
    let available = (ch - top - gap).max(1);
    let h = if panel { available } else { ((size.1 * scale) as i32).min(available).max(1) };
    let x = if panel { cw - gap - w } else { ((anchor.0 * scale) as i32).min(cw - w - gap) }.max(gap);
    let y = if panel { top } else { ((anchor.1 * scale) as i32).min(ch - h - gap).max(gap) };
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

impl Host {
    pub fn open_popup(&mut self, w: WindowId, ext_id: &str, x: f64, y: f64) {
        let toggling = self.win(w).and_then(|win| win.popup.as_ref().map(|p| p.ext.as_str()).or(win.popup_pending.as_ref().map(|p| p.1.as_str()))) == Some(ext_id);
        self.close_popup(w);
        if toggling {
            return;
        }
        let Some(e) = self.ext.get(ext_id) else { return };
        let panel = e.popup.is_none();
        let Some(page) = e.popup.as_ref().or_else(|| e.toolbar.as_ref()?.panel.as_ref()) else { return };
        let url = format!("chrome-extension://{ext_id}/{}", page.trim_start_matches('/'));
        let Some(env) = self.env.clone() else { return };
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        // Keep the page as the extensions' "last focused window" (popups and their background
        // scripts both ask for the active tab of it); the popup takes focus only when clicked.
        if let Some(id) = self.visible_tab(w) {
            self.focus(w, Target::Tab(id));
        }
        self.popup_seq += 1;
        let token = self.popup_seq;
        if let Some(win) = self.win_mut(w) {
            win.popup_pending = Some((token, ext_id.to_string()));
        }
        let ext = ext_id.to_string();
        // The page on screen: the popup's "current tab".
        let target = self.visible_tab(w).and_then(|id| self.state.tab(id)).map(|t| t.url.clone()).unwrap_or_default();
        let key = self.state.space(self.state.space_of(w)).and_then(|s| s.profile.clone()).unwrap_or_default();
        let named = (!key.is_empty()).then_some(key.as_str());
        let res = view::create(&env, hwnd, named, false, move |res| {
            defer(move |h| match res {
                Ok(comp) => h.popup_created(w, token, comp, ext, url, target, (x, y), panel),
                Err(_) => h.popup_failed(w, token),
            })
        });
        if res.is_err() {
            self.popup_failed(w, token);
        }
    }

    fn popup_failed(&mut self, w: WindowId, token: u64) {
        if self.win(w).is_some_and(|win| win.popup_pending.as_ref().is_some_and(|p| p.0 == token) || win.popup.as_ref().is_some_and(|p| p.token == token)) {
            self.close_popup(w);
            self.send_to(w, json!({"kind":"toast","text":"WebView2 couldn’t open this extension."}));
        }
    }

    fn popup_created(&mut self, w: WindowId, token: u64, comp: ICoreWebView2CompositionController, ext: String, url: String, target: String, anchor: (f64, f64), panel: bool) {
        if self.win(w).and_then(|win| win.popup_pending.as_ref().map(|p| p.0)) != Some(token) {
            // Dismissed or replaced while being created.
            unsafe {
                if let Ok(ctl) = comp.cast::<ICoreWebView2Controller>() {
                    let _ = ctl.Close();
                }
            }
            return;
        }
        let Some(win) = self.win_mut(w) else { return };
        if let Some(old) = win.popup.take() {
            old.view.close(&win.popup_layer);
        }
        let popup_layer = self.win(w).expect("window exists").popup_layer.clone();
        let view = match View::new(comp, w, &self.dcomp, &popup_layer, false) {
            Ok(v) => v,
            Err(_) => return self.popup_failed(w, token),
        };
        if configure(w, &view, token, panel, &ext).is_err() {
            view.close(&popup_layer);
            return self.popup_failed(w, token);
        }
        // Navigate only once the shim is registered, or the popup's first query could beat it.
        let shim = format!("if (window === top && location.protocol === 'chrome-extension:' && location.hostname === '{ext}') {{ const targetUrl = {};\n{SHIM}\n}}", serde_json::to_string(&target).unwrap_or_default());
        let core = view.core.clone();
        unsafe {
            let registered = view.core.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(shim),
                &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |hr, _| {
                    if hr.is_err() || core.Navigate(&HSTRING::from(url)).is_err() {
                        defer(move |h| h.popup_failed(w, token));
                    }
                    Ok(())
                })),
            );
            if registered.is_err() {
                view.close(&popup_layer);
                return self.popup_failed(w, token);
            }
        }
        // Start tiny so the first measurement reports the content's natural size, not our guess.
        let mut popup = Popup { view, ext, anchor, panel, token, size: (MIN.0 as f64, MIN.1 as f64) };
        let win = self.win(w).expect("window exists");
        popup.place(win.scale, win.client);
        popup.view.set_visible(false); // shown once sized, to avoid a flash of the default size
        let win = self.win_mut(w).expect("window exists");
        win.popup_pending = None;
        win.popup = Some(popup);
        self.commit();
    }

    fn popup_measured(&mut self, w: WindowId, width: f64, height: f64) {
        let Some(win) = self.win(w) else { return };
        let (scale, client) = (win.scale, win.client);
        let dcomp = self.dcomp.clone();
        let Some(p) = self.win_mut(w).and_then(|win| win.popup.as_mut()) else { return };
        p.size = (width.clamp(MIN.0 as f64, MAX.0 as f64), height.clamp(MIN.1 as f64, MAX.1 as f64));
        p.place(scale, client);
        let first = !p.view.visible;
        p.view.set_visible(true);
        if first {
            p.view.fade_in(&dcomp, 120.0);
        }
        let rect = p.rect(scale);
        let (panel, token) = (p.panel, p.token);
        self.send_to(w, json!({ "kind": "popup", "rect": rect }));
        self.commit();
        // Popups change size as their content changes (settings, login): keep following it.
        if first && !panel {
            self.follow_popup_size(w, token);
        }
    }

    fn follow_popup_size(&mut self, w: WindowId, token: u64) {
        self.after(400, move |h| {
            if let Some(p) = h.win(w).and_then(|win| win.popup.as_ref()).filter(|p| p.token == token) {
                measure(w, &p.view.core, token);
                h.follow_popup_size(w, token);
            }
        });
    }

    fn open_popup_link(&mut self, w: WindowId, generation: u64, uri: String) {
        let Some(popup) = self.win(w).and_then(|win| win.popup.as_ref()).filter(|p| p.token == generation) else { return };
        if uri.starts_with("https://") || uri.starts_with("http://") || uri.starts_with(&format!("chrome-extension://{}/", popup.ext)) {
            self.focus_from_window(w);
            self.close_popup(w);
            self.dispatch(Action::NewTab { url: Some(uri) });
        }
    }

    pub fn close_popup(&mut self, w: WindowId) {
        let Some(win) = self.win_mut(w) else { return };
        win.popup_pending = None;
        if let Some(p) = win.popup.take() {
            p.view.close(&win.popup_layer);
            if win.input.focus == Target::Popup {
                let target = self.visible_tab(w).map_or(Target::Ui, Target::Tab);
                self.focus(w, target);
            }
            if let Some(win) = self.win_mut(w) {
                if win.input.hover == Some(Target::Popup) {
                    win.input.hover = None;
                }
            }
            self.send_to(w, json!({ "kind": "popup", "rect": null }));
            self.commit();
        }
    }
}

fn measure(window_id: WindowId, core: &ICoreWebView2, token: u64) {
    unsafe {
        let _ = core.ExecuteScript(
            &HSTRING::from(MEASURE),
            &ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
                if hr.is_ok() {
                    if let Ok([width, height]) = serde_json::from_str::<[f64; 2]>(&json) {
                        defer(move |host| {
                            if !host.win(window_id).and_then(|win| win.popup.as_ref()).is_some_and(|p| p.token == token) { return; }
                            let same = host.win(window_id).and_then(|win| win.popup.as_ref()).is_some_and(|p| (p.size.0 - width).abs() < 1.0 && (p.size.1 - height).abs() < 1.0 && p.view.visible);
                            if !same {
                                host.popup_measured(window_id, width, height);
                            }
                        });
                    }
                }
                Ok(())
            })),
        );
    }
}

fn configure(w: WindowId, v: &View, generation: u64, panel: bool, ext: &str) -> windows::core::Result<()> {
    unsafe {
        let core = &v.core;
        let settings = core.Settings()?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetAreDevToolsEnabled(true)?;
        let mut token = 0i64;
        let origin = format!("chrome-extension://{ext}/");
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                let uri = webview2_com::take_pwstr(p);
                if !uri.starts_with(&origin) {
                    args.SetCancel(true)?;
                    defer(move |h| h.open_popup_link(w, generation, uri));
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |wv, args| {
                let mut success = windows::core::BOOL::default();
                if let Some(args) = args { args.IsSuccess(&mut success)?; }
                if !success.as_bool() {
                    defer(move |h| h.popup_failed(w, generation));
                    return Ok(());
                }
                if panel {
                    defer(move |h| {
                        if h.win(w).and_then(|win| win.popup.as_ref()).is_some_and(|p| p.token == generation) {
                            h.popup_measured(w, 400.0, 600.0);
                        }
                    });
                    return Ok(());
                }
                if let Some(wv) = wv {
                    // Popups often render asynchronously: measure now and once more shortly after.
                    measure(w, &wv, generation);
                    defer(move |h| {
                        h.after(250, move |h| {
                            if let Some(p) = h.win(w).and_then(|win| win.popup.as_ref()).filter(|p| p.token == generation) {
                                measure(w, &p.view.core, generation);
                            }
                        })
                    });
                }
                Ok(())
            })),
            &mut token,
        )?;
        core.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                defer(move |h| h.close_popup(w));
                Ok(())
            })),
            &mut token,
        )?;
        core.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut p = PWSTR::null();
                args.Uri(&mut p)?;
                let uri = webview2_com::take_pwstr(p);
                args.SetHandled(true)?;
                // Links from popups open as normal tabs; the popup closes like in Chrome.
                defer(move |h| h.open_popup_link(w, generation, uri));
                Ok(())
            })),
            &mut token,
        )?;
        v.ctl.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                if vk == 0x1B {
                    args.SetHandled(true)?;
                    defer(move |h| h.close_popup(w));
                }
                Ok(())
            })),
            &mut token,
        )?;
        v.comp.add_CursorChanged(
            &CursorChangedEventHandler::create(Box::new(move |_, _| {
                defer(move |h| h.cursor_changed(w, Target::Popup));
                Ok(())
            })),
            &mut token,
        )?;
        // Popups resize themselves as content changes (e.g. after login): re-measure on size hints.
        let _ = v.core.cast::<ICoreWebView2_2>();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_fit_small_windows_and_high_dpi() {
        for scale in [1.0, 1.5, 2.0] {
            for panel in [false, true] {
                let r = surface_rect(panel, (620., 395.), (800., 600.), scale, (640, 420));
                assert!(r.left >= 0 && r.right <= 640 && r.top >= 0 && r.bottom <= 420);
                if panel {
                    assert_eq!(r.top, (44. * scale) as i32);
                    assert_eq!(r.right, 640 - (8. * scale) as i32);
                }
            }
        }
    }
}
