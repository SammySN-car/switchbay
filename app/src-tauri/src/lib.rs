#![forbid(unsafe_code)]

//! Tauri 2 desktop shell for Switchbay (`U-01`).

pub mod daemon_client;
pub mod payload;

use std::sync::Arc;

use serde_json::{Value, json};
use tauri::{Emitter, Manager, State, ipc::Channel};

use crate::daemon_client::{DaemonBridge, DaemonUiConfig};

#[tauri::command]
async fn rpc(
    method: String,
    params: Option<Value>,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<Value, String> {
    bridge
        .rpc(&method, params.unwrap_or_else(|| json!({})))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn term_open_channel(
    stream_id: u32,
    on_frame: Channel<Vec<u8>>,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .open_term_channel(
            stream_id,
            Arc::new(move |bytes| {
                let _ = on_frame.send(bytes);
            }),
        )
        .await;
    Ok(())
}

#[tauri::command]
async fn term_close_channel(
    stream_id: u32,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge.close_term_channel(stream_id).await;
    Ok(())
}

#[tauri::command]
async fn term_send_input(
    stream_id: u32,
    data: Vec<u8>,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .send_term_input(stream_id, data)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn term_send_ack(
    stream_id: u32,
    acked_seq: u64,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .send_term_ack(stream_id, acked_seq)
        .await
        .map_err(|e| e.to_string())
}

/// Builds the configured Tauri 2 application builder with Switchbay's v0.1 desktop plugins and IPC bridge.
#[must_use]
pub fn create_builder() -> tauri::Builder<tauri::Wry> {
    let bridge = Arc::new(DaemonBridge::new(DaemonUiConfig::default()));
    let setup_bridge = Arc::clone(&bridge);

    tauri::Builder::default()
        .manage(bridge)
        .setup(move |app| {
            let handle = app.handle().clone();
            let b = Arc::clone(&setup_bridge);
            tauri::async_runtime::spawn(async move {
                b.set_notification_callback(Arc::new(move |method, params| {
                    let _ =
                        handle.emit("sb://notify", json!({ "method": method, "params": params }));
                }))
                .await;
            });
            let _ = app.state::<Arc<DaemonBridge>>();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            rpc,
            term_open_channel,
            term_close_channel,
            term_send_input,
            term_send_ack,
        ])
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
/// NOTE (`04 §6` / daemon spawn): `U-01` spawns `switchbayd.exe` via `daemon_client::spawn_daemon_detached`
/// with `DETACHED_PROCESS | CREATE_NO_WINDOW` and NEVER `CREATE_NEW_PROCESS_GROUP`
/// (and `switchbayd` calls `SetConsoleCtrlHandler(NULL, FALSE)` on startup before
/// any `ConPTY` spawn) so child panes inherit normal Ctrl+C processing.
pub fn run() {
    if let Err(err) = create_builder().run(tauri::generate_context!()) {
        eprintln!("Switchbay Tauri host error: {err}");
    }
}
