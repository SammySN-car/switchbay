//! Runtime checks and conversation ID recovery for Codex TUI runs.

use std::io::Read as _;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sb_adapters::codex::Newline;

use super::env::SessionEnv;
use crate::selfcheck::{SelfCheckCache, SelfCheckScope};

pub(super) struct Run {
    pub home: Option<PathBuf>,
    pub root_seen: bool,
    pub permission_overlay: bool,
    newline: Newline,
    sent_newline: Option<Instant>,
}

impl Run {
    pub fn new(env: &SessionEnv, cache_dir: &Path, version: Option<&str>) -> Self {
        let home = env.get("CODEX_HOME").map(PathBuf::from).or_else(|| {
            env.get("USERPROFILE")
                .map(|p| PathBuf::from(p).join(".codex"))
        });
        let cache = SelfCheckCache::load(cache_dir);
        let newline = version.map_or(Newline::EscapeCr, |version| {
            if cache.flag(SelfCheckScope::Codex, version, "win32NewlineBroken") == Some(true) {
                Newline::Disabled
            } else if cache.flag(SelfCheckScope::Codex, version, "escapeCrSubmits") == Some(true) {
                Newline::Win32
            } else {
                Newline::EscapeCr
            }
        });
        Self {
            home,
            root_seen: false,
            permission_overlay: false,
            newline,
            sent_newline: None,
        }
    }

    pub fn input(&mut self, bytes: &[u8], working: bool) -> Option<&'static [u8]> {
        if bytes != Newline::EscapeCr.bytes() {
            return None;
        }
        if working || self.newline == Newline::Disabled {
            self.sent_newline = None;
        } else {
            self.sent_newline = Some(Instant::now());
        }
        Some(self.newline.bytes())
    }

    pub fn on_working(&mut self) -> Option<(&'static str, Newline)> {
        if self
            .sent_newline
            .take()
            .is_none_or(|at| at.elapsed() > Duration::from_millis(400))
        {
            return None;
        }
        let flag = match self.newline {
            Newline::EscapeCr => "escapeCrSubmits",
            Newline::Win32 => "win32NewlineBroken",
            Newline::Disabled => return None,
        };
        self.newline = self.newline.on_submission();
        Some((flag, self.newline))
    }
}

fn previous_day(year: u16, month: u16, day: u16) -> (u16, u16, u16) {
    if day > 1 {
        return (year, month, day - 1);
    }
    if month == 1 {
        return (year - 1, 12, 31);
    }
    let month = month - 1;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (year, month, days)
}

fn safe_dir(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir() && metadata.file_attributes() & 0x400 == 0)
}

fn rollout_files(home: &Path, earliest: i64, now: i64) -> Vec<(String, PathBuf)> {
    let Some([year, month, day, hour, minute, second]) = sb_pty::winenv::local_clock(earliest)
    else {
        return vec![];
    };
    let first = format!("{year:04}-{month:02}-{day:02}T{hour:02}-{minute:02}-{second:02}");
    let Some([year, month, day, ..]) = sb_pty::winenv::local_clock(now) else {
        return vec![];
    };
    let mut candidates = Vec::new();
    for (y, m, d) in [(year, month, day), previous_day(year, month, day)] {
        let dirs = [
            home.join("sessions"),
            home.join(format!("sessions/{y:04}")),
            home.join(format!("sessions/{y:04}/{m:02}")),
            home.join(format!("sessions/{y:04}/{m:02}/{d:02}")),
        ];
        if !dirs.iter().all(|dir| safe_dir(dir)) {
            continue;
        }
        for entry in std::fs::read_dir(&dirs[3])
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_ok_and(|ty| ty.is_file()) {
                continue;
            }
            let name = entry.file_name();
            let Some(stem) = name
                .to_str()
                .and_then(|name| name.strip_prefix("rollout-"))
                .and_then(|n| {
                    n.strip_suffix(".jsonl")
                        .or_else(|| n.strip_suffix(".jsonl.zst"))
                })
            else {
                continue;
            };
            let Some((clock, id)) = stem.split_at_checked(19) else {
                continue;
            };
            let Some(id) = id.strip_prefix('-') else {
                continue;
            };
            let id = id.split_once('_').map_or(id, |(id, _)| id);
            if clock >= first.as_str() && sb_adapters::claude::is_session_id(id) {
                candidates.push((id.to_string(), entry.path()));
            }
        }
    }
    candidates
}

fn rollout_cwd(path: &Path, id: &str) -> Option<String> {
    if path.extension().is_none_or(|part| part != "jsonl") {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(path)
        .ok()?;
    if file.metadata().ok()?.file_attributes() & 0x400 != 0 {
        return None;
    }
    // Reading is intentionally unbuffered. No bytes from the conversation beyond the
    // first newline may be opened by the resume ID resolver.
    #[allow(clippy::unbuffered_bytes)]
    let line = file
        .take(65_537)
        .bytes()
        .take_while(|byte| !matches!(byte, Ok(b'\n')))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if line.len() > 65_536 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&line).ok()?;
    if value["type"] == "session_meta" && value.pointer("/payload/id")?.as_str() == Some(id) {
        return value.pointer("/payload/cwd")?.as_str().map(str::to_owned);
    }
    None
}

pub(super) fn native_id(
    home: Option<&Path>,
    cwd: &str,
    launch: i64,
    banner: Option<String>,
    now: i64,
) -> Option<String> {
    let Some(home) = home else { return banner };
    let candidates = rollout_files(home, launch.saturating_sub(5_000), now);
    let rollout = if let [(id, _)] = candidates.as_slice() {
        Some(id.clone())
    } else {
        let normalize = |path: &str| {
            path.replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase()
        };
        let cwd = normalize(cwd);
        let mut matching = candidates
            .iter()
            .filter(|(id, path)| rollout_cwd(path, id).is_some_and(|path| normalize(&path) == cwd));
        let candidate = matching.next().filter(|_first| matching.next().is_none());
        candidate.map(|(id, _)| id.clone())
    };
    if let (Some(banner), Some(rollout)) = (&banner, &rollout)
        && banner != rollout
    {
        tracing::info!(check_id = "SC-X10", "exit_banner_mismatch");
    }
    rollout.or(banner)
}

#[cfg(test)]
mod tests {
    use super::native_id;
    use crate::session::manager::now_ms;

    #[test]
    fn codex_rollouts_prefer_the_matching_cwd_over_an_exit_banner() {
        let home = tempfile::tempdir().expect("temporary Codex home");
        let now = now_ms();
        let [year, month, day, hour, minute, second] =
            sb_pty::winenv::local_clock(now).expect("local clock");
        let dir = home
            .path()
            .join(format!("sessions/{year:04}/{month:02}/{day:02}"));
        std::fs::create_dir_all(&dir).expect("rollout dir");
        let chosen = "01935fea-223d-7433-8430-04dbad4c5001";
        let other = "01935fea-223d-7433-8430-04dbad4c5002";
        for (id, cwd) in [(chosen, r"C:\repo"), (other, r"C:\elsewhere")] {
            let filename = format!(
                "rollout-{year:04}-{month:02}-{day:02}T{hour:02}-{minute:02}-{second:02}-{id}.jsonl"
            );
            let first = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}});
            std::fs::write(dir.join(filename), format!("{first}\n{chosen}\n"))
                .expect("rollout fixture");
        }
        assert_eq!(
            native_id(Some(home.path()), "c:/repo/", now, Some(other.into()), now).as_deref(),
            Some(chosen)
        );
    }
}
