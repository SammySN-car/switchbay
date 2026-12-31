//! Agents inside a WSL distribution (04 §15).
//!
//! A session runs in a distribution when its folder is `\\wsl.localhost\<distribution>\…`. The
//! daemon starts `wsl.exe`, which starts the agent through the user's own login shell. Paths stay
//! in the Windows form everywhere in Switchbay and are translated here, at the edge.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sb_ipc::security::{hkcu_subkeys, read_hkcu_run_value};
use sb_protocol::WslDistribution;

const REGISTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

/// A stopped distribution takes several seconds to start, and each agent is asked its version.
const PROBE_TIMEOUT: Duration = Duration::from_mins(1);

/// Runs `$1 …` in the user's login shell, so an agent installed by nvm, npm or an installer that
/// edits `.bashrc` is found. Shells without the POSIX syntax used here are replaced by bash.
const LOGIN_SHELL: &str = r#"case "$SHELL" in */bash|*/zsh) ;; *) SHELL=/bin/bash ;; esac
[ -x "$SHELL" ] || SHELL=/bin/sh
exec "$SHELL" -lic "$@""#;

/// Prints the home folder, the data folder, whether Windows programs can run, and for each
/// command its path, version and, when asked, help text. `\036` separates the fields, so text
/// printed by a shell profile cannot be taken for one.
///
/// A command found on a Windows drive is the Windows installation seen through the shared `PATH`.
const PROBE: &str = r#"unalias -a 2>/dev/null
data=$1; help=$2; shift 2
field() { printf '\036%s' "$1"; }
field "$HOME"
field "$(wslpath -u "$data" 2>/dev/null)"
field "$(ls /proc/sys/fs/binfmt_misc 2>/dev/null | grep '^WSLInterop')"
for name in "$@"; do
  unset -f "$name" 2>/dev/null
  found=$(command -v "$name" 2>/dev/null)
  case "$found" in /*) ;; *) found= ;; esac
  [ -z "$found" ] || case "$(wslpath -w "$found" 2>/dev/null)" in [A-Za-z]:*) found= ;; esac
  field "$found"
  if [ -n "$found" ]; then
    field "$(timeout 10 "$found" --version </dev/null 2>/dev/null)"
    if [ "$help" = yes ]; then field "$(timeout 10 "$found" --help </dev/null 2>&1)"; else field; fi
  else
    field; field
  fi
done
field"#;

/// Replaces the login shell with the agent.
const RUN: &str = r#"exec "$0" "$@""#;

/// A folder inside a distribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub distro: String,
    /// The Linux path, `/` at least.
    pub path: String,
}

impl Place {
    /// The distribution and Linux path of `\\wsl.localhost\<distribution>\…` or the older
    /// `\\wsl$\<distribution>\…`; `None` for any other path.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let text = path.to_string_lossy().replace('/', "\\");
        let rest = text
            .strip_prefix(r"\\?\UNC\")
            .or_else(|| text.strip_prefix(r"\\"))?;
        let mut parts = rest.splitn(3, '\\');
        let host = parts.next()?;
        if !host.eq_ignore_ascii_case("wsl.localhost") && !host.eq_ignore_ascii_case("wsl$") {
            return None;
        }
        let distro = parts.next().filter(|name| !name.is_empty())?.to_owned();
        let inside = parts.next().unwrap_or("").replace('\\', "/");
        Some(Self {
            distro,
            path: format!("/{}", inside.trim_matches('/')),
        })
    }

    /// The form Windows programs use for `linux`, a path in the same distribution.
    pub(crate) fn windows(&self, linux: &str) -> PathBuf {
        PathBuf::from(format!(
            r"\\wsl.localhost\{}{}",
            self.distro,
            linux.replace('/', "\\")
        ))
    }

    /// This folder, spelled the one way Switchbay stores it.
    pub(crate) fn unc(&self) -> PathBuf {
        self.windows(&self.path)
    }

    /// Arguments of `wsl.exe` that run `command` in this folder without a shell.
    pub(crate) fn exec<'a>(&'a self, command: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec!["-d", &self.distro, "--cd", &self.path, "--exec"];
        args.extend(command);
        args
    }

    /// Arguments of `wsl.exe` that run `command` through the user's login shell.
    pub(crate) fn launch(&self, unset: &[&str], command: &[String]) -> Vec<String> {
        let mut args: Vec<String> = self
            .exec(&["/bin/sh", "-c", LOGIN_SHELL, "sh", RUN, "env"])
            .into_iter()
            .map(str::to_owned)
            .collect();
        for name in unset {
            args.extend(["-u".to_owned(), (*name).to_owned()]);
        }
        args.extend_from_slice(command);
        args
    }
}

/// `path` as reported by a program that ran in `cwd`: a Linux path becomes the Windows form when
/// `cwd` is in a distribution, anything else is returned unchanged.
pub(crate) fn native(cwd: &Path, path: String) -> String {
    let rooted = path.starts_with(['/', '\\']) && !path.starts_with(r"\\");
    match Place::of(cwd) {
        Some(place) if rooted => place.windows(&path).to_string_lossy().into_owned(),
        _ => path,
    }
}

/// `<System32>\wsl.exe`, never one found on `PATH`.
pub(crate) fn exe() -> PathBuf {
    sb_pty::shim::system_cmd_exe().with_file_name("wsl.exe")
}

/// The installed distributions, the default one first. Read from the registry, so listing does
/// not start WSL.
pub(crate) fn list() -> Vec<WslDistribution> {
    let default = read_hkcu_run_value(REGISTRY, "DefaultDistribution")
        .ok()
        .flatten();
    let mut found: Vec<WslDistribution> = hkcu_subkeys(REGISTRY)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| {
            let name = read_hkcu_run_value(&format!(r"{REGISTRY}\{id}"), "DistributionName");
            Some(WslDistribution {
                name: name.ok().flatten().filter(|name| !is_appliance(name))?,
                is_default: default.as_ref() == Some(&id),
            })
        })
        .collect();
    found.sort_by_key(|d| (!d.is_default, d.name.to_lowercase()));
    found
}

/// Distributions a container tool keeps for itself; they have no user or shell to run agents in.
fn is_appliance(name: &str) -> bool {
    name.starts_with("docker-desktop") || name.starts_with("rancher-desktop")
}

/// One command looked up by [`probe`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// Absolute Linux path, empty when the command is not installed.
    pub path: String,
    /// Output of `--version`.
    pub version: String,
    /// Output of `--help`, when asked for.
    pub help: String,
}

/// What a distribution's own shell reports.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Probe {
    pub home: String,
    /// Switchbay's data folder as a Linux path; empty when Windows drives are not mounted.
    pub data: String,
    /// Windows programs can be started, which the hooks need.
    pub interop: bool,
    /// In the order of the requested commands.
    pub found: Vec<Found>,
}

/// Looks up `commands` in the login shell of `distro`.
///
/// # Errors
/// One sentence for the user when the distribution cannot be used.
pub(crate) fn probe(
    distro: &str,
    data_dir: &Path,
    commands: &[&str],
    help: bool,
) -> Result<Probe, String> {
    if !list().iter().any(|d| d.name.eq_ignore_ascii_case(distro)) {
        return Err(format!(
            "The WSL distribution \"{distro}\" is not installed."
        ));
    }
    let data = data_dir.to_string_lossy();
    let root = Place {
        distro: distro.to_owned(),
        path: "/".into(),
    };
    let mut args = root.exec(&["/bin/sh", "-c", LOGIN_SHELL, "sh", PROBE, "sh", &data]);
    args.push(if help { "yes" } else { "no" });
    args.extend(commands);
    let tail: Vec<String> = args.into_iter().map(sb_pty::quote::quote_msvcrt).collect();
    let run = sb_pty::winenv::run_captured(&exe(), &tail.join(" "), None, PROBE_TIMEOUT)
        .map_err(|e| format!("WSL could not be started: {e}"))?;
    parse_probe(&String::from_utf8_lossy(&run.stdout), commands.len()).ok_or_else(|| {
        if run.timed_out {
            format!("The WSL distribution \"{distro}\" did not answer within a minute.")
        } else {
            format!("The WSL distribution \"{distro}\" could not be started.")
        }
    })
}

fn parse_probe(output: &str, commands: usize) -> Option<Probe> {
    let mut fields = output.split('\u{1e}').skip(1).map(str::trim);
    let mut next = || fields.next().map(str::to_owned);
    let home = next().filter(|home| home.starts_with('/'))?;
    let data = next()?;
    let interop = !next()?.is_empty();
    let mut found = Vec::new();
    for _ in 0..commands {
        found.push(Found {
            path: next()?,
            version: next()?,
            help: next()?,
        });
    }
    // The closing separator proves that the last field is complete.
    next()?;
    Some(Probe {
        home,
        data,
        interop,
        found,
    })
}

/// `arg` with a leading Windows data folder replaced by its Linux path.
pub(crate) fn linux_arg(arg: String, data_dir: &Path, linux: &str) -> String {
    match arg.strip_prefix(&*data_dir.to_string_lossy()) {
        Some(rest) if rest.is_empty() || rest.starts_with('\\') => {
            format!("{linux}{}", rest.replace('\\', "/"))
        }
        _ => arg,
    }
}

/// Lets the distribution see the named variables of `vars`; WSL passes no others. Names in
/// `paths` hold a Windows path, which WSL translates.
pub(crate) fn share(vars: &mut BTreeMap<OsString, OsString>, names: &[&str], paths: &[&str]) {
    let present = |name: &str| {
        vars.keys()
            .any(|key| key.to_string_lossy().eq_ignore_ascii_case(name))
    };
    let mut list: Vec<String> = Vec::new();
    for name in paths.iter().filter(|name| present(name)) {
        list.push(format!("{name}/p"));
    }
    for name in names.iter().filter(|name| present(name)) {
        list.push((*name).to_owned());
    }
    let key = vars
        .keys()
        .find(|key| key.eq_ignore_ascii_case("WSLENV"))
        .cloned()
        .unwrap_or_else(|| "WSLENV".into());
    let own = vars.entry(key).or_default();
    if !own.is_empty() {
        list.insert(0, own.to_string_lossy().into_owned());
    }
    *own = list.join(":").into();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(path: &str) -> Option<(String, String)> {
        Place::of(Path::new(path)).map(|p| (p.distro, p.path))
    }

    #[test]
    fn only_distribution_folders_are_places() {
        let shop = Some(("Ubuntu".to_owned(), "/home/ada/my shop".to_owned()));
        assert_eq!(place(r"\\wsl.localhost\Ubuntu\home\ada\my shop"), shop);
        assert_eq!(place(r"\\WSL$\Ubuntu\home\ada\my shop\"), shop);
        assert_eq!(place("//wsl.localhost/Ubuntu/home/ada/my shop"), shop);
        assert_eq!(
            place(r"\\?\UNC\wsl.localhost\Ubuntu\home\ada\my shop"),
            shop
        );
        assert_eq!(
            place(r"\\wsl.localhost\Ubuntu"),
            Some(("Ubuntu".to_owned(), "/".to_owned()))
        );
        assert_eq!(place(r"\\server\Ubuntu\home"), None);
        assert_eq!(place(r"C:\wsl.localhost\Ubuntu"), None);
        assert_eq!(place(r"\\wsl.localhost\"), None);
    }

    #[test]
    fn linux_paths_become_windows_paths_only_inside_a_distribution() {
        let cwd = Path::new(r"\\wsl$\Debian\srv\app");
        assert_eq!(
            native(cwd, "/srv/app/.git".into()),
            r"\\wsl.localhost\Debian\srv\app\.git"
        );
        assert_eq!(
            native(cwd, r"\srv\app".into()),
            r"\\wsl.localhost\Debian\srv\app"
        );
        assert_eq!(
            native(cwd, r"\\wsl.localhost\Debian\srv".into()),
            r"\\wsl.localhost\Debian\srv"
        );
        assert_eq!(native(cwd, "src/main.rs".into()), "src/main.rs");
        assert_eq!(native(Path::new(r"C:\app"), "/srv".into()), "/srv");
    }

    #[test]
    fn launch_unsets_names_and_keeps_arguments_whole() {
        let place = Place {
            distro: "Ubuntu".into(),
            path: "/home/ada/my shop".into(),
        };
        let args = place.launch(
            &["ANTHROPIC_API_KEY"],
            &["/usr/bin/claude".into(), "say \"hi\"; $HOME".into()],
        );
        assert_eq!(
            args[..5],
            ["-d", "Ubuntu", "--cd", "/home/ada/my shop", "--exec"]
        );
        assert_eq!(
            args[args.len() - 5..],
            [
                "env",
                "-u",
                "ANTHROPIC_API_KEY",
                "/usr/bin/claude",
                "say \"hi\"; $HOME"
            ]
        );
    }

    #[test]
    fn probe_output_survives_shell_banners() {
        let out = "Welcome!\n\u{1e}/home/ada\u{1e}/mnt/c/data\u{1e}WSLInterop\u{1e}/usr/bin/claude\u{1e}2.1.300 (Claude Code)\n\u{1e}\u{1e}\u{1e}\u{1e}\u{1e}";
        let probe = parse_probe(out, 2).expect("complete output");
        assert_eq!(probe.home, "/home/ada");
        assert_eq!(probe.data, "/mnt/c/data");
        assert!(probe.interop);
        assert_eq!(probe.found[0].path, "/usr/bin/claude");
        assert_eq!(probe.found[0].version, "2.1.300 (Claude Code)");
        assert_eq!(probe.found[1], Found::default());
        assert_eq!(parse_probe("Welcome!\n\u{1e}/home/ada\u{1e}/mnt", 1), None);
        assert_eq!(parse_probe("", 0), None);
    }

    #[test]
    fn data_folder_arguments_are_translated() {
        let data = Path::new(r"C:\Users\ada\AppData\Local\Switchbay");
        let map = |arg: &str| linux_arg(arg.into(), data, "/mnt/c/data");
        assert_eq!(
            map(r"C:\Users\ada\AppData\Local\Switchbay\run\sessions\s1"),
            "/mnt/c/data/run/sessions/s1"
        );
        assert_eq!(
            map(r"C:\Users\ada\AppData\Local\Switchbay2\x"),
            r"C:\Users\ada\AppData\Local\Switchbay2\x"
        );
        assert_eq!(map("--plugin-dir"), "--plugin-dir");
    }

    #[test]
    fn shared_variables_extend_the_users_own_list() {
        let mut vars: BTreeMap<OsString, OsString> = [
            ("WSLENV", "MINE/u"),
            ("SWITCHBAY_RUN_ID", "r1"),
            ("CODEX_HOME", r"C:\codex"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .into();
        share(
            &mut vars,
            &["SWITCHBAY_RUN_ID", "ABSENT"],
            &["CODEX_HOME", "CLAUDE_CONFIG_DIR"],
        );
        assert_eq!(
            vars[&OsString::from("WSLENV")],
            "MINE/u:CODEX_HOME/p:SWITCHBAY_RUN_ID"
        );
    }

    /// Needs a machine with WSL: `SWITCHBAY_TEST_DISTRO=Ubuntu cargo test … -- --ignored`.
    #[test]
    #[ignore = "needs an installed WSL distribution"]
    fn probes_a_real_distribution() {
        let distro = std::env::var("SWITCHBAY_TEST_DISTRO").expect("SWITCHBAY_TEST_DISTRO");
        let probe = probe(
            &distro,
            &std::env::temp_dir(),
            &["sh", "no-such-agent"],
            false,
        )
        .expect("probe");
        assert!(probe.home.starts_with('/'));
        assert!(probe.data.starts_with('/'), "{probe:?}");
        assert!(probe.interop);
        assert!(probe.found[0].path.ends_with("/sh"));
        assert_eq!(probe.found[1], Found::default());
    }
}
