//! Claude Code launch planning and hook effects (spec 05 §2).

use std::path::Path;

use serde_json::Value;

pub mod agents_json;
pub mod files;
mod hooks;
pub mod inventory;
pub mod registry;
pub mod statusline;
pub use hooks::{ApprovalPreview, HookOutcome, on_hook};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTransport {
    Http,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Injection {
    Plugin,
    Settings,
    None,
}

pub struct Plan<'a> {
    pub session_id: &'a str,
    pub resume: bool,
    pub worktree: Option<&'a str>,
    pub injection: Injection,
    pub runtime: &'a Path,
    pub name: Option<&'a str>,
    pub model: Option<&'a str>,
    pub extra: &'a [String],
    pub prompt: Option<&'a str>,
}

#[must_use]
pub fn is_session_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

impl Plan<'_> {
    /// Builds the interactive argv for a new conversation or a native resume.
    ///
    /// # Errors
    /// Returns the invalid argument or identifier when validation fails.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        validate_extra(self.extra)?;
        if !is_session_id(self.session_id) {
            return Err("invalid Claude session id".into());
        }
        let mut argv = Vec::new();
        if !self.resume {
            argv.extend(["--session-id".into(), self.session_id.into()]);
        }
        if let Some(worktree) = self.worktree {
            if worktree.starts_with('-')
                || worktree.is_empty()
                || worktree.contains(['/', '\\', ':', '\0'])
                || matches!(worktree, "." | "..")
            {
                return Err("invalid Claude worktree name".into());
            }
            argv.extend(["--worktree".into(), worktree.into()]);
        }
        if self.resume {
            argv.extend(["--resume".into(), self.session_id.into()]);
        }
        if self.injection == Injection::Plugin {
            argv.extend([
                "--plugin-dir".into(),
                self.runtime
                    .join("claude-plugin")
                    .to_string_lossy()
                    .into_owned(),
            ]);
        }
        if self.injection != Injection::None {
            argv.extend([
                "--settings".into(),
                self.runtime
                    .join("claude-settings.json")
                    .to_string_lossy()
                    .into_owned(),
            ]);
        }
        if !self.resume {
            for (flag, value) in [("--name", self.name), ("--model", self.model)] {
                if let Some(value) = value {
                    if value.starts_with('-') || value.contains('\0') {
                        return Err(flag.into());
                    }
                    argv.extend([flag.into(), value.into()]);
                }
            }
        }
        argv.extend_from_slice(self.extra);
        if let Some(prompt) = self.prompt.filter(|p| !p.is_empty()) {
            if prompt.starts_with('-') {
                argv.push("--".into());
            }
            argv.push(prompt.into());
        }
        Ok(argv)
    }
}

/// Validate extra flags using Claude's interactive allowlist.
///
/// # Errors
/// Returns the name of the first disallowed flag or a flag with an invalid value.
pub fn validate_extra(extra: &[String]) -> Result<(), String> {
    let mut args = extra.iter().peekable();
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
        let invalid = || {
            flag.split_once('\0')
                .map_or(flag, |(prefix, _)| prefix)
                .to_owned()
        };
        match flag {
            "--strict-mcp-config" | "--verbose" if inline.is_none() => (),
            "--debug" | "--allowedTools" | "--disallowedTools" | "--add-dir" | "--mcp-config" => {
                if inline.is_none() {
                    while args.peek().is_some_and(|next| !next.starts_with('-')) {
                        if args.next().is_some_and(|value| value.contains('\0')) {
                            return Err(invalid());
                        }
                    }
                } else if inline.is_some_and(|value| value.contains('\0')) {
                    return Err(invalid());
                }
            }
            "--model" | "--effort" | "--agent" | "--permission-mode" | "--setting-sources"
            | "--fallback-model" => {
                let value = inline
                    .or_else(|| args.next().map(String::as_str))
                    .ok_or_else(invalid)?;
                if value.is_empty()
                    || value.starts_with('-')
                    || value.contains('\0')
                    || (flag == "--permission-mode"
                        && !matches!(value, "default" | "acceptEdits" | "plan" | "manual"))
                {
                    return Err(invalid());
                }
            }
            _ => return Err(invalid()),
        }
    }
    Ok(())
}

/// SC-C01 transport selection. Allowlist restrictions apply to every hook URL.
pub fn transport(
    configured: &str,
    version: Option<(u64, u64, u64)>,
    sources: &[&Value],
    effective: &Value,
    base: &str,
    http_broken: bool,
) -> HookTransport {
    if configured == "command"
        || version.is_none_or(|v| v < (2, 1, 63))
        || effective
            .pointer("/sandbox/enabled")
            .and_then(Value::as_bool)
            == Some(true)
        || http_broken
        || sources.iter().any(|source| {
            source
                .get("allowedHttpHookUrls")
                .and_then(Value::as_array)
                .is_some_and(|allow| {
                    files::HTTP_EVENTS.iter().any(|event| {
                        let url = format!("{base}/{event}");
                        !allow
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|pattern| matches_url(pattern, &url))
                    })
                })
        })
    {
        HookTransport::Command
    } else {
        HookTransport::Http
    }
}

fn matches_url(pattern: &str, url: &str) -> bool {
    fn normalize(s: &str) -> String {
        let end = s.find("://").map_or(0, |scheme| {
            s[scheme + 3..]
                .find('/')
                .map_or(s.len(), |slash| scheme + 3 + slash)
        });
        format!("{}{}", s[..end].to_ascii_lowercase(), &s[end..])
    }
    let regex = normalize(pattern)
        .split('*')
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(".*");
    regex::Regex::new(&format!("\\A{regex}\\z")).is_ok_and(|re| re.is_match(&normalize(url)))
}
