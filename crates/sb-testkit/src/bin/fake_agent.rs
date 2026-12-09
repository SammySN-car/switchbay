#![forbid(unsafe_code)]
//! Scriptable fake agent TUI binary (`fake-agent.exe`).

use sb_pty::console_mode::{
    SIGNAL_CTRL_BREAK, SIGNAL_CTRL_C, install_ctrl_tracker, set_stdin_raw_mode,
};
use sb_testkit::record::record_invocation_if_requested;
use sb_testkit::script::{ScriptContext, execute_script, load_script};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    record_invocation_if_requested("fake-agent", &args)?;

    let mut script_path = std::env::var_os("SWITCHBAY_FAKE_SCRIPT").map(PathBuf::from);
    let mut plugin_dir: Option<PathBuf> = None;
    let mut settings_path: Option<PathBuf> = None;
    let mut mode: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--script" if i + 1 < args.len() => {
                script_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--plugin-dir" if i + 1 < args.len() => {
                plugin_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--settings" if i + 1 < args.len() => {
                settings_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--persona" if i + 1 < args.len() => {
                i += 2;
            }
            other => {
                if !other.starts_with('-') && mode.is_none() {
                    mode = Some(other.to_string());
                }
                i += 1;
            }
        }
    }

    if let Some(path) = script_path {
        let base_dir = path.parent().map(PathBuf::from);
        let script = load_script(&path)?;
        let ctx = ScriptContext {
            plugin_dir,
            settings_path,
            base_dir,
        };
        let code = execute_script(&script, &ctx)?;
        std::process::exit(code);
    }

    if let Some(m) = mode {
        run_spike_mode(&m, &args)?;
    }
    Ok(())
}

fn run_spike_mode(mode: &str, args: &[String]) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    match mode {
        "argv" => {
            writeln!(stdout, "ARGS:{}", serde_json::to_string(args)?)?;
            stdout.flush()?;
        }
        "seq" => {
            for idx in 0..500 {
                writeln!(stdout, "{idx:04} switchbay seq line")?;
            }
            stdout.flush()?;
        }
        "order" => {
            stdout.write_all(b"\x1b[c\x1b[6n")?;
            stdout.flush()?;
            let _ = set_stdin_raw_mode(true);
            let collected = read_stdin_for(Duration::from_millis(250));
            writeln!(stdout, "REPLIES:{}", String::from_utf8_lossy(&collected))?;
            stdout.flush()?;
        }
        "q2" => {
            let _ = set_stdin_raw_mode(true);
            stdout.write_all(b"\x1b[c\x1b[6n")?;
            stdout.flush()?;
            let collected = read_stdin_for(Duration::from_millis(300));
            writeln!(stdout, "Q2_BYTES:{}", collected.len())?;
            stdout.flush()?;
        }
        "same" => {
            let _ = set_stdin_raw_mode(true);
            writeln!(stdout, "SAME_READY")?;
            stdout.flush()?;
            let mut stdin = std::io::stdin().lock();
            let mut buf = [0_u8; 256];
            while let Ok(n) = stdin.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let slice = &buf[..n];
                write!(stdout, "ECHO:{}", String::from_utf8_lossy(slice))?;
                stdout.flush()?;
                if slice.contains(&b'q') {
                    break;
                }
            }
        }
        "fd" => {
            let _ = set_stdin_raw_mode(true);
            stdout.write_all(b"\x1b]7501;?\x07")?;
            stdout.flush()?;
            let collected = read_stdin_until(b"\x1b]7501;ok\x07", Duration::from_millis(800));
            let s = String::from_utf8_lossy(&collected);
            if s.contains("\x1b]7501;ok\x07") {
                writeln!(stdout, "HANDSHAKE:OK")?;
            } else {
                writeln!(stdout, "HANDSHAKE:TIMEOUT")?;
            }
            stdout.flush()?;
        }
        "sig" => {
            let _ = set_stdin_raw_mode(false);
            let flags = install_ctrl_tracker()?;
            writeln!(stdout, "SIG_READY")?;
            stdout.flush()?;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                let bits = flags.load(Ordering::SeqCst);
                if bits & SIGNAL_CTRL_C != 0 {
                    writeln!(stdout, "SIG:SIGINT")?;
                    stdout.flush()?;
                    break;
                }
                if bits & SIGNAL_CTRL_BREAK != 0 {
                    writeln!(stdout, "SIG:SIGBREAK")?;
                    stdout.flush()?;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        "tree" => {
            let mut child1 = Command::new("powershell.exe")
                .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            writeln!(stdout, "TREE_READY:child={}", child1.id())?;
            stdout.flush()?;
            let _ = child1.wait();
        }
        other => anyhow::bail!("unknown fake-agent mode `{other}`"),
    }
    Ok(())
}

fn read_stdin_for(dur: Duration) -> Vec<u8> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = [0_u8; 512];
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut out = Vec::new();
    let deadline = Instant::now() + dur;
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(rem) {
            Ok(chunk) => out.extend_from_slice(&chunk),
            Err(_) => break,
        }
    }
    out
}

fn read_stdin_until(needle: &[u8], timeout: Duration) -> Vec<u8> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = [0_u8; 512];
        while let Ok(n) = stdin.read(&mut buf) {
            if n == 0 {
                break;
            }
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut out = Vec::new();
    let deadline = Instant::now() + timeout;
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(rem) {
            Ok(chunk) => {
                out.extend_from_slice(&chunk);
                if out.windows(needle.len()).any(|w| w == needle) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    out
}
