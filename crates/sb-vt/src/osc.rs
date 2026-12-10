//! OSC router (`04 §8.3`, `05 §2.4`): titles with host-title filtering, OSC 7501 records,
//! OSC 9 / 777 notifications, OSC 9;4 progress, OSC 7 cwd, OSC 133 marks. The raw stream is
//! never modified: every OSC stays byte-exact in the ring and the forwarded output.

use crate::scan::Osc;

/// Longest title kept (characters).
pub const MAX_TITLE_CHARS: usize = 256;
/// Largest decoded OSC 7501 `msg` (bytes).
pub const MAX_7501_MSG_BYTES: usize = 4096;

/// Titles the host writes on its own (`04 §8.3`): the direct child's image path,
/// `%SystemRoot%\System32\cmd.exe` and `%COMSPEC%`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostTitleFilter {
    pub child_image: Option<String>,
    pub system_cmd: Option<String>,
    pub comspec: Option<String>,
}

impl HostTitleFilter {
    /// True when `title` equals one of the host titles, case-insensitively after trimming.
    #[must_use]
    pub fn is_host_title(&self, title: &str) -> bool {
        let t = title.trim();
        [&self.child_image, &self.system_cmd, &self.comspec]
            .into_iter()
            .flatten()
            .any(|h| h.trim().to_lowercase() == t.to_lowercase())
    }
}

/// An OSC 7501 status record (`ESC ] 7501 ; key=value:key=value … ST`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc7501Record {
    /// Fields in order of appearance.
    pub fields: Vec<(String, String)>,
    /// Decoded `msg` (base64 UTF-8), if present and valid.
    pub msg: Option<String>,
}

impl Osc7501Record {
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Root records have no `id=` key; child records do.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.get("id").is_none()
    }

    #[must_use]
    pub fn state(&self) -> Option<&str> {
        self.get("state")
    }
}

/// Why an OSC 7501 payload was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Osc7501Invalid {
    /// Not `key=value` pairs, or a key repeated.
    Malformed,
    /// `state` missing or not one of idle, working, done, blocked, error, clear.
    BadState,
    /// `kind` not one of permission, question, auth.
    BadKind,
    /// `msg` not base64 UTF-8, too long, or containing control characters.
    BadMsg,
}

const STATES: [&str; 6] = ["idle", "working", "done", "blocked", "error", "clear"];
const KINDS: [&str; 3] = ["permission", "question", "auth"];

/// Parses an OSC 7501 record body (after `7501;`).
///
/// # Errors
/// [`Osc7501Invalid`] for a payload that is not a valid record.
pub fn parse_7501(body: &[u8]) -> Result<Osc7501Record, Osc7501Invalid> {
    let text = std::str::from_utf8(body).map_err(|_| Osc7501Invalid::Malformed)?;
    let mut fields: Vec<(String, String)> = Vec::new();
    for part in text.split(':') {
        let (k, v) = part.split_once('=').ok_or(Osc7501Invalid::Malformed)?;
        if k.is_empty()
            || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || fields.iter().any(|(ek, _)| ek == k)
            || v.chars().any(char::is_control)
        {
            return Err(Osc7501Invalid::Malformed);
        }
        fields.push((k.to_string(), v.to_string()));
    }
    let rec = Osc7501Record { fields, msg: None };
    match rec.state() {
        Some(s) if STATES.contains(&s) => {}
        _ => return Err(Osc7501Invalid::BadState),
    }
    if let Some(k) = rec.get("kind")
        && !KINDS.contains(&k)
    {
        return Err(Osc7501Invalid::BadKind);
    }
    let msg = match rec.get("msg") {
        None => None,
        Some(b64) => {
            let bytes = decode_base64(b64).ok_or(Osc7501Invalid::BadMsg)?;
            if bytes.len() > MAX_7501_MSG_BYTES {
                return Err(Osc7501Invalid::BadMsg);
            }
            let s = String::from_utf8(bytes).map_err(|_| Osc7501Invalid::BadMsg)?;
            if s.chars().any(char::is_control) {
                return Err(Osc7501Invalid::BadMsg);
            }
            Some(s)
        }
    };
    Ok(Osc7501Record { msg, ..rec })
}

/// Standard base64 (`+/`) or base64url (`-_`), padding optional.
#[must_use]
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    // A single leftover base64 character cannot encode a byte.
    if bits >= 6 {
        return None;
    }
    Some(out)
}

/// A routed OSC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OscEvent {
    /// OSC 0 / 2 after filtering, control characters stripped, ≤ 256 chars.
    Title(String),
    /// OSC 0 / 2 equal to a host-generated title; dropped.
    HostTitleDropped,
    /// OSC 7 (`file://host/path`), raw.
    Cwd(String),
    /// OSC 9 (not `9;4`) or OSC 777 `notify`.
    Notification {
        osc: u16,
        title: Option<String>,
        body: String,
    },
    /// `OSC 9 ; 4 ; st ; pr` progress (never a notification).
    Progress {
        state: u8,
        value: Option<u8>,
    },
    Osc7501(Osc7501Record),
    Osc7501Invalid(Osc7501Invalid),
    /// OSC 133 shell-integration mark (may be used positionally).
    PromptMark(String),
    /// Any other OSC (OSC 8 hyperlinks with host-injected `id=`, OSC 1337, …): passed through
    /// untouched in the stream, not interpreted.
    Other(u16),
}

fn clean_text(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Routes a non-query OSC. Returns `None` for payloads without a numeric command.
#[must_use]
pub fn route(osc: &Osc, filter: &HostTitleFilter) -> Option<OscEvent> {
    let p = osc.payload.as_slice();
    let (num, rest) = match p.iter().position(|b| *b == b';') {
        Some(i) => (&p[..i], &p[i + 1..]),
        None => (p, &[][..]),
    };
    let num: u16 = std::str::from_utf8(num).ok()?.parse().ok()?;
    let text = String::from_utf8_lossy(rest);
    Some(match num {
        0 | 2 => {
            if filter.is_host_title(&text) {
                OscEvent::HostTitleDropped
            } else {
                OscEvent::Title(clean_text(&text, MAX_TITLE_CHARS))
            }
        }
        7 => OscEvent::Cwd(text.into_owned()),
        9 => {
            if let Some(progress) = rest.strip_prefix(b"4;") {
                let mut it = progress.split(|b| *b == b';');
                let state = it
                    .next()
                    .and_then(|s| std::str::from_utf8(s).ok()?.parse().ok())
                    .unwrap_or(0);
                let value = it
                    .next()
                    .and_then(|s| std::str::from_utf8(s).ok()?.parse().ok());
                OscEvent::Progress { state, value }
            } else {
                OscEvent::Notification {
                    osc: 9,
                    title: None,
                    body: clean_text(&text, 4096),
                }
            }
        }
        777 => {
            let mut parts = text.splitn(3, ';');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("notify"), title, body) => OscEvent::Notification {
                    osc: 777,
                    title: title.map(|t| clean_text(t, MAX_TITLE_CHARS)),
                    body: clean_text(body.unwrap_or_default(), 4096),
                },
                _ => OscEvent::Other(777),
            }
        }
        7501 => match parse_7501(rest) {
            Ok(r) => OscEvent::Osc7501(r),
            Err(e) => OscEvent::Osc7501Invalid(e),
        },
        133 => OscEvent::PromptMark(text.into_owned()),
        n => OscEvent::Other(n),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::OscTerminator;

    fn osc(p: &[u8]) -> Osc {
        Osc {
            payload: p.to_vec(),
            terminator: OscTerminator::St,
            overflow: false,
        }
    }

    #[test]
    fn records_titles_notifications_progress() {
        let f = HostTitleFilter {
            child_image: Some(r"C:\tools\agent.exe".into()),
            system_cmd: Some(r"C:\Windows\System32\cmd.exe".into()),
            comspec: Some(r"C:\WINDOWS\system32\cmd.exe".into()),
        };
        assert_eq!(
            route(&osc(br"0; c:\windows\system32\CMD.EXE "), &f),
            Some(OscEvent::HostTitleDropped)
        );
        assert_eq!(
            route(&osc(br"2;C:\tools\agent.exe"), &f),
            Some(OscEvent::HostTitleDropped)
        );
        assert_eq!(
            route(&osc(b"0;\xe2\x9c\xb3 Claude\x01 Code"), &f),
            Some(OscEvent::Title("\u{2733} Claude Code".into()))
        );
        assert_eq!(
            route(&osc(b"9;4;1;40"), &f),
            Some(OscEvent::Progress {
                state: 1,
                value: Some(40)
            })
        );
        assert_eq!(
            route(&osc(b"9;Approve?"), &f),
            Some(OscEvent::Notification {
                osc: 9,
                title: None,
                body: "Approve?".into()
            })
        );
        assert_eq!(
            route(&osc(b"777;notify;T;B;x"), &f),
            Some(OscEvent::Notification {
                osc: 777,
                title: Some("T".into()),
                body: "B;x".into()
            })
        );
        let Some(OscEvent::Osc7501(r)) = route(
            &osc(b"7501;state=blocked:kind=permission:msg=QmFzaDogbHM:app=claude-code"),
            &f,
        ) else {
            panic!("record");
        };
        assert!(r.is_root());
        assert_eq!(r.msg.as_deref(), Some("Bash: ls"));
        let Some(OscEvent::Osc7501(c)) = route(
            &osc(b"7501;state=blocked:kind=permission:id=startup/trust:app=codex"),
            &f,
        ) else {
            panic!("child");
        };
        assert!(!c.is_root());
        assert_eq!(
            route(&osc(b"7501;state=sleeping"), &f),
            Some(OscEvent::Osc7501Invalid(Osc7501Invalid::BadState))
        );
        assert_eq!(
            route(&osc(b"7501;state=idle:kind=x"), &f),
            Some(OscEvent::Osc7501Invalid(Osc7501Invalid::BadKind))
        );
        assert_eq!(
            route(&osc(b"7501;state=idle:msg=AQ"), &f),
            Some(OscEvent::Osc7501Invalid(Osc7501Invalid::BadMsg))
        );
        assert_eq!(
            route(&osc(b"8;id=1-2;https://x"), &f),
            Some(OscEvent::Other(8))
        );
        assert_eq!(route(&osc(b"x;y"), &f), None);
        assert_eq!(
            decode_base64("QmFzaDogbHM=").as_deref(),
            Some(&b"Bash: ls"[..])
        );
        assert_eq!(decode_base64("Q"), None);
    }
}
