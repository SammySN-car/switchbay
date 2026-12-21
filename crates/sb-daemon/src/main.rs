#![forbid(unsafe_code)]

//! `switchbayd` — Switchbay background session daemon.

#[cfg(debug_assertions)]
use std::time::Duration;

use sb_daemon::lifecycle::{DaemonOptions, run_daemon};

fn parse_options() -> DaemonOptions {
    let mut opts = DaemonOptions {
        sync_real_run_registry: true,
        ..DaemonOptions::default()
    };
    #[cfg(debug_assertions)]
    {
        opts.sync_real_run_registry = std::env::var_os("SWITCHBAY_DATA_DIR").is_none();
        if let Ok(ms_str) = std::env::var("SWITCHBAY_IDLE_EXIT_MS")
            && let Ok(ms) = ms_str.parse::<u64>()
        {
            opts.idle_exit_override = Some(Duration::from_millis(ms));
        }
        if let Ok(live_str) = std::env::var("SWITCHBAY_TEST_LIVE_SESSIONS")
            && let Ok(live) = live_str.parse::<u32>()
        {
            opts.initial_live_sessions = live;
        }
        // CI only: GitHub-hosted runners always run elevated, and the daemon refuses that.
        if std::env::var_os("SWITCHBAY_TEST_ALLOW_ELEVATED").is_some() {
            opts.force_elevated_for_test = Some(false);
        }
        if std::env::var_os("SWITCHBAY_TEST_ELEVATED").is_some() {
            opts.force_elevated_for_test = Some(true);
        }
    }

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--started-by" => {
                if let Some(val) = args.next() {
                    opts.started_by = val;
                }
            }
            #[cfg(debug_assertions)]
            "--test-elevated" => opts.force_elevated_for_test = Some(true),
            #[cfg(debug_assertions)]
            "--no-run-registry" => opts.sync_real_run_registry = false,
            _ => {}
        }
    }
    opts
}

/// `--print-gemini-machine-defaults <relay>`: prints the machine-wide Gemini defaults (11 §4.6)
/// for `scripts/gemini-hooks.ps1`, so the installer and the daemon share one renderer.
fn print_gemini_machine_defaults() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--print-gemini-machine-defaults") {
        return None;
    }
    let text = args.next().and_then(|relay| {
        sb_adapters::gemini::defaults::machine_defaults(std::path::Path::new(&relay))
    });
    if let Some(text) = text {
        print!("{text}");
        return Some(0);
    }
    eprintln!("usage: switchbayd --print-gemini-machine-defaults <absolute relay path>");
    Some(2)
}

fn main() {
    if let Some(code) = print_gemini_machine_defaults() {
        std::process::exit(code);
    }
    // `04 §6`: clear any inherited `ignore Ctrl+C` flag before any ConPTY spawn.
    sb_pty::reset_inherited_ctrl_c_ignore();
    let opts = parse_options();
    let code = run_daemon(&opts);
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

    use sb_daemon::paths::SwitchbayPaths;

    #[test]
    fn test_overrides_are_ignored_by_release_configuration() {
        const PROBE: &str = "SWITCHBAY_TEST_CONFIG_PROBE";
        if let Some(data_dir) = std::env::var_os(PROBE) {
            let opts = super::parse_options();
            let paths = SwitchbayPaths::resolve().expect("resolve data directory");
            let override_data_dir = PathBuf::from(data_dir);
            if cfg!(debug_assertions) {
                assert_eq!(opts.idle_exit_override, Some(Duration::from_millis(11)));
                assert_eq!(opts.initial_live_sessions, 3);
                assert_eq!(opts.force_elevated_for_test, Some(true));
                assert!(!opts.sync_real_run_registry);
                assert_eq!(paths.data_dir, override_data_dir);
            } else {
                assert_eq!(opts.idle_exit_override, None);
                assert_eq!(opts.initial_live_sessions, 0);
                assert_eq!(opts.force_elevated_for_test, None);
                assert!(opts.sync_real_run_registry);
                assert_ne!(paths.data_dir, override_data_dir);
            }
            return;
        }

        // The child runs only the option parser and data-path resolver, with an isolated environment.
        let temp = tempfile::Builder::new()
            .prefix("sb-options-")
            .tempdir()
            .expect("create option parser test directory");
        let data_dir = temp.path().join("data");
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "tests::test_overrides_are_ignored_by_release_configuration",
            ])
            .env(PROBE, &data_dir)
            .env("SWITCHBAY_DATA_DIR", data_dir)
            .env("SWITCHBAY_IDLE_EXIT_MS", "11")
            .env("SWITCHBAY_TEST_LIVE_SESSIONS", "3")
            .env("SWITCHBAY_TEST_ELEVATED", "1")
            .output()
            .expect("run option parser test in child");
        assert!(
            output.status.success(),
            "child option assertions failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}
