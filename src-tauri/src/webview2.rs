//! Direct WebView2 COM access for things Tauri doesn't expose: accelerator keys, navigation
//! state, favicons, audio state, memory targeting, suspension and corner clipping.

use base64::Engine;
use tauri::{AppHandle, PhysicalSize, Webview};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CapturePreviewCompletedHandler, TrySuspendCompletedHandler, DocumentTitleChangedEventHandler, FaviconChangedEventHandler,
    GetFaviconCompletedHandler, HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, SourceChangedEventHandler,
};
use windows::core::{Interface, BOOL, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};

use crate::browser::{self, Nav, TabId};

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

fn pressed(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn with_core(webview: &Webview, f: impl FnOnce(ICoreWebView2Controller, ICoreWebView2) -> windows::core::Result<()> + Send + 'static) {
    let _ = webview.with_webview(move |pw| unsafe {
        let controller = pw.controller();
        if let Ok(core) = controller.CoreWebView2() {
            if let Err(e) = f(controller, core) {
                eprintln!("[mirage] webview2: {e}");
            }
        }
    });
}

/// Wires WebView2 events of a tab to the browser state. Runs on the main thread.
pub fn attach(webview: &Webview, app: AppHandle, id: TabId) {
    with_core(webview, move |controller, core| unsafe { attach_inner(&controller, &core, app, id) });
}

unsafe fn attach_inner(
    controller: &ICoreWebView2Controller,
    core: &ICoreWebView2,
    app: AppHandle,
    id: TabId,
) -> windows::core::Result<()> {
    let mut token = 0i64;

    let a = app.clone();
    controller.add_AcceleratorKeyPressed(
        &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                return Ok(());
            }
            let mut vk = 0u32;
            args.VirtualKey(&mut vk)?;
            let Some(action) = browser::shortcut(vk, pressed(VK_CONTROL), pressed(VK_SHIFT), pressed(VK_MENU)) else {
                return Ok(());
            };
            args.SetHandled(true)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            let repeat = status.WasKeyDown.as_bool();
            if !repeat || matches!(action, browser::Action::NextTab | browser::Action::PrevTab) {
                browser::spawn(&a, action);
            }
            Ok(())
        })),
        &mut token,
    )?;

    // Popup policy. Wry's own handler runs first but defers its decision, so this runs before
    // `on_new_window` in browser.rs and can tell it whether to allow a real popup.
    let a = app.clone();
    core.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut user = BOOL(0);
            args.IsUserInitiated(&mut user)?;
            let mut p = PWSTR::null();
            args.Uri(&mut p)?;
            let uri = take(p);
            let web = uri.starts_with("https://") || uri.starts_with("http://") || uri == "about:blank";
            if !user.as_bool() || !web {
                return Ok(());
            }
            let mut sized = BOOL(0);
            if let Ok(f) = args.WindowFeatures() {
                f.HasSize(&mut sized)?;
            }
            if sized.as_bool() {
                // Sized `window.open` (OAuth, payments): keep a real popup so `window.opener` works.
                browser::allow_popup(&a, id);
            } else if uri != "about:blank" {
                browser::spawn(&a, browser::Action::NewTab { url: Some(uri) });
            }
            Ok(())
        })),
        &mut token,
    )?;

    let a = app.clone();
    core.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |wv, _| {
            let Some(wv) = wv else { return Ok(()) };
            let mut p = PWSTR::null();
            wv.Source(&mut p)?;
            let url = take(p);
            if url.is_empty() {
                return Ok(());
            }
            browser::update_tab(&a, id, |t| t.url != url && { t.url = url; true });
            Ok(())
        })),
        &mut token,
    )?;

    let a = app.clone();
    core.add_HistoryChanged(
        &HistoryChangedEventHandler::create(Box::new(move |wv, _| {
            let Some(wv) = wv else { return Ok(()) };
            let (mut back, mut fwd) = (BOOL(0), BOOL(0));
            wv.CanGoBack(&mut back)?;
            wv.CanGoForward(&mut fwd)?;
            let (back, fwd) = (back.as_bool(), fwd.as_bool());
            browser::update_tab(&a, id, |t| {
                let changed = t.can_go_back != back || t.can_go_forward != fwd;
                t.can_go_back = back;
                t.can_go_forward = fwd;
                changed
            });
            Ok(())
        })),
        &mut token,
    )?;

    let a = app.clone();
    core.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, _| {
            browser::update_tab(&a, id, |t| !t.loading && { t.loading = true; true });
            Ok(())
        })),
        &mut token,
    )?;

    let a = app.clone();
    core.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            browser::update_tab(&a, id, |t| t.loading && { t.loading = false; true });
            Ok(())
        })),
        &mut token,
    )?;

    let a = app.clone();
    core.add_DocumentTitleChanged(
        &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
            let Some(wv) = wv else { return Ok(()) };
            let mut p = PWSTR::null();
            wv.DocumentTitle(&mut p)?;
            let title = take(p);
            browser::update_tab(&a, id, |t| t.title != title && { t.title = title; true });
            Ok(())
        })),
        &mut token,
    )?;

    if let Ok(core15) = core.cast::<ICoreWebView2_15>() {
        let a = app.clone();
        core15.add_FaviconChanged(
            &FaviconChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv.and_then(|w| w.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
                let mut p = PWSTR::null();
                wv.FaviconUri(&mut p)?;
                if take(p).is_empty() {
                    browser::update_tab(&a, id, |t| t.favicon.take().is_some());
                    return Ok(());
                }
                let a = a.clone();
                wv.GetFavicon(
                    COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                    &GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                        hr?;
                        let data = stream.map(|s| read_stream(&s)).unwrap_or_default();
                        let icon = (!data.is_empty()).then(|| {
                            format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(data))
                        });
                        browser::update_tab(&a, id, |t| t.favicon != icon && { t.favicon = icon; true });
                        Ok(())
                    })),
                )
            })),
            &mut token,
        )?;
    }

    if let Ok(core8) = core.cast::<ICoreWebView2_8>() {
        let a = app.clone();
        core8.add_IsDocumentPlayingAudioChanged(
            &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv.and_then(|w| w.cast::<ICoreWebView2_8>().ok()) else { return Ok(()) };
                let mut playing = BOOL(0);
                wv.IsDocumentPlayingAudio(&mut playing)?;
                let playing = playing.as_bool();
                // Restart the idle clock either way, so a tab that just stopped playing isn't
                // discarded immediately for time it spent exempt.
                browser::update_tab(&a, id, |t| {
                    t.audible != playing && {
                        t.audible = playing;
                        t.last_active = crate::state::now_ms();
                        true
                    }
                });
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

const MAX_FAVICON: usize = 64 * 1024;

fn read_stream(stream: &IStream) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let mut read = 0u32;
        let hr = unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read)) };
        if hr.is_err() || read == 0 {
            break;
        }
        if out.len() > MAX_FAVICON {
            return Vec::new();
        }
        out.extend_from_slice(&chunk[..read as usize]);
    }
    out
}

pub fn nav(webview: &Webview, nav: Nav) {
    with_core(webview, move |_, core| unsafe {
        match nav {
            Nav::Back => core.GoBack(),
            Nav::Forward => core.GoForward(),
            Nav::Reload => core.Reload(),
            Nav::Stop => core.Stop(),
        }
    });
}

/// Stops WebView2's built-in browser shortcuts (F5, Ctrl+R/F/P, zoom...) acting on the chrome UI.
pub fn disable_browser_keys(webview: &Webview) {
    with_core(webview, |_, core| unsafe {
        core.Settings()?.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)
    });
}

/// Hints Chromium to trim memory for hidden tabs (and restore normal for visible ones).
pub fn set_background(webview: &Webview, background: bool) {
    with_core(webview, move |_, core| unsafe {
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let level = if background {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            core19.SetMemoryUsageTargetLevel(level)?;
        }
        Ok(())
    });
}

/// Clips the webview's host window to a rounded rect so it matches the content card.
pub fn round_corners(webview: &Webview, size: PhysicalSize<i32>, radius: i32) {
    with_core(webview, move |controller, _| unsafe {
        let mut hwnd = HWND::default();
        controller.ParentWindow(&mut hwnd)?;
        let d = radius * 2;
        let rgn = CreateRoundRectRgn(0, 0, size.width + 1, size.height + 1, d, d);
        // The system owns the region after a successful SetWindowRgn.
        SetWindowRgn(hwnd, Some(rgn), true);
        Ok(())
    });
}

/// Freezes a hidden tab's page. WebView2 refuses (harmlessly) if it is visible or playing media,
/// and resumes it automatically when it becomes visible again.
pub fn try_suspend(webview: &Webview) {
    with_core(webview, |_, core| unsafe {
        core.cast::<ICoreWebView2_3>()?
            .TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))))
    });
}

/// Captures the tab as JPEG for the command bar backdrop. `done` gets empty bytes on failure.
pub fn capture(webview: &Webview, done: impl FnOnce(Vec<u8>) + Send + 'static) {
    let _ = webview.with_webview(move |pw| unsafe {
        let run = || -> windows::core::Result<()> {
            let core = pw.controller().CoreWebView2()?;
            let stream = CreateStreamOnHGlobal(Default::default(), true)?;
            let s = stream.clone();
            let mut done = Some(done);
            core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                &stream,
                &CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                    let bytes = if hr.is_ok() && s.Seek(0, STREAM_SEEK_SET, None).is_ok() { read_all(&s) } else { Vec::new() };
                    if let Some(done) = done.take() {
                        done(bytes);
                    }
                    Ok(())
                })),
            )
        };
        if let Err(e) = run() {
            eprintln!("[mirage] capture failed: {e}");
        }
    });
}

fn read_all(stream: &IStream) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let mut read = 0u32;
        let hr = unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read)) };
        if hr.is_err() || read == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..read as usize]);
    }
    out
}
