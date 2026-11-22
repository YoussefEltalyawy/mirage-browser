//! Input routing. With visual hosting there is a single HWND, so we decide which webview a
//! mouse event belongs to (popup > chrome UI overlays > page > chrome UI) and forward it.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{Host, Target};

pub const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Debug)]
pub struct InputState {
    /// Target holding the mouse while a button is down (drags leave the view).
    pub capture: Option<Target>,
    pub hover: Option<Target>,
    pub focus: Target,
    pub tracking: bool,
}

impl Default for InputState {
    fn default() -> Self {
        Self { capture: None, hover: None, focus: Target::Ui, tracking: false }
    }
}

fn contains(r: &[f64; 4], x: f64, y: f64) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

impl Host {
    pub fn target_at(&self, x: i32, y: i32) -> Target {
        if self.popup.as_ref().is_some_and(|p| p.view.contains(x, y)) {
            return Target::Popup;
        }
        let page = self.visible_tab();
        if self.fullscreen.is_some() {
            return page.map_or(Target::Ui, Target::Tab);
        }
        if self.regions.modal {
            return Target::Ui;
        }
        let (lx, ly) = (x as f64 / self.scale, y as f64 / self.scale);
        if self.regions.overlays.iter().any(|r| contains(r, lx, ly)) {
            return Target::Ui;
        }
        match page {
            Some(id) if self.views.get(&id).is_some_and(|v| v.contains(x, y)) => Target::Tab(id),
            _ => Target::Ui,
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
        // Wheel goes to whatever is under the pointer even during a drag.
        let target = match self.input.capture {
            Some(t) if msg != WM_MOUSEWHEEL && msg != WM_MOUSEHWHEEL => t,
            _ => self.target_at(pt.x, pt.y),
        };

        if self.input.capture.is_none() && self.input.hover.is_some_and(|h| h != target) {
            self.leave(self.input.hover.unwrap());
        }
        self.input.hover = Some(target);

        if down {
            if self.popup.is_some() && target != Target::Popup {
                self.close_popup();
            }
            unsafe {
                SetCapture(self.hwnd);
            }
            self.input.capture = Some(target);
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
