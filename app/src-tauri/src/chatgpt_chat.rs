//! The optional `ChatGPT` chat window (09 §14): chatgpt.com in its own window, like the Claude one.
//!
//! Same rules as `claude_chat`: an ordinary website session the user signs in to, never scripted
//! or read by Switchbay, no app capability, its own web storage, HTTPS-only allow-listed hosts.

use tauri::AppHandle;

use crate::claude_chat::open_site;

/// Window label. `capabilities/main.json` lists only `main`, so this window gets no IPC access.
pub const LABEL: &str = "chatgpt-chat";
const START: &str = "https://chatgpt.com/";

/// Hosts the window may show: the site and the sign-in providers it offers (Google, Apple,
/// Microsoft). Everything else is refused, so a link cannot turn it into a general browser.
const HOSTS: &[&str] = &[
    "chatgpt.com",
    "openai.com",
    "accounts.google.com",
    "google.com",
    "youtube.com",
    "gstatic.com",
    "appleid.apple.com",
    "idmsa.apple.com",
    "login.microsoftonline.com",
    "login.live.com",
];

/// Opens the `ChatGPT` chat window, or brings the open one forward.
///
/// # Errors
/// The window could not be created.
#[tauri::command]
// Async for the same reason as the Claude window: see `claude_chat::open_claude_chat`.
#[allow(clippy::unused_async)]
pub async fn open_chatgpt_chat(app: AppHandle) -> Result<(), String> {
    open_site(&app, LABEL, "ChatGPT chat", START, HOSTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_chat::host_allowed;

    fn ok(url: &str) -> bool {
        host_allowed(HOSTS, &url.parse().expect("url"))
    }

    #[test]
    fn only_https_pages_of_the_site_and_its_sign_in_providers_load() {
        assert!(ok("https://chatgpt.com/"));
        assert!(ok("https://chatgpt.com/c/abc?x=1"));
        assert!(ok("https://auth.openai.com/authorize"));
        assert!(ok("https://accounts.google.com/o/oauth2/v2/auth"));
        assert!(ok("https://accounts.youtube.com/accounts/SetSOSID"));
        assert!(ok("https://www.google.com/accounts/x"));
        assert!(!ok("https://google.com.evil.example/"));
        assert!(ok(
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
        ));
        for refused in [
            "http://chatgpt.com/",
            "https://evilchatgpt.com/",
            "https://chatgpt.com.evil.example/",
            "https://claude.ai/new",
            "https://example.com/",
            "https://user:pw@chatgpt.com/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
        ] {
            assert!(!ok(refused), "{refused}");
        }
    }
}
