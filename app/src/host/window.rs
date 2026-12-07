//! The top-level window: frameless but fully native (resize borders, Aero Snap, Windows 11
//! snap layouts on the maximize button, DWM shadow and rounded corners, Mica backdrop).

use windows::core::{w, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::input::WM_MOUSELEAVE;
use crate::state::{Action, TabId, WindowId};
use super::{drain, run_posted, with_host, Fullscreen, Host, WM_APP_DRAIN, WM_APP_RUN};

const CLASS: PCWSTR = w!("MirageWindow");
const PUMP_CLASS: PCWSTR = w!("MiragePump");
const MIN_W: i32 = 640;
const MIN_H: i32 = 420;
/// Second instances send URLs/commands with this WM_COPYDATA id.
pub const COPYDATA_OPEN: usize = 0x4D49;

/// Optional window geometry requested at launch (tab tear-off, cascade).
pub struct WindowGeom {
    pub pos: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
}

pub fn create(geom: Option<WindowGeom>, secondary: bool, win_id: WindowId) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let icon_big = LoadImageW(Some(instance.into()), PCWSTR(1 as _), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_DEFAULTCOLOR)
            .map(|h| HICON(h.0))
            .unwrap_or_default();
        let icon_sm = LoadImageW(
            Some(instance.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or(icon_big);
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon_big,
            hIconSm: icon_sm,
            ..Default::default()
        });
        // Size in logical pixels for the primary monitor's DPI, centered — unless the launch
        // asked for a specific position (tab tear-off at the cursor) or a cascade offset.
        let dpi = GetDpiForSystem() as i32;
        let (w, h) = ((1280 * dpi / 96), (820 * dpi / 96));
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (mut x, mut y) = ((sw - w).max(0) / 2, (sh - h).max(0) / 2);
        let (mut w, mut h) = (w, h);
        let geom = geom.unwrap_or(WindowGeom { pos: None, size: None });
        if let Some((px, py)) = geom.pos {
            // Tear-off: monitor at the cursor, centered on it horizontally, near its top,
            // clamped fully inside the work area.
            let monitor = MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut mi);
            let mdpi = dpi; // per-monitor-aware: WM_DPICHANGED corrects the rest after creation
            if let Some((sw2, sh2)) = geom.size {
                (w, h) = (sw2.max(MIN_W), sh2.max(MIN_H));
            } else {
                (w, h) = ((1280 * mdpi / 96), (820 * mdpi / 96));
            }
            let work = mi.rcWork;
            x = px - w / 2;
            y = py - 20;
            x = x.max(work.left).min((work.right - w).max(work.left));
            y = y.max(work.top).min((work.bottom - h).max(work.top));
        } else if let Some((sw2, sh2)) = geom.size {
            (w, h) = (sw2.max(MIN_W), sh2.max(MIN_H));
            x = ((sw - w).max(0)) / 2;
            y = ((sh - h).max(0)) / 2;
            if secondary {
                let off = ((std::process::id() % 5) as i32 + 1) * 36;
                x = (x + off).min((sw - w - 8).max(0));
                y = (y + off).min((sh - h - 8).max(0));
            }
        } else if secondary {
            let off = ((std::process::id() % 5) as i32 + 1) * 36;
            x = (x + off).min((sw - w - 8).max(0));
            y = (y + off).min((sh - h - 8).max(0));
        }
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            w!("Mirage"),
            // No WS_SYSMENU: with the frame extended over the client, DWM would otherwise paint its
            // own caption buttons under ours. Thick frame + min/max boxes keep resize and snap.
            WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 & !WS_SYSMENU.0),
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            Some(win_id as usize as *const std::ffi::c_void),
        )?;
        apply_theme(hwnd);
        // Extend the DWM frame over the whole client area: the Mica backdrop shows wherever the
        // chrome UI is transparent, and DWM keeps the shadow and rounded corners.
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        let backdrop = DWMSBT_MAINWINDOW;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const _ as _, std::mem::size_of_val(&backdrop) as u32);
        // Recompute the frame now that WM_NCCALCSIZE removes the caption.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        Ok(hwnd)
    }
}

pub fn create_pump(title: &windows::core::HSTRING) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(pump_wndproc),
            hInstance: instance.into(),
            lpszClassName: PUMP_CLASS,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PUMP_CLASS,
            title,
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )?;
        super::set_pump_hwnd(hwnd);
        Ok(hwnd)
    }
}

fn dark_mode() -> bool {
    use windows::Win32::System::Registry::*;
    let mut value = 1u32;
    let mut size = 4u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut _ as _),
            Some(&mut size),
        );
    }
    value == 0
}

static THEME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 0 = follow Windows, 1 = light, 2 = dark.
pub fn set_theme_override(mode: u8) {
    THEME.store(mode, std::sync::atomic::Ordering::Relaxed);
}

pub fn apply_theme(hwnd: HWND) {
    let dark = match THEME.load(std::sync::atomic::Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => dark_mode(),
    };
    let dark: BOOL = dark.into();
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
    }
}

pub fn apply_backdrop(hwnd: HWND, material: &str) {
    let backdrop = match material {
        "acrylic" => DWMSBT_TRANSIENTWINDOW,
        "solid" => DWMSBT_NONE,
        _ => DWMSBT_MAINWINDOW,
    };
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const _ as _, std::mem::size_of_val(&backdrop) as u32);
    }
}

fn frame_thickness(hwnd: HWND) -> (i32, i32) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad)
    }
}

fn contains(r: &[f64; 4], x: f64, y: f64) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

impl Host {
    fn hit_test(&self, w: WindowId, x: i32, y: i32) -> u32 {
        let Some(win) = self.win(w) else { return HTCLIENT };
        if win.fullscreen.is_some() {
            return HTCLIENT;
        }
        let maximized = unsafe { IsZoomed(win.hwnd).as_bool() };
        let (width, height) = win.client;
        if !maximized {
            let (bx, _) = frame_thickness(win.hwnd);
            // A thinner top band (and left band when the sidebar is collapsed) leaves room to drag
            // by the top edge and hover-peek at the left edge without fighting an 8px resize zone.
            let thin = unsafe { GetSystemMetricsForDpi(SM_CYFRAME, GetDpiForWindow(win.hwnd)) };
            let lx_band = if self.state.sidebar_collapsed_of(w) { thin } else { bx };
            let (l, r, t, b) = (x < lx_band, x >= width - bx, y < thin, y >= height - bx);
            match (l, r, t, b) {
                (true, _, true, _) => return HTTOPLEFT,
                (_, true, true, _) => return HTTOPRIGHT,
                (true, _, _, true) => return HTBOTTOMLEFT,
                (_, true, _, true) => return HTBOTTOMRIGHT,
                (true, ..) => return HTLEFT,
                (_, true, ..) => return HTRIGHT,
                (_, _, true, _) => return HTTOP,
                (_, _, _, true) => return HTBOTTOM,
                _ => {}
            }
        }
        if win.regions.modal || win.popup.is_some() {
            return HTCLIENT;
        }
        let (lx, ly) = (x as f64 / win.scale, y as f64 / win.scale);
        // Overlay regions (menus, popovers) take UI input even where they cover a drag strip,
        // so they must stay client area or clicks become HTCAPTION and start a window move.
        if win.regions.overlays.iter().any(|r| contains(r, lx, ly)) {
            return HTCLIENT;
        }
        if win.regions.max.is_some_and(|r| contains(&r, lx, ly)) {
            return HTMAXBUTTON;
        }
        if win.regions.drag.iter().any(|r| contains(r, lx, ly)) {
            return HTCAPTION;
        }
        HTCLIENT
    }

    pub fn on_resize(&mut self, w: WindowId) {
        let Some(win) = self.win(w) else { return };
        let hwnd = win.hwnd;
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rc);
            let scale = GetDpiForWindow(hwnd) as f64 / 96.0;
            if let Some(win) = self.win_mut(w) {
                win.scale = scale;
                win.client = (rc.right, rc.bottom);
            }
        }
        self.layout(w, false);
        self.emit_window(w);
    }

    pub fn window_op(&mut self, w: WindowId, op: &str) {
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        unsafe {
            match op {
                "minimize" => {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                "toggleMaximize" => {
                    let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
                "close" => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ if op == "exitFullscreen" => self.exit_fullscreen(w),
                _ => {}
            }
        }
    }

    pub fn enter_fullscreen(&mut self, w: WindowId, tab: Option<TabId>) {
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        if self.win(w).is_some_and(|win| win.fullscreen.is_some()) {
            return;
        }
        unsafe {
            let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut placement);
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut mi);
            if let Some(win) = self.win_mut(w) {
                win.fullscreen = Some(Fullscreen { tab, placement, style });
            }
            // Drop WS_MAXIMIZE too, or WM_NCCALCSIZE keeps insetting the client for a maximized frame.
            SetWindowLongW(hwnd, GWL_STYLE, style & !((WS_OVERLAPPEDWINDOW.0 | WS_MAXIMIZE.0) as i32) | WS_POPUP.0 as i32);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        }
        self.set_peek(w, false);
        self.sync_ui_layer_opacity(w);
        self.on_resize(w);
    }

    pub fn exit_fullscreen(&mut self, w: WindowId) {
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        let Some(fs) = self.win_mut(w).and_then(|win| win.fullscreen.take()) else { return };
        unsafe {
            // Restore the frame without WS_MAXIMIZE; the placement's showCmd re-maximizes if needed.
            SetWindowLongW(hwnd, GWL_STYLE, fs.style & !(WS_MAXIMIZE.0 as i32));
            let _ = SetWindowPlacement(hwnd, &fs.placement);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
        self.sync_ui_layer_opacity(w);
        // Tell the page it left fullscreen (e.g. the user pressed Esc in our UI or switched
        // tabs) — on the tab that actually entered fullscreen, even if we already switched away.
        if let Some(v) = fs.tab.or_else(|| self.state.active_in(self.state.space_of(w))).and_then(|id| self.views.get(&id)) {
            unsafe {
                let _ = v.core.ExecuteScript(windows::core::w!("document.fullscreenElement && document.exitFullscreen()"), None);
            }
        }
        // A split partner hidden for fullscreen becomes visible again at its normal rect.
        for id in self.state.visible_tabs_in(self.state.space_of(w)) {
            if self.views.get(&id).is_some_and(|v| !v.visible) {
                let rect = self.tab_rect(w, id);
                let radius = self.radius(w);
                if let Some(v) = self.views.get_mut(&id) {
                    v.set_rect(rect, radius);
                    v.set_visible(true);
                }
            }
        }
        self.commit();
        self.on_resize(w);
    }

    pub fn close_window(&mut self, w: WindowId) -> Option<HWND> {
        if self.wins.len() <= 1 {
            return None;
        }
        self.focus_from_window(w);
        self.dispatch(Action::CloseWindow { id: w });
        let mut win = self.wins.remove(&w)?;
        if let Some(popup) = win.popup.take() {
            popup.view.close(&win.popup_layer);
        }
        if let Some(ui) = win.ui.take() {
            ui.close(&win.ui_layer);
        }
        Some(win.hwnd)
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let w = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as WindowId;
    match msg {
        WM_NCCREATE => {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCCALCSIZE if wparam.0 != 0 => {
            // Client area = whole window (no caption). When maximized Windows positions the
            // window past the monitor edges by the frame thickness; pull the client back in.
            if IsZoomed(hwnd).as_bool() {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let (fx, fy) = frame_thickness(hwnd);
                params.rgrc[0].left += fx;
                params.rgrc[0].right -= fx;
                params.rgrc[0].top += fy;
                params.rgrc[0].bottom -= fy;
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            match with_host(|h| h.hit_test(w, pt.x, pt.y)) {
                Some(hit) => LRESULT(hit as isize),
                None => LRESULT(HTCLIENT as isize),
            }
        }
        // The maximize button is HTMAXBUTTON (for snap layouts), so it gets non-client messages.
        WM_NCLBUTTONDOWN if wparam.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wparam.0 as u32 == HTMAXBUTTON => {
            with_host(|h| h.window_op(w, "toggleMaximize"));
            LRESULT(0)
        }
        WM_NCMOUSEMOVE => {
            let over = wparam.0 as u32 == HTMAXBUTTON;
            let mut pt = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: ((lparam.0 >> 16) & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(hwnd, &mut pt);
            with_host(|h| {
                h.send_to(w, serde_json::json!({ "kind": "maxHover", "on": over }));
                h.update_peek_hover(w, pt.x, pt.y, false);
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        0x02A2 /* WM_NCMOUSELEAVE */ => {
            with_host(|h| h.send_to(w, serde_json::json!({ "kind": "maxHover", "on": false })));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            if with_host(|h| h.on_resize(w)).is_none() {
                super::defer(move |h| h.on_resize(w));
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd) as i32;
            info.ptMinTrackSize = POINT { x: (MIN_W * dpi / 96), y: (MIN_H * dpi / 96) };
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
        | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK | WM_XBUTTONDOWN | WM_XBUTTONUP
        | WM_XBUTTONDBLCLK | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            with_host(|h| h.route_mouse(w, msg, wparam, lparam));
            if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP | WM_XBUTTONDBLCLK) {
                LRESULT(1)
            } else {
                LRESULT(0)
            }
        }
        WM_MOUSELEAVE => {
            with_host(|h| h.mouse_left_window(w));
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_host(|h| h.capture_lost(w));
            LRESULT(0)
        }
        WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
            if with_host(|h| h.set_cursor(w)).unwrap_or(false) {
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_SETFOCUS => {
            super::defer(move |h| {
                if let Some(target) = h.win(w).map(|win| win.input.focus) {
                    h.focus(w, target);
                }
            });
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xffff) != 0;
            super::defer(move |h| {
                if active {
                    h.focus_from_window(w);
                }
                h.send_to(w, serde_json::json!({ "kind": "active", "on": active }));
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETTINGCHANGE => {
            apply_theme(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            if with_host(|h| h.wins.len() > 1) == Some(true) {
                match with_host(|h| h.close_window(w)) {
                    Some(Some(closing)) => {
                        let _ = DestroyWindow(closing);
                    }
                    Some(None) => {}
                    None => {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            } else {
                match super::uninstall() {
                    // Re-entered (e.g. during a COM wait): try again from the message loop.
                    None => {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    Some(host) => {
                        if let Some(mut h) = host {
                            h.shutdown();
                        }
                        let _ = DestroyWindow(super::pump_hwnd());
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if with_host(|h| h.wins.is_empty()).unwrap_or(true) {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn pump_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_DRAIN => {
            drain();
            LRESULT(0)
        }
        WM_APP_RUN => {
            run_posted(lparam);
            LRESULT(0)
        }
        WM_TIMER => {
            let id = wparam.0;
            super::defer(move |h| h.on_timer(id));
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lparam.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT);
            if cds.dwData == COPYDATA_OPEN && !cds.lpData.is_null() {
                let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                let args = String::from_utf8_lossy(bytes).into_owned();
                super::defer(move |h| h.open_args(&args));
                return LRESULT(1);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
