//! Built-in screenshots: visible area, full page (DevTools protocol), or a dragged region.
//! Supports Copy & Save, Copy Only, or Save Only, with a configurable save directory.

use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler};
use windows::core::{w, Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{defer, tabs::read_stream, Host, Target};
use crate::state::{Action, TabId, WindowId};

/// Converts a window-space region (logical px) to a capture crop rect in the
/// view's physical pixels. The view rect is subtracted because CapturePreview
/// captures the whole webview — in fullscreen that IS the window, but normally
/// the view is offset by the sidebar. Fully border-collapsed picks collapse to 1 px.
fn region_to_crop(region: [f64; 4], scale: f64, view_rect: RECT) -> WICRect {
    let [x, y, w, h] = region;
    let s = scale;
    let left = ((x * s).round() as i32 - view_rect.left).max(0);
    let top = ((y * s).round() as i32 - view_rect.top).max(0);
    let right = (((x + w) * s).round() as i32 - view_rect.left).max(left + 1);
    let bottom = (((y + h) * s).round() as i32 - view_rect.top).max(top + 1);
    WICRect { X: left, Y: top, Width: right - left, Height: bottom - top }
}

fn region_tab(region: [f64; 4], scale: f64, views: &[(TabId, RECT)], fallback: TabId) -> TabId {
    let [x, y, w, h] = region;
    let cx = ((x + w / 2.0) * scale).round() as i32;
    let cy = ((y + h / 2.0) * scale).round() as i32;
    views
        .iter()
        .find_map(|(id, rect)| (cx >= rect.left && cx < rect.right && cy >= rect.top && cy < rect.bottom).then_some(*id))
        .unwrap_or(fallback)
}

/// Keeps a crop inside the captured bitmap: position clamps first (a pick fully
/// past the right/bottom edge must still yield a valid 1-px strip at the edge),
/// then the size is clamped to what's left of the bitmap.
fn clamp_crop(r: WICRect, w: u32, h: u32) -> WICRect {
    let x = r.X.clamp(0, (w as i32 - 1).max(0));
    let y = r.Y.clamp(0, (h as i32 - 1).max(0));
    WICRect {
        X: x,
        Y: y,
        Width: r.Width.clamp(1, (w as i32 - x).max(1)),
        Height: r.Height.clamp(1, (h as i32 - y).max(1)),
    }
}

const MAX_PNG: usize = 256 * 1024 * 1024;
/// Chromium can't capture taller than this in one image.
const MAX_FULL_HEIGHT: f64 = 16384.0;

pub fn default_pictures_dir() -> PathBuf {
    unsafe {
        let base = SHGetKnownFolderPath(&FOLDERID_Pictures, KNOWN_FOLDER_FLAG(0), None)
            .ok()
            .map(|p| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as _));
                PathBuf::from(s)
            })
            .unwrap_or_else(std::env::temp_dir);
        base.join("Mirage")
    }
}

fn pick_folder(hwnd: HWND, initial: &std::path::Path) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().unwrap_or_default();
        let _ = dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST);
        let _ = dlg.SetTitle(w!("Choose Screenshot Folder"));
        if initial.exists() {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(initial.as_os_str()), None) {
                let _ = dlg.SetFolder(&folder);
            }
        }
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

impl Host {
    pub fn emit_screenshot_info(&self) {
        self.broadcast(json!({
            "kind": "screenshotInfo",
            "defaultDir": default_pictures_dir().display().to_string(),
        }));
    }

    pub fn effective_screenshot_dir(&self) -> PathBuf {
        let custom = self.state.settings.screenshot_dir.trim();
        if custom.is_empty() {
            default_pictures_dir()
        } else {
            PathBuf::from(custom)
        }
    }

    pub fn pick_screenshot_dir(&mut self, w: WindowId) {
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        let current = self.effective_screenshot_dir();
        super::run_unborrowed(move || {
            if let Some(chosen) = pick_folder(hwnd, &current) {
                defer(move |h| {
                    h.focus_from_window(w);
                    h.dispatch(Action::UpdateSettings {
                        patch: json!({ "screenshotDir": chosen.display().to_string() }),
                    });
                });
            }
        });
    }

    pub fn open_screenshot_dir(&self) {
        let dir = self.effective_screenshot_dir();
        let _ = std::fs::create_dir_all(&dir);
        unsafe {
            let path = HSTRING::from(dir.as_os_str());
            ShellExecuteW(None, w!("open"), &path, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }

    pub fn screenshot(&mut self, w: WindowId, id: TabId, mode: &str, region: Option<[f64; 4]>) {
        let Some(win) = self.win(w) else { return };
        let id = if let Some(region) = region {
            let views: Vec<_> = self
                .state
                .visible_tabs_in(self.state.space_of(w))
                .into_iter()
                .filter_map(|tab| self.views.get(&tab).filter(|v| v.win == w && v.visible).map(|v| (tab, v.rect)))
                .collect();
            region_tab(region, win.scale, &views, id)
        } else {
            id
        };
        let Some(v) = self.views.get(&id) else { return };
        // Region: convert the window-space selection to page-local physical pixels.
        let crop = region.map(|r| region_to_crop(r, win.scale, v.rect));
        let core = v.core.clone();
        if mode == "full" {
            full_page(w, core);
        } else {
            visible(w, core, crop);
        }
        // The picker had taken UI focus; hand the keyboard back to the page so
        // Space/arrows/Esc/F keep working in e.g. fullscreen video.
        self.focus(w, Target::Tab(id));
    }

    fn screenshot_done(&mut self, w: WindowId, result: Result<Vec<u8>, String>) {
        let action = self.state.settings.screenshot_action.as_str();
        let dir = self.effective_screenshot_dir();
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        let msg = match result.and_then(|png| finish(hwnd, &png, action, &dir)) {
            Ok((path, copied, thumb)) => json!({
                "kind": "screenshot",
                "path": path,
                "copied": copied,
                "thumb": thumb,
            }),
            Err(e) => json!({ "kind": "screenshot", "error": e }),
        };
        self.send_to(w, msg);
    }

    pub fn reveal_file(&self, path: &str) {
        unsafe {
            let args = HSTRING::from(format!("/select,\"{path}\""));
            ShellExecuteW(None, w!("open"), w!("explorer.exe"), &args, PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

fn visible(w: WindowId, core: ICoreWebView2, crop: Option<WICRect>) {
    unsafe {
        let Ok(stream) = CreateStreamOnHGlobal(Default::default(), true) else { return };
        let s = stream.clone();
        let _ = core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                let res = hr.map_err(|e| e.to_string()).and_then(|()| {
                    let png = read_stream(&s, MAX_PNG);
                    match crop {
                        Some(r) => wic::crop(&png, r),
                        None => Ok(png),
                    }
                });
                defer(move |h| h.screenshot_done(w, res));
                Ok(())
            })),
        );
    }
}

fn devtools(core: &ICoreWebView2, method: &str, params: &str, done: impl FnOnce(Result<Value, String>) + 'static) {
    unsafe {
        let _ = core.CallDevToolsProtocolMethod(
            &HSTRING::from(method),
            &HSTRING::from(params),
            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |hr, json| {
                done(hr.map_err(|e| e.to_string()).and_then(|()| serde_json::from_str(&json).map_err(|e| e.to_string())));
                Ok(())
            })),
        );
    }
}

fn full_page(w: WindowId, core: ICoreWebView2) {
    let c = core.clone();
    devtools(&core, "Page.getLayoutMetrics", "{}", move |res| {
        let size = res.ok().map(|m| (m["cssContentSize"]["width"].as_f64().unwrap_or(0.0), m["cssContentSize"]["height"].as_f64().unwrap_or(0.0)));
        let Some((width, height)) = size.filter(|(width, height)| *width > 0.0 && *height > 0.0) else {
            return defer(move |h| h.screenshot_done(w, Err("couldn't measure the page".into())));
        };
        let params = json!({ "format": "png", "captureBeyondViewport": true,
            "clip": { "x": 0, "y": 0, "width": width, "height": height.min(MAX_FULL_HEIGHT), "scale": 1 } });
        devtools(&c, "Page.captureScreenshot", &params.to_string(), move |res| {
            let png = res.and_then(|v| {
                base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap_or_default()).map_err(|e| e.to_string())
            });
            defer(move |h| h.screenshot_done(w, png));
        });
    });
}

/// Saves and/or copies to the clipboard according to `action` ("both" | "copy" | "save"),
/// returning `(saved_path, copied, thumbnail_data_url)`.
fn finish(hwnd: HWND, png: &[u8], action: &str, dir: &std::path::Path) -> Result<(Option<String>, bool, String), String> {
    if png.is_empty() {
        return Err("capture failed".into());
    }
    let (do_copy, do_save) = match action {
        "copy" => (true, false),
        "save" => (false, true),
        _ => (true, true),
    };
    let saved_path = if do_save {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let stamp = unsafe {
            let t = windows::Win32::System::SystemInformation::GetLocalTime();
            format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
        };
        let mut path = dir.join(format!("Mirage {stamp}.png"));
        for n in 2.. {
            if !path.exists() {
                break;
            }
            path = dir.join(format!("Mirage {stamp} ({n}).png"));
        }
        std::fs::write(&path, png).map_err(|e| e.to_string())?;
        Some(path.display().to_string())
    } else {
        None
    };
    if do_copy {
        let (bgra, w, h) = wic::decode_bgra(png)?;
        clipboard(hwnd, png, &bgra, w, h);
    }
    let thumb = wic::thumbnail(png, 360)
        .map(|t| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(t)))
        .unwrap_or_default();
    Ok((saved_path, do_copy, thumb))
}

fn clipboard(hwnd: HWND, png: &[u8], bgra: &[u8], w: u32, h: u32) {
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        // DIB (bottom-up BGRA) for classic apps like Paint.
        let header = std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAPINFOHEADER>();
        let stride = (w * 4) as usize;
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, header + bgra.len()) {
            let ptr = GlobalLock(mem) as *mut u8;
            if !ptr.is_null() {
                let bih = windows::Win32::Graphics::Gdi::BITMAPINFOHEADER {
                    biSize: header as u32,
                    biWidth: w as i32,
                    biHeight: h as i32,
                    biPlanes: 1,
                    biBitCount: 32,
                    biSizeImage: bgra.len() as u32,
                    ..Default::default()
                };
                std::ptr::copy_nonoverlapping(&bih as *const _ as *const u8, ptr, header);
                for row in 0..h as usize {
                    let src = &bgra[row * stride..(row + 1) * stride];
                    let dst = ptr.add(header + (h as usize - 1 - row) * stride);
                    std::ptr::copy_nonoverlapping(src.as_ptr(), dst, stride);
                }
                let _ = GlobalUnlock(mem);
                let _ = SetClipboardData(8 /* CF_DIB */, Some(HANDLE(mem.0)));
            }
        }
        // PNG keeps transparency and is what browsers/chat apps prefer.
        let fmt = RegisterClipboardFormatW(w!("PNG"));
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, png.len()) {
            let ptr = GlobalLock(mem) as *mut u8;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(png.as_ptr(), ptr, png.len());
                let _ = GlobalUnlock(mem);
                let _ = SetClipboardData(fmt, Some(HANDLE(mem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

/// Downscales any WIC-decodable image (PNG or JPEG) to `max_w` wide PNG bytes.
pub(crate) fn thumbnail_any(bytes: &[u8], max_w: u32) -> Result<Vec<u8>, String> {
    wic::thumbnail(bytes, max_w)
}

/// Windows Imaging Component helpers (decode, crop, scale, encode PNG).
mod wic {
    use super::*;

    fn factory() -> Result<IWICImagingFactory, String> {
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string()) }
    }

    fn decode(f: &IWICImagingFactory, png: &[u8]) -> Result<IWICBitmapSource, String> {
        unsafe {
            let stream = f.CreateStream().map_err(|e| e.to_string())?;
            stream.InitializeFromMemory(png).map_err(|e| e.to_string())?;
            let dec = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad).map_err(|e| e.to_string())?;
            let frame = dec.GetFrame(0).map_err(|e| e.to_string())?;
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame).map_err(|e| e.to_string())
        }
    }

    fn encode(f: &IWICImagingFactory, src: &IWICBitmapSource) -> Result<Vec<u8>, String> {
        unsafe {
            let stream = CreateStreamOnHGlobal(Default::default(), true).map_err(|e| e.to_string())?;
            let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(|e| e.to_string())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache).map_err(|e| e.to_string())?;
            let mut frame = None;
            enc.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(|e| e.to_string())?;
            let frame = frame.ok_or("no frame")?;
            frame.Initialize(None).map_err(|e| e.to_string())?;
            frame.WriteSource(src, std::ptr::null()).map_err(|e| e.to_string())?;
            frame.Commit().map_err(|e| e.to_string())?;
            enc.Commit().map_err(|e| e.to_string())?;
            Ok(read_stream(&stream, MAX_PNG))
        }
    }

    pub fn crop(png: &[u8], r: WICRect) -> Result<Vec<u8>, String> {
        let f = factory()?;
        let src = decode(&f, png)?;
        unsafe {
            let (mut w, mut h) = (0u32, 0u32);
            src.GetSize(&mut w, &mut h).map_err(|e| e.to_string())?;
            let r = super::clamp_crop(r, w, h);
            let clip = f.CreateBitmapClipper().map_err(|e| e.to_string())?;
            clip.Initialize(&src, &r).map_err(|e| e.to_string())?;
            encode(&f, &clip.cast().map_err(|e| e.to_string())?)
        }
    }

    pub fn thumbnail(png: &[u8], max_w: u32) -> Result<Vec<u8>, String> {
        let f = factory()?;
        let src = decode(&f, png)?;
        unsafe {
            let (mut w, mut h) = (0u32, 0u32);
            src.GetSize(&mut w, &mut h).map_err(|e| e.to_string())?;
            let tw = w.min(max_w).max(1);
            let th = ((h as u64 * tw as u64) / w.max(1) as u64).clamp(1, 600) as u32;
            let scaler = f.CreateBitmapScaler().map_err(|e| e.to_string())?;
            scaler.Initialize(&src, tw, th, WICBitmapInterpolationModeHighQualityCubic).map_err(|e| e.to_string())?;
            encode(&f, &scaler.cast().map_err(|e| e.to_string())?)
        }
    }

    pub fn decode_bgra(png: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
        let f = factory()?;
        let src = decode(&f, png)?;
        unsafe {
            let (mut w, mut h) = (0u32, 0u32);
            src.GetSize(&mut w, &mut h).map_err(|e| e.to_string())?;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            src.CopyPixels(std::ptr::null(), w * 4, &mut buf).map_err(|e| e.to_string())?;
            Ok((buf, w, h))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: r, bottom: b }
    }

    #[test]
    fn region_selects_view_containing_scaled_center() {
        let views = [(1, rect(0, 0, 500, 800)), (2, rect(500, 0, 1000, 800))];
        assert_eq!(region_tab([320.0, 100.0, 100.0, 50.0], 1.5, &views, 1), 2);
    }

    #[test]
    fn region_falls_back_when_center_is_outside_views() {
        let views = [(1, rect(0, 0, 500, 800)), (2, rect(500, 0, 1000, 800))];
        assert_eq!(region_tab([700.0, 100.0, 100.0, 50.0], 1.5, &views, 3), 3);
    }

    #[test]
    fn crop_fullscreen_1x() {
        // Fullscreen: the view covers the whole window at offset 0.
        let c = region_to_crop([100.0, 50.0, 200.0, 120.0], 1.0, rect(0, 0, 1920, 1080));
        assert_eq!((c.X, c.Y, c.Width, c.Height), (100, 50, 200, 120));
    }

    #[test]
    fn crop_fullscreen_1_5x_dpi() {
        let c = region_to_crop([100.0, 50.0, 200.0, 120.0], 1.5, rect(0, 0, 2880, 1620));
        assert_eq!((c.X, c.Y, c.Width, c.Height), (150, 75, 300, 180));
    }

    #[test]
    fn crop_normal_view_offset() {
        // Framed window: the webview starts after the sidebar (offset 300,40 physical).
        let c = region_to_crop([400.0, 100.0, 100.0, 80.0], 1.0, rect(300, 40, 1900, 1060));
        assert_eq!((c.X, c.Y, c.Width, c.Height), (100, 60, 100, 80));
    }

    #[test]
    fn crop_drag_overhang_left_top() {
        // Drag started outside the view (over the sidebar) — the start clamps to 0
        // and the size shrinks to what remains inside the view.
        let c = region_to_crop([100.0, 10.0, 400.0, 100.0], 1.0, rect(300, 40, 1900, 1060));
        assert_eq!((c.X, c.Y, c.Width, c.Height), (0, 0, 200, 70));
    }

    #[test]
    fn crop_zero_size_becomes_one_px() {
        let c = region_to_crop([500.0, 500.0, 0.0, 0.0], 1.0, rect(0, 0, 1920, 1080));
        assert_eq!((c.Width, c.Height), (1, 1));
    }

    #[test]
    fn clamp_in_bounds() {
        let c = clamp_crop(WICRect { X: 10, Y: 10, Width: 100, Height: 100 }, 200, 200);
        assert_eq!((c.X, c.Y, c.Width, c.Height), (10, 10, 100, 100));
    }

    #[test]
    fn clamp_past_right_bottom() {
        let c = clamp_crop(WICRect { X: 150, Y: 150, Width: 200, Height: 200 }, 200, 200);
        assert_eq!((c.X, c.Y, c.Width, c.Height), (150, 150, 50, 50));
    }

    #[test]
    fn clamp_x_at_or_past_width() {
        // Position clamps before size: a pick entirely off the right edge still
        // yields a valid 1-px strip at the last column instead of a negative width.
        let c = clamp_crop(WICRect { X: 500, Y: 0, Width: 100, Height: 100 }, 200, 200);
        assert_eq!((c.X, c.Y, c.Width, c.Height), (199, 0, 1, 100));
    }
}
