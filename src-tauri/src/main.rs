#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod browser;
mod omnibox;
#[cfg(windows)]
mod webview2;

use tauri::utils::config::WindowEffectsConfig;
use tauri::webview::WebviewBuilder;
use tauri::window::{Effect, WindowBuilder};
use tauri::{LogicalPosition, WebviewUrl, WindowEvent};

fn is_app_url(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "tauri" | "asset")
        || matches!(url.host_str(), Some("tauri.localhost") | Some("localhost"))
}

fn main() {
    tauri::Builder::default()
        .manage(browser::Browser::new())
        .invoke_handler(tauri::generate_handler![browser::get_state, browser::ui_ready, browser::action])
        .setup(|app| {
            let window = WindowBuilder::new(app, browser::MAIN)
                .title("Mirage")
                .inner_size(1280.0, 820.0)
                .min_inner_size(640.0, 420.0)
                .center()
                .decorations(false)
                .transparent(true)
                .shadow(true)
                .visible(false)
                .effects(WindowEffectsConfig { effects: vec![Effect::Mica], ..Default::default() })
                .build()?;

            let size = window.inner_size()?.to_logical::<f64>(window.scale_factor()?);
            let ui = WebviewBuilder::new(browser::UI, WebviewUrl::App("index.html".into()))
                .transparent(true)
                .auto_resize()
                .on_navigation(is_app_url)
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
            window.add_child(browser::with_args(ui), LogicalPosition::new(0.0, 0.0), size)?;

            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                    browser::relayout(&handle);
                }
            });

            // Safety net: show the window even if the UI never reports ready.
            let w = window.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                if !w.is_visible().unwrap_or(true) {
                    let _ = w.show();
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Mirage");
}
