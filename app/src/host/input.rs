//! Input routing. With visual hosting there is a single HWND, so we decide which webview a
//! mouse event belongs to (popup > chrome UI overlays > page > chrome UI) and forward it.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{Host, Regions, Target};
use crate::state::{Action, TabId, SIDEBAR_WIDTH};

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
        }
    }
}

fn contains(r: &[f64; 4], x: f64, y: f64) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// The top of the input-routing precedence chain, pure so unit tests can check
/// fullscreen routing without a window. Returns `Some` when the popup, modal,
/// overlay or fullscreen rules decide the target; `None` falls through to the
/// framed-window rules (peek sidebar, autofill popover, visible tab rects).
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
    pub fn target_at(&self, x: i32, y: i32) -> Target {
        let (lx, ly) = (x as f64 / self.scale, y as f64 / self.scale);
        let page = self.visible_tab();
        // Popup first, then anything the chrome UI claims (modal, overlays) — in
        // fullscreen too, or the region picker, the command bar and toast buttons
        // could never be clicked over a fullscreen page.
        if let Some(t) = route_chrome(
            self.popup.as_ref().is_some_and(|p| p.view.contains(x, y)),
            &self.regions,
            self.fullscreen.is_some(),
            lx,
            ly,
            page,
        ) {
            return t;
        }
        if self.state.sidebar_collapsed && self.input.peek && lx < SIDEBAR_WIDTH {
            return Target::Ui;
        }
        if self.pw_autofill_rect().as_ref().is_some_and(|r| contains(r, lx, ly)) {
            return Target::Ui;
        }
        for id in self.state.visible_tabs() {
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
    pub fn refresh_hover(&mut self) {
        if self.input.capture.is_some() {
            return;
        }
        unsafe {
            if GetForegroundWindow() != self.hwnd {
                return;
            }
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() {
                return;
            }
            let _ = ScreenToClient(self.hwnd, &mut pt);
            if !(0..self.client.0).contains(&pt.x) || !(0..self.client.1).contains(&pt.y) {
                return;
            }
            let target = self.target_at(pt.x, pt.y);
            if self.input.hover.is_some_and(|h| h != target) {
                self.leave(self.input.hover.unwrap());
            }
            self.input.hover = Some(target);
            if let Some(view) = self.view_of(target) {
                let local = POINT { x: pt.x - view.rect.left, y: pt.y - view.rect.top };
                let _ = view.comp.SendMouseInput(
                    COREWEBVIEW2_MOUSE_EVENT_KIND(WM_MOUSEMOVE as i32),
                    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(0),
                    0,
                    local,
                );
            }
            self.set_cursor();
        }
    }

    pub fn route_mouse(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
        if msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL {
            unsafe {
                let _ = ScreenToClient(self.hwnd, &mut pt);
            }
        }
        let down = matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK | WM_XBUTTONDBLCLK);
        let up = matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP);
        let buttons_down = (wparam.0 & 0x73) != 0 || self.input.capture.is_some();
        if msg == WM_MOUSEMOVE {
            self.update_peek_hover(pt.x, pt.y, buttons_down);
        }
        // Wheel goes to whatever is under the pointer even during a drag.
        let target = match self.input.capture {
            Some(t) if msg != WM_MOUSEWHEEL && msg != WM_MOUSEHWHEEL => t,
            _ => self.target_at(pt.x, pt.y),
        };

        if self.input.capture.is_none() && self.input.hover.is_some_and(|h| h != target) {
            self.leave(self.input.hover.unwrap());
        }
        self.input.hover = Some(target);

        if msg == WM_MOUSEWHEEL && wparam.0 & 0xffff & 0x0008 != 0 {
            if let Target::Tab(_) = target {
                let delta = ((wparam.0 >> 16) & 0xffff) as i16;
                if delta != 0 {
                    self.dispatch(if delta > 0 { Action::ZoomIn } else { Action::ZoomOut });
                }
                return;
            }
        }

        if down {
            if self.popup.is_some() && target != Target::Popup {
                self.close_popup();
            }
            unsafe {
                SetCapture(self.hwnd);
            }
            self.input.capture = Some(target);
            if let Target::Tab(id) = target {
                if self.state.active() != Some(id) && self.state.is_visible_anywhere(id) {
                    self.dispatch(Action::Activate { id });
                }
            }
            if self.input.focus != target {
                self.focus(target);
            }
        }

        let Some(view) = self.view_of(target) else { return };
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
            self.input.capture = None;
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        if msg == WM_MOUSEMOVE && !self.input.tracking {
            self.input.tracking = true;
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
    }

    fn leave(&self, target: Target) {
        if let Some(v) = self.view_of(target) {
            unsafe {
                let _ = v.comp.SendMouseInput(COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(0), 0, POINT::default());
            }
        }
    }

    pub fn mouse_left_window(&mut self) {
        self.input.tracking = false;
        if self.input.capture.is_none() {
            if let Some(h) = self.input.hover.take() {
                self.leave(h);
            }
        }
        if self.input.peek && !self.regions.keep_peek && self.input.capture.is_none() {
            if let Some((lx, ly)) = self.cursor_logical() {
                let ch = self.client.1 as f64 / self.scale;
                // Stay open if the cursor merely touched the 4px left resize border; close if it left.
                if lx < -8.0 || lx > SIDEBAR_WIDTH + 14.0 || ly < 0.0 || ly > ch {
                    self.set_peek(false);
                }
            } else {
                self.set_peek(false);
            }
        }
    }

    fn cursor_logical(&self) -> Option<(f64, f64)> {
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt).ok()?;
            let _ = ScreenToClient(self.hwnd, &mut pt);
            Some((pt.x as f64 / self.scale, pt.y as f64 / self.scale))
        }
    }

    pub fn set_peek(&mut self, on: bool) {
        if self.input.peek != on {
            self.input.peek = on;
            self.send(serde_json::json!({ "kind": "peek", "on": on }));
        }
    }

    pub fn sync_peek_on_collapse(&mut self) {
        self.set_peek(false);
        self.input.peek_waiting = false;
        if self.state.sidebar_collapsed {
            // If the user just clicked the top-left collapse button, wait until the pointer leaves
            // the trigger strip before re-arming so it doesn't bounce back open immediately.
            let at_trigger = self.cursor_logical().is_some_and(|(lx, _)| lx <= 24.0);
            self.input.peek_armed = !at_trigger;
        } else {
            self.input.peek_armed = true;
        }
    }

    pub fn update_peek_hover(&mut self, x: i32, y: i32, buttons_down: bool) {
        if !self.state.sidebar_collapsed || self.fullscreen.is_some() {
            if self.input.peek {
                self.set_peek(false);
            }
            return;
        }
        let (lx, ly) = (x as f64 / self.scale, y as f64 / self.scale);
        let ch = self.client.1 as f64 / self.scale;
        if !self.input.peek {
            if lx > 28.0 {
                self.input.peek_armed = true;
            }
            if self.input.peek_armed && !buttons_down && !self.regions.modal && (-6.0..=16.0).contains(&lx) && ly >= 8.0 && ly <= ch - 4.0 {
                if !self.input.peek_waiting {
                    self.input.peek_waiting = true;
                    self.after(90, |h| {
                        h.input.peek_waiting = false;
                        if !h.state.sidebar_collapsed || h.fullscreen.is_some() || h.regions.modal || h.input.capture.is_some() {
                            return;
                        }
                        if let Some((cx, cy)) = h.cursor_logical() {
                            let ch = h.client.1 as f64 / h.scale;
                            if (-8.0..=22.0).contains(&cx) && cy >= 6.0 && cy <= ch - 2.0 {
                                h.set_peek(true);
                            }
                        }
                    });
                }
            }
        } else if !buttons_down && !self.regions.keep_peek && lx > SIDEBAR_WIDTH + 14.0 {
            self.set_peek(false);
        }
    }

    pub fn capture_lost(&mut self) {
        self.input.capture = None;
    }

    /// WM_SETCURSOR: show the cursor of the view under the mouse. Returns false to fall back.
    pub fn set_cursor(&self) -> bool {
        let Some(view) = self.input.hover.and_then(|t| self.view_of(t)) else { return false };
        let mut cursor = HCURSOR::default();
        unsafe {
            if view.comp.Cursor(&mut cursor).is_err() || cursor.is_invalid() {
                return false;
            }
            SetCursor(Some(cursor));
        }
        true
    }

    pub fn cursor_changed(&self, target: Target) {
        if self.input.hover == Some(target) {
            self.set_cursor();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
