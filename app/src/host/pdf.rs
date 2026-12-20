//! Built-in PDF Editor host integration (`https://mirage.pdf/pdf.html?src=...`).
//! Serves the embedded PDF editor bundle, streams local (`file://`) and remote (`https://`) PDFs
//! without CORS barriers, and saves vector-annotated PDFs back to disk or via a native Save dialog.

use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::WebResourceRequestedEventHandler;
use windows::core::{w, Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

use super::ui::{mime, ASSETS};
use super::{defer, post, Host};
use crate::state::{Action, TabId};

mod position;

pub const PDF_ORIGIN: &str = "https://mirage.pdf";
pub const PDF_HOST: &str = "mirage.pdf";

pub fn is_pdf_editor_url(uri: &str) -> bool {
    url::Url::parse(uri).ok().and_then(|u| u.host_str().map(|h| u.scheme() == "https" && h == PDF_HOST)).unwrap_or(false)
}

/// True when a navigation target is a `.pdf` file or URL that should open in Mirage's PDF editor.
pub fn should_open_in_editor(uri: &str) -> bool {
    if is_pdf_editor_url(uri) {
        return false;
    }
    let Ok(u) = url::Url::parse(uri) else { return false };
    if !matches!(u.scheme(), "file" | "http" | "https") {
        return false;
    }
    if u.query_pairs().any(|(k, v)| k == "mirage_raw" && v == "1") {
        return false;
    }
    u.path().to_ascii_lowercase().ends_with(".pdf")
}

pub fn editor_url(src: &str) -> String {
    let mut u = url::Url::parse(&format!("{PDF_ORIGIN}/pdf.html")).expect("valid");
    u.query_pairs_mut().append_pair("src", src);
    u.to_string()
}

pub fn unwrap_src(uri: &str) -> Option<String> {
    if !is_pdf_editor_url(uri) {
        return None;
    }
    let u = url::Url::parse(uri).ok()?;
    u.query_pairs().find(|(k, _)| k == "src").map(|(_, v)| v.into_owned())
}

fn take(p: PWSTR) -> String {
    webview2_com::take_pwstr(p)
}

/// Attaches the `https://mirage.pdf/*` resource handler to a tab webview.
pub unsafe fn attach(core: &ICoreWebView2, _id: TabId) -> windows::core::Result<()> {
    let mut token = 0i64;
    core.AddWebResourceRequestedFilter(&HSTRING::from(format!("{PDF_ORIGIN}/*")), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
    core.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |wv, args| {
            let (Some(wv), Some(args)) = (wv, args) else { return Ok(()) };
            let mut p = PWSTR::null();
            args.Request()?.Uri(&mut p)?;
            let uri = take(p);
            if !uri.starts_with(PDF_ORIGIN) {
                return Ok(());
            }
            let env = wv.cast::<ICoreWebView2_2>()?.Environment()?;
            let parsed = url::Url::parse(&uri).ok();
            let path = parsed.as_ref().map(|u| u.path()).unwrap_or("/");

            if path == "/__doc" {
                // Only serve the exact PDF that this tab's top-level editor URL opened.
                let mut sp = PWSTR::null();
                wv.Source(&mut sp)?;
                let top_src = unwrap_src(&take(sp));
                let req_src = parsed.as_ref().and_then(|u| u.query_pairs().find(|(k, _)| k == "src").map(|(_, v)| v.into_owned()));
                let Some(src) = req_src.filter(|r| top_src.as_deref() == Some(r.as_str())) else {
                    let resp = env.CreateWebResourceResponse(None, 403, &HSTRING::from("Forbidden"), &HSTRING::new())?;
                    args.SetResponse(&resp)?;
                    return Ok(());
                };
                if let Ok(u) = url::Url::parse(&src) {
                    if u.scheme() == "file" {
                        let resp = match u.to_file_path().ok().and_then(|fp| std::fs::read(fp).ok()) {
                            Some(bytes) => {
                                let stream = SHCreateMemStream(Some(&bytes));
                                env.CreateWebResourceResponse(
                                    stream.as_ref(),
                                    200,
                                    &HSTRING::from("OK"),
                                    &HSTRING::from("Content-Type: application/pdf\r\nCache-Control: no-store"),
                                )?
                            }
                            None => env.CreateWebResourceResponse(None, 404, &HSTRING::from("Not Found"), &HSTRING::new())?,
                        };
                        args.SetResponse(&resp)?;
                        return Ok(());
                    }
                    if matches!(u.scheme(), "http" | "https") {
                        let deferral = args.GetDeferral()?;
                        let args_keep = args.clone();
                        defer(move |h| {
                            h.pdf_fetch_seq += 1;
                            let req_id = h.pdf_fetch_seq;
                            h.pdf_fetches.insert(req_id, (args_keep, deferral));
                            std::thread::spawn(move || {
                                let bytes = fetch_remote(&src);
                                post(move |h| h.finish_pdf_fetch(req_id, bytes));
                            });
                        });
                        return Ok(());
                    }
                }
            }

            let asset_path = if path == "/" { "/pdf.html" } else { path };
            let response = match ASSETS.iter().find(|(p, _)| *p == asset_path) {
                Some((p, bytes)) => {
                    let stream = SHCreateMemStream(Some(bytes));
                    let headers = format!("Content-Type: {}\r\nCache-Control: no-cache", mime(p));
                    env.CreateWebResourceResponse(stream.as_ref(), 200, &HSTRING::from("OK"), &HSTRING::from(&headers))?
                }
                None => env.CreateWebResourceResponse(None, 404, &HSTRING::from("Not Found"), &HSTRING::new())?,
            };
            args.SetResponse(&response)?;
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

fn fetch_remote(url: &str) -> Result<Vec<u8>, String> {
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    let tmp = std::env::temp_dir().join(format!("mirage-pdf-{}.pdf", crate::state::now_ms()));
    unsafe {
        URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(tmp.as_os_str()), 0, None).map_err(|e| e.to_string())?;
    }
    let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&tmp);
    Ok(bytes)
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = dest.with_extension("pdf.mirage-tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, dest).or_else(|_| {
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(dest, bytes)
    }).map_err(|e| e.to_string())
}

pub fn pick_open_pdf(hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC { pszName: w!("PDF Documents"), pszSpec: w!("*.pdf") }];
        let _ = dlg.SetFileTypes(&filter);
        let _ = dlg.SetTitle(w!("Open PDF in Mirage"));
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

fn pick_save_pdf(hwnd: HWND, default_name: &str) -> Option<PathBuf> {
    unsafe {
        let dlg: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filter = [COMDLG_FILTERSPEC { pszName: w!("PDF Document (*.pdf)"), pszSpec: w!("*.pdf") }];
        let _ = dlg.SetFileTypes(&filter);
        let _ = dlg.SetDefaultExtension(w!("pdf"));
        let _ = dlg.SetFileName(&HSTRING::from(default_name));
        let _ = dlg.SetTitle(w!("Save Annotated PDF"));
        dlg.Show(Some(hwnd)).ok()?;
        let item = dlg.GetResult().ok()?;
        let raw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as _));
        path
    }
}

impl Host {
    pub fn finish_pdf_fetch(&mut self, req_id: u64, bytes: Result<Vec<u8>, String>) {
        let Some((args, deferral)) = self.pdf_fetches.remove(&req_id) else { return };
        if let Some(env) = &self.env {
            unsafe {
                let resp = match bytes {
                    Ok(b) => {
                        let stream = SHCreateMemStream(Some(&b));
                        env.CreateWebResourceResponse(
                            stream.as_ref(),
                            200,
                            &HSTRING::from("OK"),
                            &HSTRING::from("Content-Type: application/pdf\r\nCache-Control: no-store"),
                        )
                    }
                    Err(_) => env.CreateWebResourceResponse(None, 502, &HSTRING::from("Bad Gateway"), &HSTRING::new()),
                };
                if let Ok(r) = resp {
                    let _ = args.SetResponse(&r);
                }
                let _ = deferral.Complete();
            }
        }
    }

    pub fn open_pdf_dialog(&mut self, w: crate::state::WindowId) {
        let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
        super::run_unborrowed(move || {
            if let Some(path) = pick_open_pdf(hwnd) {
                defer(move |h| {
                    if let Ok(u) = url::Url::from_file_path(&path) {
                        h.focus_from_window(w);
                        h.dispatch(Action::NewTab { url: Some(editor_url(u.as_str())) });
                    }
                });
            }
        });
    }

    /// Writes the annotated PDF and reports back to the editor tab and the chrome UI.
    fn finish_pdf_save(&mut self, w: crate::state::WindowId, tab: TabId, dest: std::path::PathBuf, bytes: Vec<u8>, name: String, revision: String) {
        match write_atomic(&dest, &bytes) {
            Ok(()) => {
                let path_str = dest.display().to_string();
                let file_name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
                self.send_to(w, json!({ "kind": "pdfSaved", "path": path_str, "name": file_name }));
                if let Some(v) = self.views.get(&tab) {
                    let reply = json!({ "saved": true, "revision":revision }).to_string();
                    unsafe {
                        let _ = v.core.PostWebMessageAsJson(&HSTRING::from(reply));
                    }
                }
            }
            Err(e) => {
                self.send_to(w, json!({ "kind": "pdfSaved", "error": e }));
            }
        }
    }

    pub fn on_pdf_message(&mut self, tab: TabId, source: &str, json_str: &str) {
        let w = self.win_of_tab(tab);
        let Ok(msg) = serde_json::from_str::<Value>(json_str) else { return };
        if matches!(msg["mirage"].as_str(), Some("pdf-resume" | "pdf-position")) {
            self.pdf_position(tab, source, &msg);
            return;
        }
        if msg["mirage"] == "pdf-dirty" {
            if !self.state.tab(tab).is_some_and(|t| t.url == source && is_pdf_editor_url(source)) { return; }
            if msg["dirty"] == true {
                self.dirty_pdfs.insert(tab);
            } else {
                self.dirty_pdfs.remove(&tab);
            }
            return;
        }
        if self.state.window_of_tab(tab) == Some(w) {
            self.focus_from_window(w);
        }
        match msg["mirage"].as_str() {
            Some("open-pdf") => self.open_pdf_dialog(w),
            Some("open-raw") => {
                if let Some(src) = msg["src"].as_str() {
                    if let Ok(mut u) = url::Url::parse(src) {
                        u.query_pairs_mut().append_pair("mirage_raw", "1");
                        self.dispatch(Action::Navigate { input: u.to_string() });
                    }
                }
            }
            Some("pdf-save") => {
                let revision = msg["revision"].as_str().unwrap_or_default().to_string();
                let mode = msg["mode"].as_str().unwrap_or("save");
                let src = msg["src"].as_str().unwrap_or("");
                let name = msg["name"].as_str().unwrap_or("annotated.pdf");
                let b64 = msg["base64"].as_str().unwrap_or("");
                let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
                    self.send_to(w, json!({ "kind": "pdfSaved", "error": "Invalid PDF data" }));
                    return;
                };
                let direct_path = (mode == "save")
                    .then(|| url::Url::parse(src).ok())
                    .flatten()
                    .filter(|u| u.scheme() == "file")
                    .and_then(|u| u.to_file_path().ok());

                if let Some(p) = direct_path {
                    self.finish_pdf_save(w, tab, p, bytes, name.to_string(), revision);
                } else {
                    // The save dialog is modal: it must run with HOST unborrowed or its
                    // message pump can't paint (re-entrant drain flood).
                    let Some(hwnd) = self.win(w).map(|win| win.hwnd) else { return };
                    let name = name.to_string();
                    super::run_unborrowed(move || {
                        if let Some(dest) = pick_save_pdf(hwnd, &name) {
                            defer(move |h| h.finish_pdf_save(w, tab, dest, bytes, name, revision));
                        }
                    });
                }
            }
            _ => {}
        }
    }
}
