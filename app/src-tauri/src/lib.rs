#![forbid(unsafe_code)]

//! Tauri 2 desktop shell for Switchbay.

pub mod payload;

/// Builds the configured Tauri 2 application builder with Switchbay's v0.1 desktop plugins.
#[must_use]
pub fn create_builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_window_state::Builder::default().build())
}

/// Runs the desktop shell entry point.
///
/// NOTE (`04 §6` / daemon spawn): `U-01` must spawn `switchbayd.exe` with
/// `DETACHED_PROCESS | CREATE_NO_WINDOW` and NEVER `CREATE_NEW_PROCESS_GROUP`
/// (and `switchbayd` calls `SetConsoleCtrlHandler(NULL, FALSE)` on startup before
/// any `ConPTY` spawn) so child panes inherit normal Ctrl+C processing.
pub fn run() {
    if let Err(err) = create_builder().run(tauri::generate_context!()) {
        eprintln!("Switchbay Tauri host error: {err}");
    }
}
