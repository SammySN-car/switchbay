//! Newer versions of Switchbay: finding one on GitHub Releases, checking who signed it, and
//! moving a running daemon over to the version of this window.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature};
use rune::Tx;
use sb_protocol::RpcErrorKind;
use serde::Deserialize;
use serde_json::json;

use crate::app::App;
use crate::model::older;
use crate::shell::Order;

/// Signs every installer. The same key as in version 0.1.0, so that one updates to this.
#[cfg_attr(not(windows), allow(dead_code))]
const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEMzMTU4MzE1QThBOURFN0MKUldSODNxbW9GWU1WdzdSK2M1VmZpN1JLdTFCczJWVXlHelprMExFdTNzenNsWGVaY1IzUHJvdDEK";
const DOWNLOADS: &str = "https://github.com/SammySN-car/switchbay/releases/download/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub signature: String,
}

/// What is known about newer versions.
#[derive(Default, Debug, PartialEq, Eq)]
pub enum Update {
    #[default]
    Unknown,
    Checking,
    Latest,
    /// Nothing could be learned, and why.
    Unreachable(String),
    Ready(Release),
    Installing(Release),
}

/// Reads the release feed. `None` means this version is the latest.
pub fn parse_release(feed: &str, current: &str) -> Result<Option<Release>, String> {
    #[derive(Deserialize)]
    struct Feed {
        version: String,
        #[serde(default)]
        notes: String,
        platforms: std::collections::HashMap<String, Download>,
    }
    #[derive(Deserialize)]
    struct Download {
        url: String,
        signature: String,
    }
    let feed: Feed = serde_json::from_str(feed.trim_start_matches('\u{feff}'))
        .map_err(|_| "The release information could not be read.")?;
    let version = feed.version.trim_start_matches('v').to_owned();
    let number = |version: &str| {
        semver::Version::parse(version).map_err(|_| format!("{version} is not a version number."))
    };
    if number(&version)? <= number(current)? {
        return Ok(None);
    }
    let download = feed
        .platforms
        .into_iter()
        .find(|(p, _)| p == "windows-x86_64");
    let Some((_, Download { url, signature })) = download else {
        return Err(format!("Version {version} has no Windows installer."));
    };
    if !url.starts_with(DOWNLOADS) || !url.ends_with("-setup.exe") || signature.is_empty() {
        return Err(format!(
            "Version {version} does not come from where it should."
        ));
    }
    Ok(Some(Release {
        version,
        notes: feed.notes,
        url,
        signature,
    }))
}

/// Whether `installer` is what the holder of `key` signed as this very version. An older signed
/// installer offered under a newer number fails.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn verify(installer: &[u8], release: &Release, key: &str) -> Result<(), String> {
    let text = |encoded: &str| {
        let bytes = STANDARD.decode(encoded.trim()).ok()?;
        String::from_utf8(bytes).ok()
    };
    let key = text(key).and_then(|key| PublicKey::decode(&key).ok());
    let signature = text(&release.signature).and_then(|s| Signature::decode(&s).ok());
    let (Some(key), Some(signature)) = (key, signature) else {
        return Err("The update's signature could not be read.".into());
    };
    key.verify(installer, &signature, true)
        .map_err(|_| "The update's signature is wrong. Nothing was installed.")?;
    let mut said = signature.trusted_comment().split('\t');
    let version = said.find_map(|field| field.strip_prefix("version:"));
    if version.map(|v| v.trim_start_matches('v')) != Some(&release.version) {
        return Err("The update was signed as another version. Nothing was installed.".into());
    }
    Ok(())
}

/// Whether an older daemon should hand over to the one that came with this window.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Renewal {
    /// This build brought none, so the running one stays.
    #[default]
    Never,
    Due,
    /// Once is enough: whatever comes back stays.
    Asked,
}

/// What a person can put off, as remembered in `App::let_go`.
pub const DAEMON_NEWS: &str = "daemon";

impl Update {
    /// The banner about a release, by the name it is put off under.
    pub fn news(release: &Release) -> String {
        format!("update {}", release.version)
    }
}

impl App {
    /// The settings were read or changed: the parts of Windows that follow them do so now.
    pub fn configured(&mut self) {
        let keys = self.model.setting("notifications.global_jump_hotkey");
        let keys = keys.and_then(|k| k.as_str()).unwrap_or_default().trim();
        if self.hotkey != keys {
            self.hotkey = keys.to_owned();
            self.shell.send(Order::Hotkey(self.hotkey.clone()));
        }
        if self.update == Update::Unknown {
            self.check_update();
        }
    }

    pub fn checks_updates(&self) -> bool {
        let check = self.model.setting("updates.check");
        check.and_then(serde_json::Value::as_bool).unwrap_or(false)
    }

    pub fn check_update(&mut self) {
        let busy = matches!(self.update, Update::Checking | Update::Installing(_));
        if busy || !self.checks_updates() {
            return;
        }
        let channel = self.model.setting("updates.channel");
        let beta = channel.and_then(|c| c.as_str()) == Some("beta");
        self.update = Update::Checking;
        self.shell.send(Order::CheckUpdate { beta });
    }

    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn checked(&mut self, found: Result<Option<Release>, String>) {
        self.update = match found {
            Ok(Some(release)) => Update::Ready(release),
            Ok(None) => Update::Latest,
            Err(why) => Update::Unreachable(why),
        };
    }

    /// Downloads the update a person just agreed to, checks it and runs it.
    pub fn install_update(&mut self) {
        if let Update::Ready(release) = &self.update
            && self.foreground
        {
            let release = release.clone();
            self.shell.send(Order::Install(release.clone()));
            self.update = Update::Installing(release);
        }
    }

    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn installed(&mut self, done: Result<(), String>, tx: &mut Tx) {
        match (done, std::mem::take(&mut self.update)) {
            // The installer replaces this program and starts it again.
            (Ok(()), _) => tx.quit(),
            (Err(why), Update::Installing(release)) => {
                self.update = Update::Ready(release);
                self.warn(format!("{why} Your sessions are still running."));
            }
            (Err(why), other) => {
                self.update = other;
                self.warn(why);
            }
        }
    }

    // The daemon keeps running while the window is replaced, so it can be behind.

    #[must_use]
    pub fn daemon_is_older(&self) -> bool {
        let version = self.model.info["daemonVersion"].as_str();
        self.model.daemon.is_some()
            && version.is_some_and(|version| older(version, env!("CARGO_PKG_VERSION")))
    }

    /// Hands over to the daemon that came with this window once nothing runs.
    pub fn renew(&mut self) {
        if self.renewal != Renewal::Due || !self.daemon_is_older() || !self.model.live().is_empty()
        {
            return;
        }
        self.renewal = Renewal::Asked;
        let params = json!({ "force": false, "reason": "upgrade" });
        self.ask("daemon.shutdown", params, |app, answer, _| {
            let live = RpcErrorKind::SessionsLive.code();
            if answer.is_err_and(|failure| failure.code == Some(live)) {
                app.renewal = Renewal::Due;
            }
        });
    }

    /// Hands over now. The sessions that end with the old daemon can be resumed.
    pub fn restart_daemon(&mut self) {
        let live = self.model.live().into_iter();
        self.brought_down = live.map(|s| s.session_id.clone()).collect();
        self.renewal = Renewal::Asked;
        self.tell(
            "daemon.shutdown",
            json!({ "force": true, "reason": "upgrade" }),
        );
    }
}

#[cfg(windows)]
pub mod live {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use super::{KEY, Release, parse_release, verify};

    const STABLE: &str =
        "https://github.com/SammySN-car/switchbay/releases/latest/download/latest.json";
    const BETA: &str =
        "https://github.com/SammySN-car/switchbay/releases/download/beta/latest.json";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Fetches with the curl that comes with Windows, so no HTTP stack ships with the window.
    fn fetch(url: &str, most_bytes: &str, seconds: &str) -> Result<Vec<u8>, String> {
        let windows = std::env::var_os("SystemRoot").ok_or("Windows was not found.")?;
        let curl = std::path::Path::new(&windows).join(r"System32\curl.exe");
        let answer = Command::new(curl)
            .args(["--fail", "--silent", "--location"])
            .args(["--proto", "=https", "--proto-redir", "=https"])
            .args(["--max-filesize", most_bytes, "--max-time", seconds])
            .args(["--", url])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|error| format!("The download did not start: {error}."))?;
        match answer.status.code() {
            Some(0) => Ok(answer.stdout),
            // The server said no: there is no such release.
            Some(22) => Err("No release was found on GitHub.".into()),
            code => Err(format!(
                "GitHub could not be reached (curl {}).",
                code.unwrap_or(-1)
            )),
        }
    }

    pub fn check(beta: bool) -> Result<Option<Release>, String> {
        let feed = fetch(if beta { BETA } else { STABLE }, "1048576", "30")?;
        parse_release(&String::from_utf8_lossy(&feed), env!("CARGO_PKG_VERSION"))
    }

    pub fn install(release: &Release) -> Result<(), String> {
        let installer = fetch(&release.url, "314572800", "1800")?;
        verify(&installer, release, KEY)?;
        let folder = sb_ipc::client::resolve_default_data_dir().join("updates");
        let path = folder.join(format!("Switchbay-{}-setup.exe", release.version));
        std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&path, installer))
            .map_err(|error| format!("The update could not be saved: {error}."))?;
        // Shows its progress, replaces the installed version, and starts it again.
        Command::new(&path)
            .args(["/P", "/UPDATE", "/R"])
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("The update did not start: {error}."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key pair made for these tests, and what it signed.
    const TEST_KEY: &str = include_str!("../tests/data/update.key.pub");
    const TEST_SIGNATURE: &str = include_str!("../tests/data/update.sig");
    const INSTALLER: &[u8] = b"not really an installer";

    fn feed(version: &str, url: &str) -> String {
        json!({
            "version": version, "notes": "Faster.", "pub_date": "2027-01-01T00:00:00Z",
            "platforms": { "windows-x86_64": { "url": url, "signature": "c2ln" } },
        })
        .to_string()
    }

    #[test]
    fn only_a_newer_version_from_the_right_place_is_offered() {
        let good = format!("{DOWNLOADS}v0.3.0/Switchbay_0.3.0_x64-setup.exe");
        let found = parse_release(&feed("0.3.0", &good), "0.2.0").expect("reads");
        assert_eq!(found.map(|r| r.version).as_deref(), Some("0.3.0"));
        for current in ["0.3.0", "0.10.0"] {
            assert_eq!(parse_release(&feed("0.3.0", &good), current), Ok(None));
        }
        let beta = parse_release(&feed("0.3.0-beta.10", &good), "0.3.0-beta.9");
        assert!(beta.expect("reads").is_some(), "betas follow one another");
        for url in [
            "https://github.com/someone/switchbay/releases/download/v0.3.0/a-setup.exe",
            "http://github.com/SammySN-car/switchbay/releases/download/v0.3.0/a-setup.exe",
            &format!("{DOWNLOADS}v0.3.0/a.msi"),
        ] {
            assert!(parse_release(&feed("0.3.0", url), "0.2.0").is_err());
        }
        assert!(parse_release("<html>", "0.2.0").is_err());
    }

    #[test]
    fn only_what_was_signed_as_this_version_is_installed() {
        let release = |version: &str| Release {
            version: version.into(),
            notes: String::new(),
            url: String::new(),
            signature: TEST_SIGNATURE.into(),
        };
        assert_eq!(verify(INSTALLER, &release("0.3.0"), TEST_KEY), Ok(()));
        assert!(verify(b"something else", &release("0.3.0"), TEST_KEY).is_err());
        assert!(verify(INSTALLER, &release("0.4.0"), TEST_KEY).is_err());
        assert!(verify(INSTALLER, &release("0.3.0"), KEY).is_err());
    }
}
