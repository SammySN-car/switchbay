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
    // IT-PTY-02 / VT-04 round trips: record argv only, never interpret generated args as modes.
    if std::env::var_os("SWITCHBAY_FAKE_RECORD_ONLY").is_some() {
        println!("RECORDED");
        return Ok(());
    }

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
        "fd" => run_fd(&mut stdout)?,
        "vtq" => run_vtq(&mut stdout)?,
        "oscs" => run_oscs(&mut stdout)?,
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

/// The VT-01 query matrix (`04 §8.1`, IT-PTY-05), one query per write, in this order.
pub const VTQ_MATRIX: &[(&str, &[u8])] = &[
    ("osc7501", b"\x1b]7501;?\x1b\\"),
    ("da1", b"\x1b[c"),
    ("da2", b"\x1b[>c"),
    ("da3", b"\x1b[=c"),
    ("dsr", b"\x1b[5n"),
    ("cpr", b"\x1b[6n"),
    ("decxcpr", b"\x1b[?6n"),
    ("osc10", b"\x1b]10;?\x1b\\"),
    ("osc11", b"\x1b]11;?\x07"),
    ("osc12", b"\x1b]12;?\x1b\\"),
    ("osc4", b"\x1b]4;1;?\x1b\\"),
    ("decrqm2004", b"\x1b[?2004$p"),
    ("xtversion", b"\x1b[>q"),
    ("kitty", b"\x1b[?u"),
    ("14t", b"\x1b[14t"),
    ("18t", b"\x1b[18t"),
    ("osc52", b"\x1b]52;c;?\x1b\\"),
    ("xtgettcap", b"\x1bP+q544e\x1b\\"),
];

/// `vtq` mode: writes [`VTQ_MATRIX`], then reports every byte received on stdin as hex.
fn run_vtq(stdout: &mut impl Write) -> anyhow::Result<()> {
    let _ = set_stdin_raw_mode(true);
    writeln!(stdout, "VTQ_START")?;
    stdout.flush()?;
    for (_, q) in VTQ_MATRIX {
        stdout.write_all(q)?;
        stdout.flush()?;
        std::thread::sleep(Duration::from_millis(15));
    }
    writeln!(stdout, "VTQ_SENT")?;
    stdout.flush()?;
    let got = read_stdin_for(Duration::from_millis(1500));
    let hex = got.iter().fold(String::new(), |mut acc, b| {
        let _ = std::fmt::Write::write_fmt(&mut acc, format_args!("{b:02x}"));
        acc
    });
    writeln!(stdout, "VTQ_IN:{hex}")?;
    stdout.flush()?;
    Ok(())
}

/// First write of `oscs` mode: text and OSCs in one `write()`.
pub const OSCS_FIRST: &[u8] = b"TEXT_A\x1b]7501;state=working:app=fake-agent\x1b\\\x1b]9;hello notify\x07\x1b]777;notify;T1;B1\x07\x1b]7;file://host/C:/x\x07\x1b]1337;SetUserVar=a=Yg==\x07\x1b]9;4;1;50\x07\x1b]8;;https://example.invalid/\x07LINK\x1b]8;;\x07\x1b]2;my title\x1b\\TEXT_B\r\n";
/// Second write of `oscs` mode.
pub const OSCS_SECOND: &[u8] = b"TEXT_C\x1b]7501;state=idle:app=fake-agent\x07\r\nOSCS_DONE\r\n";

/// `oscs` mode (IT-PTY-06): OSCs the router must pass through byte-exact, mixed with text in
/// one write, then a second write.
fn run_oscs(stdout: &mut impl Write) -> anyhow::Result<()> {
    stdout.write_all(OSCS_FIRST)?;
    stdout.flush()?;
    std::thread::sleep(Duration::from_millis(100));
    stdout.write_all(OSCS_SECOND)?;
    stdout.flush()?;
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

/// `fd` mode: OSC 7501 rev 0.4 feature detection (`VT-02`).
fn run_fd(stdout: &mut std::io::StdoutLock<'_>) -> anyhow::Result<()> {
    // OSC 7501 rev 0.4 feature detection (port of spikes/fake-agent `fd one-write`):
    // `ESC]7501;?ST` immediately followed by DA1; the agent decides by which reply comes first.
    let _ = set_stdin_raw_mode(true);
    stdout.write_all(b"\x1b]7501;?\x1b\\\x1b[c")?;
    stdout.flush()?;
    let collected = read_stdin_until_fd_replies(Duration::from_millis(1500));
    let i7501 = find(&collected, b"\x1b]7501");
    let ida = find_da1_reply(&collected);
    let first = match (i7501, ida) {
        (None, _) => "DA1 only (7501 reply missing)",
        (Some(_), None) => "7501 only",
        (Some(a), Some(b)) if a < b => "7501 before DA1",
        _ => "DA1 before 7501",
    };
    let hex = collected.iter().fold(String::new(), |mut acc, b| {
        use std::fmt::Write as _;
        let _ = write!(acc, "{b:02x}");
        acc
    });
    writeln!(stdout, "FD_STDIN_HEX:{hex}")?;
    writeln!(stdout, "FD_FIRST:{first}")?;
    if i7501.is_some() {
        writeln!(stdout, "HANDSHAKE:OK")?;
        // Report only after a successful handshake, as Claude does (04 §8.2): a root record.
        stdout.write_all(b"\x1b]7501;state=working:app=fake-agent\x1b\\")?;
        writeln!(stdout, "ROOT_SENT")?;
    } else {
        writeln!(stdout, "HANDSHAKE:TIMEOUT")?;
    }
    stdout.flush()?;
    std::thread::sleep(Duration::from_millis(200));
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Position of a DA1 reply `ESC [ ? <digits;> c` in `buf`.
fn find_da1_reply(buf: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(off) = find(&buf[i..], b"\x1b[?") {
        let start = i + off;
        let mut j = start + 3;
        while j < buf.len() && (buf[j].is_ascii_digit() || buf[j] == b';') {
            j += 1;
        }
        if j < buf.len() && buf[j] == b'c' {
            return Some(start);
        }
        i = start + 1;
    }
    None
}

/// Reads stdin until both a terminated OSC 7501 reply and a DA1 reply arrived, or `timeout`.
fn read_stdin_until_fd_replies(timeout: Duration) -> Vec<u8> {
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
                let osc_done = find(&out, b"\x1b]7501").is_some_and(|p| {
                    find(&out[p..], b"\x1b\\").is_some() || out[p..].contains(&0x07)
                });
                if osc_done && find_da1_reply(&out).is_some() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    out
}
