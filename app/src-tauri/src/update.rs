//! GitHub release updates and versioned daemon handoff (FR-1106, ADR-015).

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Runtime, Url};
use tauri_plugin_updater::{Update, UpdaterExt as _};
use tokio::sync::Mutex;

use crate::daemon_client::{DaemonBridge, UiClientError, resolve_default_data_dir};

const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");
const PROJECT: &str = "https://github.com/switchbay-app/switchbay/releases/";
const STABLE: &str =
    "https://github.com/switchbay-app/switchbay/releases/latest/download/latest.json";
const BETA: &str = "https://github.com/switchbay-app/switchbay/releases/download/beta/latest.json";
const PUBKEY_PLACEHOLDER: &str = "SWITCHBAY_RELEASE_PUBLIC_KEY_PLACEHOLDER";

#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<(&'static str, Update)>>);

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CheckResult {
    Disabled,
    Unconfigured,
    Current,
    Available {
        version: String,
        notes: Option<String>,
    },
}

fn release_endpoint(settings: &Value) -> Option<&'static str> {
    if settings["check"].as_bool() != Some(true) {
        return None;
    }
    match settings["channel"].as_str() {
        Some("stable") => Some(STABLE),
        Some("beta") => Some(BETA),
        _ => None,
    }
}

fn release_installer(url: &Url) -> bool {
    url.as_str().starts_with(&format!("{PROJECT}download/")) && url.path().ends_with("-setup.exe")
}

async fn check_release<R: Runtime>(
    app: &AppHandle<R>,
    endpoint: Url,
) -> Result<Option<Update>, tauri_plugin_updater::Error> {
    app.updater_builder()
        .endpoints(vec![endpoint])?
        .timeout(Duration::from_secs(10))
        .build()?
        .check()
        .await
}

impl PendingUpdate {
    async fn check(&self, app: &AppHandle, bridge: &DaemonBridge) -> Result<CheckResult, String> {
        let mut pending = self.0.lock().await;
        *pending = None;
        if super::isolated_desktop_test() {
            return Ok(CheckResult::Disabled);
        }
        let settings = bridge
            .rpc("config.get", json!({}))
            .await
            .map_err(|e| e.to_string())?;
        let Some(endpoint) = release_endpoint(&settings["config"]["updates"]) else {
            return Ok(CheckResult::Disabled);
        };
        let key = app
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|plugin| plugin["pubkey"].as_str());
        if key.is_none_or(|key| key.is_empty() || key == PUBKEY_PLACEHOLDER) {
            return Ok(CheckResult::Unconfigured);
        }
        let url = Url::parse(endpoint).map_err(|error| error.to_string())?;
        let Some(update) = check_release(app, url)
            .await
            .map_err(|_| "Could not check GitHub Releases for an update".to_string())?
        else {
            return Ok(CheckResult::Current);
        };
        if !release_installer(&update.download_url) || update.signature.is_empty() {
            return Err("Switchbay refused an invalid release manifest".into());
        }
        let result = CheckResult::Available {
            version: update.version.clone(),
            notes: update.body.clone(),
        };
        *pending = Some((endpoint, update));
        Ok(result)
    }

    async fn install(&self, bridge: &DaemonBridge, version: &str) -> Result<(), String> {
        let settings = bridge
            .rpc("config.get", json!({}))
            .await
            .map_err(|e| e.to_string())?;
        if super::isolated_desktop_test() {
            return Err("Update checks are disabled".into());
        }
        let endpoint = release_endpoint(&settings["config"]["updates"])
            .ok_or_else(|| "Update checks are disabled".to_string())?;
        let mut pending = self.0.lock().await;
        let (_, update) = pending
            .take_if(|(checked_endpoint, update)| {
                *checked_endpoint == endpoint && update.version == version
            })
            .ok_or_else(|| "Check for updates again before installing".to_string())?;
        update
            .download_and_install(|_, _| {}, || {})
            .await
            .map_err(|_| "Switchbay refused the update or could not install it".into())
    }
}

#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    bridge: tauri::State<'_, std::sync::Arc<DaemonBridge>>,
    update: tauri::State<'_, PendingUpdate>,
) -> Result<CheckResult, String> {
    update.check(&app, &bridge).await
}

#[tauri::command]
pub async fn update_install(
    window: tauri::WebviewWindow,
    bridge: tauri::State<'_, std::sync::Arc<DaemonBridge>>,
    update: tauri::State<'_, PendingUpdate>,
    version: String,
) -> Result<(), String> {
    if !window.is_focused().unwrap_or(false) {
        return Err("Installing an update requires a focused Switchbay window".into());
    }
    update.install(&bridge, &version).await
}

fn needs_daemon_upgrade(current: &str, bundled: &str) -> bool {
    match (
        semver::Version::parse(current),
        semver::Version::parse(bundled),
    ) {
        (Ok(current), Ok(bundled)) => current < bundled,
        _ => false,
    }
}

#[tauri::command]
pub async fn daemon_upgrade(
    bridge: tauri::State<'_, std::sync::Arc<DaemonBridge>>,
) -> Result<bool, String> {
    let data = resolve_default_data_dir();
    if super::isolated_desktop_test()
        || super::EMBEDDED_PAYLOAD.is_empty()
        || !data
            .join("bin")
            .join(PACKAGE_VERSION)
            .join("switchbayd.exe")
            .is_file()
    {
        return Ok(false);
    }
    let old = bridge
        .rpc("daemon.ping", json!({}))
        .await
        .map_err(|e| e.to_string())?;
    if !old["version"]
        .as_str()
        .is_some_and(|v| needs_daemon_upgrade(v, PACKAGE_VERSION))
    {
        return Ok(false);
    }
    match bridge
        .rpc(
            "daemon.shutdown",
            json!({"force": false, "reason": "upgrade"}),
        )
        .await
    {
        Ok(_) => {}
        Err(UiClientError::Rpc(error))
            if error.code == sb_protocol::RpcErrorKind::SessionsLive.code() =>
        {
            return Ok(false);
        }
        Err(error) => return Err(error.to_string()),
    }
    let new = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(info) = bridge.rpc("daemon.ping", json!({})).await
                && info["version"] == PACKAGE_VERSION
                && info["pid"] != old["pid"]
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    new.map_err(|_| "The new Switchbay daemon did not become ready".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[test]
    fn only_enabled_settings_select_the_official_release_channel() {
        assert_eq!(
            release_endpoint(&json!({"check": false, "channel": "stable"})),
            None
        );
        assert_eq!(
            release_endpoint(&json!({"check": true, "channel": "stable"})),
            Some(STABLE)
        );
        assert_eq!(
            release_endpoint(&json!({"check": true, "channel": "beta"})),
            Some(BETA)
        );
        assert_eq!(
            release_endpoint(&json!({"check": true, "channel": "https://example.test"})),
            None
        );
        assert!(release_installer(
            &Url::parse(&format!(
                "{PROJECT}download/v1.2.3/Switchbay_1.2.3_x64-setup.exe"
            ))
            .expect("release URL")
        ));
        assert!(!release_installer(
            &Url::parse("https://example.test/Switchbay_1.2.3_x64-setup.exe").expect("test URL")
        ));
        assert!(!needs_daemon_upgrade("0.10.0", "0.9.0"));
        assert!(needs_daemon_upgrade("0.9.0", "0.10.0"));
    }

    #[tokio::test]
    async fn checks_latest_json_over_loopback_using_the_tauri_updater() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test feed");
        let addr = listener.local_addr().expect("loopback address");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("update request");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.expect("read the request headers"));
                assert!(request.len() < 16_384);
            }
            assert!(request.starts_with(b"GET /latest.json HTTP/1.1\r\n"));
            let body = json!({
                "version": "99.1.0",
                "notes": "Fixture release",
                "platforms": {"windows-x86_64": {
                    "url": format!("{PROJECT}download/v99.1.0/Switchbay_99.1.0_x64-setup.exe"),
                    "signature": "synthetic signature for metadata testing"
                }},
            })
            .to_string();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.expect("send fake latest.json");
        });
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            json!({
                "pubkey": PUBKEY_PLACEHOLDER,
                "dangerousInsecureTransportProtocol": true
            }),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .expect("mock updater app");
        let endpoint = Url::parse(&format!("http://{addr}/latest.json")).expect("loopback URL");
        let update = check_release(app.handle(), endpoint)
            .await
            .expect("read update")
            .expect("new version");
        assert_eq!(update.version, "99.1.0");
        assert_eq!(update.body.as_deref(), Some("Fixture release"));
        assert!(release_installer(&update.download_url));
        server.await.expect("loopback server finished");
    }
}
