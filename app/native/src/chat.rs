//! The Claude and ChatGPT chat windows: each site in a window of its own, in its own process.
//!
//! Switchbay runs no script in them and reads nothing from them (docs/09 §14).

use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Claude,
    ChatGpt,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl Site {
    /// How the site is called on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Site::Claude => "claude",
            Site::ChatGpt => "chatgpt",
        }
    }

    pub fn named(name: &str) -> Option<Site> {
        [Site::Claude, Site::ChatGpt]
            .into_iter()
            .find(|site| site.name() == name)
    }

    /// The site itself, and where its sign-in may lead.
    fn hosts(self) -> &'static [&'static str] {
        match self {
            Site::Claude => &[
                "claude.ai",
                "anthropic.com",
                "accounts.google.com",
                "appleid.apple.com",
                "idmsa.apple.com",
            ],
            Site::ChatGpt => &[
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
            ],
        }
    }

    /// Whether the window may go to `url`.
    fn allows(self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        let Some(host) = url.host_str() else {
            return false;
        };
        let known = |allowed: &&str| {
            host == *allowed
                || host
                    .strip_suffix(*allowed)
                    .is_some_and(|rest| rest.ends_with('.'))
        };
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && self.hosts().iter().any(known)
    }
}

#[cfg(windows)]
pub use live::open;

#[cfg(windows)]
mod live {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::platform::windows::IconExtWindows;
    use tao::window::{Icon, WindowBuilder};
    use wry::{NewWindowResponse, WebContext, WebViewBuilder};

    use super::Site;

    /// Shows the site until its window closes.
    pub fn open(site: Site) -> Result<(), Box<dyn std::error::Error>> {
        let (title, start, folder) = match site {
            Site::Claude => ("Claude chat", "https://claude.ai/new", "claude-chat"),
            Site::ChatGpt => ("ChatGPT chat", "https://chatgpt.com/", "chatgpt-chat"),
        };
        let events = EventLoop::new();
        let window = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(1000.0, 820.0))
            .with_window_icon(Icon::from_resource(1, None).ok())
            .build(&events)?;
        // The same folder as in version 0.1.0, so a person stays signed in.
        let data = sb_ipc::client::resolve_default_data_dir();
        let mut context = WebContext::new(Some(data.join("webview").join(folder)));
        let page = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(start)
            .with_navigation_handler(move |url| site.allows(&url))
            // "Continue with Google" opens a window of its own.
            .with_new_window_req_handler(move |url, _| {
                if site.allows(&url) {
                    NewWindowResponse::Allow
                } else {
                    NewWindowResponse::Deny
                }
            })
            .build(&window)?;
        events.run(move |event, _, flow| {
            // They live as long as the window does.
            let _ = (&window, &page, &context);
            *flow = ControlFlow::Wait;
            if let Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } = event
            {
                *flow = ControlFlow::Exit;
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_window_stays_on_its_site_and_its_sign_in() {
        for url in [
            "https://claude.ai/new",
            "https://www.claude.ai/chat/1",
            "https://accounts.google.com/o/oauth2",
        ] {
            assert!(Site::Claude.allows(url), "{url}");
        }
        for url in [
            "http://claude.ai/",
            "https://notclaude.ai/",
            "https://claude.ai.evil.example/",
            "https://claude.ai@evil.example/",
            "https://user@claude.ai/",
            "https://chatgpt.com/",
            "file:///C:/Windows",
            "claude.ai",
        ] {
            assert!(!Site::Claude.allows(url), "{url}");
        }
        assert!(Site::ChatGpt.allows("https://auth.openai.com/authorize"));
        assert_eq!(Site::named("chatgpt"), Some(Site::ChatGpt));
        assert_eq!(Site::named("other"), None);
    }
}
