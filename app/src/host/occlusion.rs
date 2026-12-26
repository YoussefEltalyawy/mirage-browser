//! Stops drawing pages nobody can see.
//!
//! Chromium pauses windows that are minimized, fully covered or behind the lock screen, but only
//! for windows it owns. In visual hosting the host has to do it: without this, an animated page
//! keeps the GPU process busy for as long as its tab is selected.
//!
//! A window counts as covered only after `SETTLE`, and as visible again immediately. Window events
//! make the return instant; the timer catches everything they do not report.

use std::cell::Cell;
use std::time::{Duration, Instant};

use serde_json::json;
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{defer, pump_hwnd, Host, TIMER_OCCLUSION};
use crate::state::{WindowId, INSET};

const SETTLE: Duration = Duration::from_secs(2);
const IDLE_MS: u32 = 2_000;
/// While something looks covered, check more often so an unreported change shows pages quickly.
const COVERED_MS: u32 = 500;

#[derive(Default)]
pub struct Occlusion {
    since: Option<Instant>,
    pub covered: bool,
}

thread_local! {
    /// A window is being dragged: whatever it covers may show at any moment.
    static MOVING: Cell<bool> = const { Cell::new(false) };
    static CHECK_QUEUED: Cell<bool> = const { Cell::new(false) };
}

/// Starts watching. The hooks run on this thread and live as long as the process.
pub fn start() {
    unsafe {
        SetTimer(Some(pump_hwnd()), TIMER_OCCLUSION, IDLE_MS, None);
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
        ] {
            let _ = SetWinEventHook(first, last, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        }
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    match event {
        EVENT_SYSTEM_MOVESIZESTART => MOVING.set(true),
        EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_FOREGROUND => MOVING.set(false),
        _ => {}
    }
    if !CHECK_QUEUED.replace(true) {
        defer(|h| {
            CHECK_QUEUED.set(false);
            h.check_occlusion();
        });
    }
}

impl Host {
    pub fn check_occlusion(&mut self) {
        let locked = is_locked();
        let windows: Vec<(WindowId, HWND, i32)> = self.wins.values().map(|w| (w.id, w.hwnd, (INSET * w.scale) as i32)).collect();
        for (id, hwnd, border) in windows {
            let hidden = locked || unsafe { IsIconic(hwnd).as_bool() } || is_cloaked(hwnd) || (!MOVING.get() && is_covered(hwnd, border));
            let Some(win) = self.win_mut(id) else { continue };
            let before = win.occlusion.covered;
            if hidden {
                win.occlusion.covered = win.occlusion.since.get_or_insert_with(Instant::now).elapsed() >= SETTLE;
            } else {
                win.occlusion = Occlusion::default();
            }
            let covered = win.occlusion.covered;
            if covered != before {
                self.send_to(id, json!({ "kind": "covered", "on": covered }));
            }
        }
        self.sync_paused_views();
        let ms = if self.wins.values().any(|w| w.occlusion.since.is_some()) { COVERED_MS } else { IDLE_MS };
        unsafe {
            SetTimer(Some(pump_hwnd()), TIMER_OCCLUSION, ms, None);
        }
    }

    /// Runs on every check, so tabs opened, moved or silenced while covered are picked up too.
    fn sync_paused_views(&mut self) {
        let paused: Vec<_> = self
            .views
            .iter()
            .map(|(&id, view)| {
                let covered = self.win(view.win).is_some_and(|w| w.occlusion.covered);
                (id, covered && !self.must_keep_drawing(id))
            })
            .collect();
        for (id, paused) in paused {
            if let Some(view) = self.views.get_mut(&id) {
                view.set_paused(paused);
            }
        }
    }

    /// Players may stop when their page is hidden, and agents work on pages nobody is watching.
    fn must_keep_drawing(&self, id: crate::state::TabId) -> bool {
        self.state.tab(id).is_none_or(|t| {
            t.audible
                || self
                    .state
                    .space(t.space)
                    .is_some_and(|s| s.agent.is_some() || crate::state::is_agent_profile(&s.profile))
        })
    }
}

/// The lock screen (and the secure prompt) run on a desktop this process cannot open.
fn is_locked() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(desktop) => {
                let _ = CloseDesktop(desktop);
                false
            }
            Err(_) => true,
        }
    }
}

struct Above {
    target: HWND,
    reached: bool,
    rects: Vec<RECT>,
}

/// `border` is the empty margin around the page: a sliver of it showing does not count, or windows
/// of nearly the same size would never cover each other.
fn is_covered(hwnd: HWND, border: i32) -> bool {
    if unsafe { GetForegroundWindow() } == hwnd {
        return false;
    }
    let Some(frame) = frame_of(hwnd) else { return false };
    let screen = unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT { left: x, top: y, right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    };
    let mut above = Above { target: hwnd, reached: false, rects: Vec::new() };
    unsafe {
        // Front to back; stops (and reports an error) at our own window.
        let _ = EnumWindows(Some(collect_above), LPARAM(&mut above as *mut Above as isize));
    }
    above.reached && fully_covered(intersect(shrink(frame, border), screen), &above.rects)
}

unsafe extern "system" fn collect_above(hwnd: HWND, data: LPARAM) -> BOOL {
    let above = &mut *(data.0 as *mut Above);
    if hwnd == above.target {
        above.reached = true;
        return false.into();
    }
    if is_opaque(hwnd) {
        above.rects.extend(frame_of(hwnd));
    }
    true.into()
}

/// Overlays, tooltips and see-through windows never count as covering.
unsafe fn is_opaque(hwnd: HWND) -> bool {
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return false;
    }
    let style = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
    if (style & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW)).0 != 0 || is_cloaked(hwnd) {
        return false;
    }
    if (style & WS_EX_LAYERED).0 == 0 {
        return true;
    }
    // Many apps are layered yet solid. The call fails for windows with per-pixel transparency.
    let (mut alpha, mut flags) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok() && flags == LWA_ALPHA && alpha == 255
}

/// On another virtual desktop, or a suspended store app.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as _, 4) };
    cloaked != 0
}

/// Visible bounds, without the invisible resize borders `GetWindowRect` includes.
fn frame_of(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rect as *mut RECT as _, std::mem::size_of::<RECT>() as u32).ok()?;
    }
    (!is_empty(&rect)).then_some(rect)
}

fn is_empty(r: &RECT) -> bool {
    r.right <= r.left || r.bottom <= r.top
}

fn intersect(a: RECT, b: RECT) -> RECT {
    RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) }
}

fn shrink(r: RECT, by: i32) -> RECT {
    RECT { left: r.left + by, top: r.top + by, right: r.right - by, bottom: r.bottom - by }
}

/// Cuts every window out of `target`; covered when nothing is left.
fn fully_covered(target: RECT, windows: &[RECT]) -> bool {
    let mut left = vec![target];
    for w in windows {
        left = left
            .into_iter()
            .flat_map(|r| {
                let cut = intersect(r, *w);
                if is_empty(&cut) {
                    return vec![r];
                }
                vec![
                    RECT { bottom: cut.top, ..r },
                    RECT { top: cut.bottom, ..r },
                    RECT { top: cut.top, bottom: cut.bottom, right: cut.left, ..r },
                    RECT { top: cut.top, bottom: cut.bottom, left: cut.right, ..r },
                ]
            })
            .filter(|r| !is_empty(r))
            .collect();
    }
    left.iter().all(is_empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn covered_only_when_no_pixel_shows() {
        let target = r(0, 0, 100, 100);
        assert!(!fully_covered(target, &[]));
        assert!(fully_covered(target, &[r(-5, -5, 105, 105)]));
        assert!(fully_covered(target, &[target]));
        assert!(!fully_covered(target, &[r(0, 0, 100, 99)]));
        assert!(!fully_covered(target, &[r(200, 0, 300, 100)]));
    }

    #[test]
    fn several_windows_cover_together() {
        let target = r(0, 0, 100, 100);
        assert!(fully_covered(target, &[r(0, 0, 60, 100), r(50, 0, 100, 100)]));
        assert!(!fully_covered(target, &[r(0, 0, 50, 100), r(51, 0, 100, 100)]));
        // A hole in the middle still shows.
        assert!(!fully_covered(target, &[r(0, 0, 100, 40), r(0, 60, 100, 100), r(0, 0, 40, 100), r(60, 0, 100, 100)]));
    }

    #[test]
    fn a_sliver_of_border_does_not_count_as_visible() {
        let (mirage, other) = (r(104, 69, 1826, 1012), r(105, 69, 1828, 1014));
        assert!(!fully_covered(mirage, &[other]));
        assert!(fully_covered(shrink(mirage, 8), &[other]));
        assert!(!fully_covered(shrink(mirage, 8), &[r(120, 69, 1828, 1014)]));
    }

    #[test]
    fn a_window_entirely_off_screen_has_nothing_to_show() {
        assert!(fully_covered(intersect(r(-500, 0, -100, 100), r(0, 0, 1920, 1080)), &[]));
    }
}
