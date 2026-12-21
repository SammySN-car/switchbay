//! The optional Claude chat window (09 §14): claude.ai in its own window, beside the panes.
//!
//! The page is an ordinary website session the user signs in to. It is not scripted: Switchbay
//! never reads its content, types into it or drives it. The window has no capability, so the page
//! cannot call any app command, and it keeps its own web storage under the Switchbay data folder.

use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};

use crate::daemon_client::resolve_default_data_dir;

/// Window label. `capabilities/main.json` lists only `main`, so this window gets no IPC access.
pub const LABEL: &str = "claude-chat";
const START: &str = "https://claude.ai/new";

/// Hosts the window may show: the site and the sign-in providers it offers. Everything else is
/// refused, so a link cannot turn the window into a general browser.
const HOSTS: &[&str] = &[
    "claude.ai",
    "anthropic.com",
    "accounts.google.com",
    "appleid.apple.com",
    "idmsa.apple.com",
];

/// Whether the chat window may navigate to `url` (HTTPS only, allow-listed hosts and subdomains).
#[must_use]
pub fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            HOSTS
                .iter()
                .any(|h| host == *h || host.ends_with(&format!(".{h}")))
        })
}

/// Opens the chat window, or brings the open one forward.
///
/// # Errors
/// The window could not be created.
#[tauri::command]
// Async on purpose: Tauri runs synchronous commands on the main thread, where building a window
// on Windows blocks the message loop the new web view needs, which leaves its page blank.
#[allow(clippy::unused_async)]
pub async fn open_claude_chat(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.unminimize();
        return window.set_focus().map_err(|e| e.to_string());
    }
    let url = Url::parse(START).map_err(|e| e.to_string())?;
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(url))
        .title("Claude chat")
        .inner_size(1000.0, 820.0)
        .data_directory(resolve_default_data_dir().join("webview").join(LABEL))
        .on_navigation(allowed)
        // "Continue with Google" opens the provider in a popup; without this it is blocked and
        // the page reports that Google did not open. Only allow-listed addresses may open one.
        .on_new_window(|url, _features| {
            if allowed(&url) {
                tauri::webview::NewWindowResponse::Allow
            } else {
                tauri::webview::NewWindowResponse::Deny
            }
        })
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(url: &str) -> bool {
        allowed(&url.parse().expect("url"))
    }

    #[test]
    fn only_https_pages_of_the_site_and_its_sign_in_providers_load() {
        assert!(ok("https://claude.ai/new"));
        assert!(ok("https://claude.ai/chat/abc?x=1"));
        assert!(ok("https://api.anthropic.com/x"));
        assert!(ok("https://accounts.google.com/o/oauth2/v2/auth"));
        assert!(ok("https://appleid.apple.com/auth/authorize"));
        for refused in [
            "http://claude.ai/new",
            "https://evilclaude.ai/",
            "https://claude.ai.evil.example/",
            "https://example.com/",
            "https://user:pw@claude.ai/",
            "file:///C:/Windows/win.ini",
            "http://localhost:1420/",
            "javascript:alert(1)",
        ] {
            assert!(!ok(refused), "{refused}");
        }
    }
}
