#![forbid(unsafe_code)]
//! `conpty-probe.exe`: Rust port of `spikes/conpty-probe/ConptyProbe.cs` (`F-08`).

use sb_pty::probe::{ProbeConfig, ProbeSession, list_descendant_pids, send_ctrl_helper};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        anyhow::bail!("usage: conpty-probe <capture|race|ctrl> [options]");
    };
    let rest = &args[1..];
    match cmd {
        "capture" => cmd_capture(rest),
        "race" => cmd_race(rest),
        "ctrl" => cmd_ctrl(rest),
        other => anyhow::bail!("unknown subcommand `{other}`"),
    }
}

fn flag_val<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].as_str())
}

fn has_flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn cmd_capture(args: &[String]) -> anyhow::Result<()> {
    let cmd_line = if let Some(cf) = flag_val(args, "--cmd-file") {
        std::fs::read_to_string(cf)?
    } else if let Some(c) = flag_val(args, "--cmd") {
        c.to_string()
    } else {
        anyhow::bail!("capture requires --cmd or --cmd-file");
    };

    let flags: u32 = flag_val(args, "--flags")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let timeout_ms: u64 = flag_val(args, "--timeout")
        .and_then(|s| s.parse().ok())
        .unwrap_or(5000);
    let conpty_dll = flag_val(args, "--conpty-dll").map(PathBuf::from);
    let pidfile = flag_val(args, "--pidfile").map(PathBuf::from);
    let outfile = flag_val(args, "--out").map(PathBuf::from);

    let cfg = ProbeConfig {
        command_line: cmd_line,
        conpty_flags: flags,
        new_group: has_flag(args, "--new-group"),
        suspended: !has_flag(args, "--no-suspend"),
        use_stdhandles: !has_flag(args, "--no-stdhandles"),
        conpty_dll,
        ..ProbeConfig::default()
    };

    let session = ProbeSession::spawn(&cfg)?;
    if let Some(pf) = pidfile {
        if let Some(parent) = pf.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(pf, session.pid().to_string())?;
    }

    let result = session.close_and_collect(Duration::from_millis(timeout_ms));
    if let Some(out) = outfile {
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, &result.output)?;
    }

    println!(
        "pid={} exit={:?} bytes={} close_ms={} active_zero={}",
        result.pid,
        result.exit_code,
        result.output.len(),
        result.close_elapsed.as_millis(),
        result.active_process_zero
    );
    Ok(())
}

fn cmd_race(args: &[String]) -> anyhow::Result<()> {
    let launches: usize = flag_val(args, "--launches")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50);
    let delay_us: u64 = flag_val(args, "--delay-us")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let suspended = has_flag(args, "--suspended");
    let flags: u32 = flag_val(args, "--flags")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);

    let mut escapes = 0_usize;
    let mut no_grandchild = 0_usize;

    for _ in 0..launches {
        let cfg = ProbeConfig {
            command_line: "C:\\Windows\\System32\\cmd.exe /d /c C:\\Windows\\System32\\ping.exe -n 2 127.0.0.1".to_string(),
            conpty_flags: flags,
            suspended,
            assign_delay_us: delay_us,
            ..ProbeConfig::default()
        };
        let session = ProbeSession::spawn(&cfg)?;
        let deadline = Instant::now() + Duration::from_millis(350);
        let mut saw_ping = false;
        while Instant::now() < deadline {
            for (kid_pid, name) in list_descendant_pids(session.pid()) {
                if name.eq_ignore_ascii_case("ping.exe") {
                    saw_ping = true;
                    if matches!(session.is_pid_in_job(kid_pid), Some(false)) {
                        escapes += 1;
                    }
                    break;
                }
            }
            if saw_ping {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        if !saw_ping {
            no_grandchild += 1;
        }
        session.terminate_job();
        let _ = session.close_and_collect(Duration::from_millis(300));
    }

    println!(
        "launches={launches} suspended={suspended} delay_us={delay_us} escapes={escapes} no_grandchild={no_grandchild}"
    );
    Ok(())
}

fn cmd_ctrl(args: &[String]) -> anyhow::Result<()> {
    let pid: u32 = flag_val(args, "--pid")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("ctrl requires --pid <pid>"))?;
    let event_break = flag_val(args, "--event").unwrap_or("break") == "break";
    let group: u32 = flag_val(args, "--group")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let real_handler = flag_val(args, "--self-handler").unwrap_or("1") != "0";
    send_ctrl_helper(pid, event_break, group, real_handler)?;
    Ok(())
}
