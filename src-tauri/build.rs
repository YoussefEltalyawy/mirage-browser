fn main() {
    // Declaring app commands puts them under the ACL, so only the `ui` capability can call them.
    let manifest = tauri_build::AppManifest::new().commands(&["get_state", "ui_ready", "action"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)).expect("failed to run tauri-build");
}
