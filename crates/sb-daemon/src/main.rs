#![forbid(unsafe_code)]

//! `switchbayd` — Switchbay background session daemon.

use std::time::Duration;

use sb_daemon::lifecycle::{DaemonOptions, run_daemon};

fn parse_options() -> DaemonOptions {
    let mut opts = DaemonOptions {
        sync_real_run_registry: std::env::var_os("SWITCHBAY_DATA_DIR").is_none(),
        ..DaemonOptions::default()
    };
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
    if std::env::var_os("SWITCHBAY_TEST_ELEVATED").is_some() {
        opts.force_elevated_for_test = Some(true);
    }

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--started-by" => {
                if let Some(val) = args.next() {
                    opts.started_by = val;
                }
            }
            "--test-elevated" => opts.force_elevated_for_test = Some(true),
            "--no-run-registry" => opts.sync_real_run_registry = false,
            _ => {}
        }
    }
    if opts.sync_real_run_registry && std::env::var_os("SWITCHBAY_DATA_DIR").is_some() {
        opts.sync_real_run_registry = false;
    }
    opts
}

fn main() {
    // `04 §6`: clear any inherited `ignore Ctrl+C` flag before any ConPTY spawn.
    sb_pty::reset_inherited_ctrl_c_ignore();
    let opts = parse_options();
    let code = run_daemon(&opts);
    std::process::exit(code);
}
