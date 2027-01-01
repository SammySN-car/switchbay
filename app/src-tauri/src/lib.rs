#![forbid(unsafe_code)]

//! Tauri 2 desktop shell for Switchbay (`U-01`).

pub mod chat_bundle;
pub mod chatgpt_chat;
pub mod claude_chat;
pub use sb_ipc::client as daemon_client;
pub mod notify;
pub mod payload;
mod update;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tauri::menu::{Menu, MenuItem};
use tauri::path::BaseDirectory;
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent, ipc::Channel};
use tauri_plugin_notification::NotificationExt;

use crate::daemon_client::{DaemonBridge, DaemonUiConfig};
use crate::notify::{Notifier, NotifySettings, ToastRequest, tray_ids, tray_tooltip};

/// Tray icon ID.
const TRAY_ID: &str = "main";
const EMBEDDED_PAYLOAD: &str = include_str!(concat!(env!("OUT_DIR"), "/switchbay-payload.json"));

fn isolated_desktop_test() -> bool {
    #[cfg(debug_assertions)]
    {
        std::env::var_os("SWITCHBAY_E2E").is_some()
    }
    #[cfg(not(debug_assertions))]
    false
}

type SharedNotifier = Arc<Mutex<Notifier>>;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn with_notifier<R>(app: &AppHandle, f: impl FnOnce(&mut Notifier) -> R) -> Option<R> {
    let shared = app.try_state::<SharedNotifier>()?;
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    Some(f(&mut guard))
}

/// Shows toasts through `tauri-plugin-notification` (no action buttons, FR-206) and refreshes
/// the tray tooltip.
fn deliver(app: &AppHandle, toasts: &[ToastRequest]) {
    if isolated_desktop_test() {
        #[cfg(debug_assertions)]
        if let Some(toast) = toasts.last() {
            let path = daemon_client::resolve_default_data_dir().join("e2e-toast.json");
            let _ = std::fs::write(
                path,
                json!({ "id": toast.id, "sessionId": toast.session_id }).to_string(),
            );
        }
        refresh_tray(app);
        return;
    }
    for toast in toasts {
        let mut builder = app
            .notification()
            .builder()
            .id(toast.id)
            .title(&toast.text.title)
            .body(&toast.text.body);
        if let Some(session_id) = &toast.session_id {
            builder = builder.extra("sessionId", session_id);
        }
        let _ = builder.show();
    }
    refresh_tray(app);
}

fn refresh_tray(app: &AppHandle) {
    let now = now_ms();
    let Some(text) = with_notifier(app, |n| tray_tooltip(n.pending_count(), n.is_paused(now)))
    else {
        return;
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(text));
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn focus_toast_session(app: &AppHandle, id: Option<i32>) {
    let session = id.and_then(|id| with_notifier(app, |n| n.session_for_toast(id)).flatten());
    show_main_window(app);
    if let Some(Some(session_id)) = session {
        let _ = app.emit("sb://focus-session", json!({ "sessionId": session_id }));
    }
}

#[cfg(debug_assertions)]
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects an owned AppHandle.
fn e2e_click_toast(app: AppHandle, id: i32) -> Result<(), String> {
    if !isolated_desktop_test() {
        return Err("The test toast transport is disabled".into());
    }
    focus_toast_session(&app, Some(id));
    Ok(())
}

#[cfg(debug_assertions)]
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri injects an owned AppHandle.
fn e2e_focus_window(app: AppHandle) -> Result<(), String> {
    if !isolated_desktop_test() {
        return Err("The desktop fixture is disabled".into());
    }
    show_main_window(&app);
    Ok(())
}

/// Tray menu (`09 §9`): Show, Jump to next waiting, Pause notifications 1 h, Quit UI, Quit
/// Switchbay. Jump and Quit Switchbay are handled by the webview (`sb://tray`), which owns the
/// session list and the confirm dialog listing live sessions.
fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, tray_ids::SHOW, "Show", true, None::<&str>)?;
    let jump = MenuItem::with_id(
        app,
        tray_ids::JUMP_NEXT,
        "Jump to next waiting",
        true,
        None::<&str>,
    )?;
    let pause = MenuItem::with_id(
        app,
        tray_ids::PAUSE_1H,
        "Pause notifications 1 h",
        true,
        None::<&str>,
    )?;
    let quit_ui = MenuItem::with_id(
        app,
        tray_ids::QUIT_UI,
        "Quit UI (sessions keep running)",
        true,
        None::<&str>,
    )?;
    let quit_all = MenuItem::with_id(
        app,
        tray_ids::QUIT_ALL,
        "Quit Switchbay",
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(app, &[&show, &jump, &pause, &quit_ui, &quit_all])?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tray_tooltip(0, false))
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            tray_ids::SHOW => show_main_window(app),
            tray_ids::PAUSE_1H => {
                let now = now_ms();
                with_notifier(app, |n| n.pause(now));
                refresh_tray(app);
            }
            tray_ids::QUIT_UI => app.exit(0),
            id @ (tray_ids::JUMP_NEXT | tray_ids::QUIT_ALL) => {
                show_main_window(app);
                let _ = app.emit("sb://tray", json!({ "action": id }));
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

/// The webview reports which session its focus layout shows (no toast for it while the window
/// is in the foreground, `09 §9`).
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri commands take `State` by value.
fn notify_set_focus(session_id: Option<String>, notifier: State<'_, SharedNotifier>) {
    notifier
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .set_focused_session(session_id);
}

#[tauri::command]
async fn rpc(
    method: String,
    params: Option<Value>,
    window: tauri::WebviewWindow,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<Value, String> {
    if method == "approval.respond" && !window.is_focused().unwrap_or(false) {
        return Err("Approval decisions require a focused Switchbay window".into());
    }
    bridge
        .rpc(&method, params.unwrap_or_else(|| json!({})))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn term_attach_channel(
    params: Value,
    on_frame: Channel<tauri::ipc::Response>,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<Value, String> {
    bridge
        .attach_terminal(
            params,
            Arc::new(move |bytes| {
                let _ = on_frame.send(tauri::ipc::Response::new(bytes));
            }),
        )
        .await
        .map_err(|error| error.to_string())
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
    connection_generation: u64,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .send_term_input(stream_id, data, connection_generation)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn term_send_ack(
    stream_id: u32,
    acked_seq: u64,
    connection_generation: u64,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .send_term_ack(stream_id, acked_seq, connection_generation)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn term_control(
    stream_id: u32,
    connection_generation: u64,
    size: Option<sb_protocol::TermSize>,
    bridge: State<'_, Arc<DaemonBridge>>,
) -> Result<(), String> {
    bridge
        .terminal_control(stream_id, connection_generation, size)
        .await
        .map_err(|error| error.to_string())
}

/// Builds the configured Tauri 2 application builder with Switchbay's v0.1 desktop plugins and IPC bridge.
#[must_use]
pub fn create_builder() -> tauri::Builder<tauri::Wry> {
    let config = DaemonUiConfig {
        auto_spawn: !isolated_desktop_test(),
        ..DaemonUiConfig::default()
    };
    let bridge = Arc::new(DaemonBridge::new(config));
    let setup_bridge = Arc::clone(&bridge);
    let notifier: SharedNotifier = Arc::new(Mutex::new(Notifier::new(NotifySettings::default())));

    let builder = tauri::Builder::default()
        .manage(bridge)
        .manage(notifier)
        .manage(update::PendingUpdate::default())
        .setup(move |app| {
            if !EMBEDDED_PAYLOAD.is_empty() {
                let manifest = sb_ipc::payload::PayloadManifest::from_json_str(EMBEDDED_PAYLOAD)?;
                let source = app.path().resolve("payload", BaseDirectory::Resource)?;
                payload::ensure_versioned_payload(
                    &source,
                    &daemon_client::resolve_default_data_dir().join("bin"),
                    &manifest,
                )?;
            }
            let handle = app.handle().clone();
            let b = Arc::clone(&setup_bridge);
            tauri::async_runtime::spawn(async move {
                b.set_notification_callback(Arc::new(move |method, params| {
                    let toasts =
                        with_notifier(&handle, |n| n.on_notification(method, &params, now_ms()))
                            .unwrap_or_default();
                    deliver(&handle, &toasts);
                    let _ =
                        handle.emit("sb://notify", json!({ "method": method, "params": params }));
                }))
                .await;
            });
            build_tray(app.handle())?;
            // Toast click (`tap`): bring the window forward and focus the toast's session.
            let click = app.handle().clone();
            let _ = app.notification().on_action(move |performed| {
                if performed.action_id() != "tap" {
                    return;
                }
                focus_toast_session(
                    &click,
                    performed
                        .notification()
                        .map(tauri_plugin_notification::ActiveNotification::id),
                );
            });
            let _ = app.state::<Arc<DaemonBridge>>();
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && let WindowEvent::Focused(focused) = event
            {
                let focused = *focused;
                with_notifier(window.app_handle(), |n| n.set_foreground(focused));
            }
        })
        .invoke_handler(tauri::generate_handler![
            rpc,
            term_open_channel,
            term_attach_channel,
            term_close_channel,
            term_send_input,
            term_send_ack,
            term_control,
            notify_set_focus,
            update::update_check,
            update::update_install,
            update::daemon_upgrade,
            claude_chat::open_claude_chat,
            chatgpt_chat::open_chatgpt_chat,
            chat_bundle::build_chat_bundle,
            #[cfg(debug_assertions)]
            e2e_click_toast,
            #[cfg(debug_assertions)]
            e2e_focus_window,
        ])
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build());
    if isolated_desktop_test() {
        builder
    } else {
        builder.plugin(tauri_plugin_window_state::Builder::default().build())
    }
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

/// Stops the verified daemon for the NSIS uninstaller, without starting a UI or a daemon.
/// Returns 15 when sessions are live and a forced shutdown was not requested.
#[must_use]
pub fn shutdown_for_uninstall(force: bool) -> i32 {
    let config = DaemonUiConfig {
        auto_spawn: false,
        ..DaemonUiConfig::default()
    };
    let metadata = config.data_dir.join("run").join("daemon.json");
    if !metadata.is_file() {
        return 0;
    }
    if let Ok(bytes) = std::fs::read(&metadata)
        && let Ok(meta) = serde_json::from_slice::<daemon_client::DaemonMetadataFile>(&bytes)
        && sb_ipc::security::running_process_images()
            .is_ok_and(|processes| processes.iter().all(|(pid, _)| *pid != meta.pid))
    {
        // A crashed daemon can leave its metadata behind.
        return 0;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return 1;
    };
    runtime.block_on(async {
        let bridge = DaemonBridge::new(config);
        if force {
            let Ok(value) = bridge
                .rpc("session.list", json!({ "filter": { "live": true } }))
                .await
            else {
                return 1;
            };
            let Ok(live) = serde_json::from_value::<sb_protocol::SessionListResult>(value) else {
                return 1;
            };
            // Give existing sessions the normal Ctrl+C grace period before forcing
            // daemon shutdown. A run may finish while the list is being processed.
            for session in live.sessions {
                let _ = bridge
                    .rpc("session.stop", json!({ "sessionId": session.session_id }))
                    .await;
            }
        }
        match bridge
            .rpc(
                "daemon.shutdown",
                json!({ "force": force, "reason": "uninstall" }),
            )
            .await
        {
            Ok(_) => {}
            Err(daemon_client::UiClientError::Rpc(err))
                if err.code == sb_protocol::RpcErrorKind::SessionsLive.code() =>
            {
                return 15;
            }
            Err(_) => return 1,
        }
        let stopped = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            while metadata.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await;
        i32::from(stopped.is_err())
    })
}
