//! Input routing. With visual hosting there is a single HWND, so we decide which webview a
//! mouse event belongs to (popup > chrome UI overlays > page > chrome UI) and forward it.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{Host, Regions, Target, SIDEBAR_MS};
use crate::state::{Action, TabId, WindowId, SIDEBAR_WIDTH};

pub const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Debug)]
pub struct InputState {
    /// Target holding the mouse while a button is down (drags leave the view).
    pub capture: Option<Target>,
    pub hover: Option<Target>,
    pub focus: Target,
    pub tracking: bool,
    /// Native-tracked collapsed-sidebar peek state (avoids CSS transition rect races).
    pub peek: bool,
    /// Disarmed right after collapsing under the pointer until the pointer leaves the button area.
    pub peek_armed: bool,
    pub peek_waiting: bool,
    pub peek_block_until: u64,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            capture: None,
            hover: None,
            focus: Target::Ui,
            tracking: false,
            peek: false,
            peek_armed: true,
            peek_waiting: false,
            peek_block_until: 0,
        }
    }
}

fn peek_blocked(now: u64, until: u64) -> bool {
    now < until
}

fn contains(r: &[f64; 4], x: f64, y: f64) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// The top of the input-routing precedence chain, pure so unit tests can check
/// fullscreen routing without a window. Returns `Some` when the popup, modal,
/// overlay or fullscreen rules decide the target; `None` falls through to the
/// framed-window rules (peek sidebar, visible tab rects).
fn route_chrome(popup_hit: bool, regions: &Regions, fullscreen: bool, lx: f64, ly: f64, page: Option<TabId>) -> Option<Target> {
    if popup_hit {
        return Some(Target::Popup);
    }
    if regions.modal {
        return Some(Target::Ui);
    }
    if regions.overlays.iter().any(|r| contains(r, lx, ly)) {
        return Some(Target::Ui);
    }
    if fullscreen {
        return Some(page.map_or(Target::Ui, Target::Tab));
    }
    None
}

impl Host {
    pub fn target_at(&self, w: WindowId, x: i32, y: i32) -> Target {
        let win = self.win(w).expect("window exists");
        let (lx, ly) = (x as f64 / win.scale, y as f64 / win.scale);
        let page = self.visible_tab(w);
        // Popup first, then anything the chrome UI claims (modal, overlays) — in
        // fullscreen too, or the region picker, the command bar and toast buttons
        // could never be clicked over a fullscreen page.
        if let Some(t) = route_chrome(
            win.popup.as_ref().is_some_and(|p| p.view.contains(x, y)),
            &win.regions,
            win.fullscreen.is_some(),
            lx,
            ly,
            page,
        ) {
            return t;
        }
        if self.state.sidebar_collapsed_of(w) && win.input.peek && lx < SIDEBAR_WIDTH {
            return Target::Ui;
        }
        for id in self.state.visible_tabs_in(self.state.space_of(w)) {
            if self.views.get(&id).is_some_and(|v| v.visible && v.contains(x, y)) {
                return Target::Tab(id);
            }
        }
        match page {
            Some(id) if self.views.get(&id).is_some_and(|v| v.contains(x, y)) => Target::Tab(id),
            _ => Target::Ui,
        }
    }

    /// Recomputes the hovered target from the real cursor position and pushes a fresh
    /// WM_MOUSEMOVE + cursor update into it. Needed when overlays open/close under a
    /// stationary mouse (region picker, command bar) — hover/cursor otherwise only
    /// refreshes after the next physical mouse move.
    pub fn refresh_hover(&mut self, w: WindowId) {
        let Some(win) = self.win(w) else { return };
        if win.input.capture.is_some() {
            return;
        }
        let (hwnd, client) = (win.hwnd, win.client);
        unsafe {
            if GetForegroundWindow() != hwnd {
                return;
            }
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return;
            }
            let _ = ScreenToClient(hwnd, &mut pt);
            if !(0..client.0).contains(&pt.x) || !(0..client.1).contains(&pt.y) {
                return;
            }
            let target = self.target_at(w, pt.x, pt.y);
            if let Some(old) = self.win(w).and_then(|win| win.input.hover).filter(|old| *old != target) {
                self.leave(w, old);
            }
            if let Some(win) = self.win_mut(w) {
                win.input.hover = Some(target);
            }
            if let Some(view) = self.view_of(w, target) {
                let local = POINT { x: pt.x - view.rect.left, y: pt.y - view.rect.top };
                let _ = view.comp.SendMouseInput(
                    COREWEBVIEW2_MOUSE_EVENT_KIND(WM_MOUSEMOVE as i32),
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(0),
                    0,
                    local,
                );
            }
            self.set_cursor(w);
        }
    }

    pub fn route_mouse(&mut self, w: WindowId, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        let Some(win) = self.win(w) else { return };
        let hwnd = win.hwnd;
        let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
        if msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL {
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
        }
        let down = matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK | WM_XBUTTONDBLCLK);
        let up = matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP);
        let capture = win.input.capture;
        let buttons_down = (wparam.0 & 0x73) != 0 || capture.is_some();
        if msg == WM_MOUSEMOVE {
            self.update_peek_hover(w, pt.x, pt.y, buttons_down);
        }
        // Wheel goes to whatever is under the pointer even during a drag.
        let target = match capture {
            Some(t) if msg != WM_MOUSEWHEEL && msg != WM_MOUSEHWHEEL => t,
            _ => self.target_at(w, pt.x, pt.y),
        };

        if msg == WM_XBUTTONDOWN {
            if let Target::Tab(id) = target {
                let action = match (wparam.0 >> 16) & 0xffff {
                    1 => Some(Action::Back),
                    2 => Some(Action::Forward),
                    _ => None,
                };
                if let Some(action) = action {
                    self.focus_from_window(w);
                    if self.state.active_in(self.state.space_of(w)) != Some(id) && self.state.is_visible_anywhere(id) {
                        self.dispatch(Action::Activate { id });
                    }
                    if self.win(w).is_some_and(|win| win.input.focus != target) {
                        self.focus(w, target);
                    }
                    self.dispatch(action);
                    return;
                }
            }
        }

        if capture.is_none() {
            if let Some(old) = self.win(w).and_then(|win| win.input.hover).filter(|old| *old != target) {
                self.leave(w, old);
            }
        }
        if let Some(win) = self.win_mut(w) {
            win.input.hover = Some(target);
        }

        if msg == WM_MOUSEWHEEL && wparam.0 & 0xffff & 0x0008 != 0 {
            if let Target::Tab(_) = target {
                let delta = ((wparam.0 >> 16) & 0xffff) as i16;
                if delta != 0 {
                    self.focus_from_window(w);
                    self.dispatch(if delta > 0 { Action::ZoomIn } else { Action::ZoomOut });
                }
                return;
            }
        }

        if down {
            if self.win(w).is_some_and(|win| win.popup.is_some()) && target != Target::Popup {
                self.close_popup(w);
            }
            unsafe {
                SetCapture(hwnd);
            }
            if let Some(win) = self.win_mut(w) {
                win.input.capture = Some(target);
            }
            self.focus_from_window(w);
            if let Target::Tab(id) = target {
                if self.state.active_in(self.state.space_of(w)) != Some(id) && self.state.is_visible_anywhere(id) {
                    self.dispatch(Action::Activate { id });
                }
            }
            if self.win(w).is_some_and(|win| win.input.focus != target) {
                self.focus(w, target);
            }
        }

        let Some(view) = self.view_of(w, target) else { return };
        let keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS((wparam.0 & 0xffff) as i32);
        let data = match msg {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => ((wparam.0 >> 16) & 0xffff) as i16 as i32 as u32,
            WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK => ((wparam.0 >> 16) & 0xffff) as u32,
            _ => 0,
        };
        let local = POINT { x: pt.x - view.rect.left, y: pt.y - view.rect.top };
        unsafe {
            let _ = view.comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND(msg as i32), keys, data, local);
        }

        // Release once every button is up (MK_LBUTTON|MK_RBUTTON|MK_MBUTTON|MK_XBUTTON1|MK_XBUTTON2).
        if up && (wparam.0 & 0x73) == 0 {
            if let Some(win) = self.win_mut(w) {
                win.input.capture = None;
            }
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if msg == WM_MOUSEMOVE && self.win(w).is_some_and(|win| !win.input.tracking) {
            if let Some(win) = self.win_mut(w) {
                win.input.tracking = true;
            }
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
    }

    fn leave(&self, w: WindowId, target: Target) {
        if let Some(v) = self.view_of(w, target) {
            unsafe {
                let _ = v.comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(0), 0, POINT::default());
            }
        }
    }

    pub fn mouse_left_window(&mut self, w: WindowId) {
        let (hover, should_close_peek) = {
            let Some(win) = self.win_mut(w) else { return };
            win.input.tracking = false;
            let hover = if win.input.capture.is_none() { win.input.hover.take() } else { None };
            let close = win.input.peek && !win.regions.keep_peek && win.input.capture.is_none();
            (hover, close)
        };
        if let Some(target) = hover {
            self.leave(w, target);
        }
        if should_close_peek {
            if let Some((lx, ly)) = self.cursor_logical(w) {
                let height = self.win(w).map(|win| win.client.1 as f64 / win.scale).unwrap_or(0.0);
                if lx < -8.0 || lx > SIDEBAR_WIDTH + 14.0 || ly < 0.0 || ly > height {
                    self.set_peek(w, false);
                }
            } else {
                self.set_peek(w, false);
            }
        }
    }

    fn cursor_logical(&self, w: WindowId) -> Option<(f64, f64)> {
        let win = self.win(w)?;
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).ok()?;
            let _ = ScreenToClient(win.hwnd, &mut pt);
            Some((pt.x as f64 / win.scale, pt.y as f64 / win.scale))
        }
    }

    pub fn set_peek(&mut self, w: WindowId, on: bool) {
        let changed = if let Some(win) = self.win_mut(w) {
            if win.input.peek != on {
                win.input.peek = on;
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            self.send_to(w, serde_json::json!({ "kind": "peek", "on": on }));
        }
    }

    pub fn sync_peek_on_collapse(&mut self, w: WindowId) {
        let collapsed = self.state.sidebar_collapsed_of(w);
        self.set_peek(w, false);
        let at_trigger = self.cursor_logical(w).is_some_and(|(lx, _)| lx <= 24.0);
        let block_until = if collapsed { crate::state::now_ms().saturating_add(SIDEBAR_MS as u64 + 60) } else { 0 };
        if let Some(win) = self.win_mut(w) {
            win.input.peek_waiting = false;
            win.input.peek_armed = if collapsed { !at_trigger } else { true };
            win.input.peek_block_until = block_until;
        }
    }

    pub fn update_peek_hover(&mut self, w: WindowId, x: i32, y: i32, buttons_down: bool) {
        let Some(win) = self.win(w) else { return };
        if peek_blocked(crate::state::now_ms(), win.input.peek_block_until) {
            return;
        }
        let collapsed = self.state.sidebar_collapsed_of(w);
        let (scale, height, fullscreen, peek, armed, waiting, modal, keep, capture) = (
            win.scale,
            win.client.1,
            win.fullscreen.is_some(),
            win.input.peek,
            win.input.peek_armed,
            win.input.peek_waiting,
            win.regions.modal,
            win.regions.keep_peek,
            win.input.capture.is_some(),
        );
        if !collapsed || fullscreen {
            if peek {
                self.set_peek(w, false);
            }
            return;
        }
        let (lx, ly) = (x as f64 / scale, y as f64 / scale);
        let ch = height as f64 / scale;
        let mut armed = armed;
        if !peek && lx > 28.0 {
            if let Some(win) = self.win_mut(w) {
                win.input.peek_armed = true;
            }
            armed = true;
        }
        if !peek && armed && !buttons_down && !modal && !waiting && (-6.0..=16.0).contains(&lx) && ly >= 8.0 && ly <= ch - 4.0 {
            if let Some(win) = self.win_mut(w) {
                win.input.peek_waiting = true;
            }
            self.after(90, move |h| {
                if let Some(win) = h.win_mut(w) {
                    win.input.peek_waiting = false;
                }
                if h.win(w).is_some_and(|win| peek_blocked(crate::state::now_ms(), win.input.peek_block_until)) {
                    return;
                }
                if !h.state.sidebar_collapsed_of(w)
                    || h.win(w).is_some_and(|win| win.fullscreen.is_some() || win.regions.modal || win.input.capture.is_some())
                {
                    return;
                }
                if let Some((cx, cy)) = h.cursor_logical(w) {
                    let height = h.win(w).map(|win| win.client.1 as f64 / win.scale).unwrap_or(0.0);
                    if (-8.0..=22.0).contains(&cx) && cy >= 6.0 && cy <= height - 2.0 {
                        h.set_peek(w, true);
                    }
                }
            });
        } else if peek && !buttons_down && !keep && !capture && lx > SIDEBAR_WIDTH + 14.0 {
            self.set_peek(w, false);
        }
    }

    pub fn capture_lost(&mut self, w: WindowId) {
        if let Some(win) = self.win_mut(w) {
            win.input.capture = None;
        }
    }

    /// WM_SETCURSOR: show the cursor of the view under the mouse. Returns false to fall back.
    pub fn set_cursor(&self, w: WindowId) -> bool {
        let Some(view) = self.win(w).and_then(|win| win.input.hover).and_then(|target| self.view_of(w, target)) else {
            return false;
        };
        let mut cursor = HCURSOR::default();
        unsafe {
            if view.comp.Cursor(&mut cursor).is_err() || cursor.is_invalid() {
                return false;
            }
            SetCursor(Some(cursor));
        }
        true
    }

    pub fn cursor_changed(&self, w: WindowId, target: Target) {
        if self.win(w).is_some_and(|win| win.input.hover == Some(target)) {
            self.set_cursor(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peek_block_expires_at_deadline() {
        assert!(peek_blocked(99, 100));
        assert!(!peek_blocked(100, 100));
    }

    fn regions(modal: bool, overlays: &[[f64; 4]], toast: bool) -> Regions {
        Regions { drag: vec![], max: None, overlays: overlays.to_vec(), modal, keep_peek: false, toast }
    }

    #[test]
    fn needs_fullscreen_ui_idle_is_false() {
        assert!(!regions(false, &[], false).needs_fullscreen_ui());
    }

    #[test]
    fn needs_fullscreen_ui_for_modal_overlays_toast() {
        assert!(regions(true, &[], false).needs_fullscreen_ui());
        assert!(regions(false, &[[0.0, 0.0, 10.0, 10.0]], false).needs_fullscreen_ui());
        assert!(regions(false, &[], true).needs_fullscreen_ui());
    }

    #[test]
    fn flipped_autofill_uses_the_rendered_overlay_only() {
        let r = regions(false, &[[30.0, 300.0, 240.0, 110.0]], false);
        assert_eq!(route_chrome(false, &r, false, 50.0, 350.0, Some(7)), Some(Target::Ui));
        assert_eq!(route_chrome(false, &r, false, 50.0, 490.0, Some(7)), None);
    }

    #[test]
    fn fullscreen_modal_routes_to_ui() {
        let r = regions(true, &[], false);
        assert_eq!(route_chrome(false, &r, true, 500.0, 500.0, Some(7)), Some(Target::Ui));
    }

    #[test]
    fn fullscreen_overlay_hit_routes_to_ui_outside_to_tab() {
        // Toast button overlay at logical (900,700,200,60); inside → Ui, outside → the page.
        let r = regions(false, &[[900.0, 700.0, 200.0, 60.0]], true);
        assert_eq!(route_chrome(false, &r, true, 1000.0, 730.0, Some(7)), Some(Target::Ui));
        assert_eq!(route_chrome(false, &r, true, 100.0, 100.0, Some(7)), Some(Target::Tab(7)));
    }

    #[test]
    fn fullscreen_without_page_routes_to_ui() {
        let r = regions(false, &[], false);
        assert_eq!(route_chrome(false, &r, true, 100.0, 100.0, None), Some(Target::Ui));
    }

    #[test]
    fn popup_beats_fullscreen_chrome() {
        let r = regions(true, &[], false);
        assert_eq!(route_chrome(true, &r, true, 500.0, 500.0, Some(7)), Some(Target::Popup));
    }
}
