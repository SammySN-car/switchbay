//! `VT-02` (C-24): bundled `OpenConsole` host selection (`SC-H01`), passthrough (`SC-H02`) and the
//! OSC 7501 handshake end-to-end through the pinned package, plus the forced inbox fallback.
//!
//! The pinned payload comes from `scripts/fetch-conpty.ps1` (default `.cache\conpty\<ver>\x64\`,
//! override with `SWITCHBAY_CONPTY_DIR`). Every test copies it into its own temp dir.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sb_pty::host::{
    HostExports, HostFallbackReason, HostSelection, OPENCONSOLE_VERSION, SC_H01_FALLBACK_TEXT,
    select_host,
};
use sb_pty::quote::quote_msvcrt;
use sb_pty::{ConsoleHost, PtySize, SpawnRequest, spawn_with_host};

const OSC7501_REPLY: &[u8] =
    b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
const DA1_REPLY: &[u8] = b"\x1b[?62;22c";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn pinned_payload_dir() -> PathBuf {
    let dir = std::env::var_os("SWITCHBAY_CONPTY_DIR").map_or_else(
        || {
            repo_root()
                .join(".cache")
                .join("conpty")
                .join(OPENCONSOLE_VERSION)
                .join("x64")
        },
        PathBuf::from,
    );
    assert!(
        dir.join("conpty.dll").is_file() && dir.join("OpenConsole.exe").is_file(),
        "pinned OpenConsole payload missing in {}: run scripts/fetch-conpty.ps1",
        dir.display()
    );
    dir
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-vt02-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

/// Copies `conpty.dll`, `OpenConsole.exe` and `payload-manifest.json` into a fresh bin dir.
fn staged_bin_dir(label: &str) -> PathBuf {
    let src = pinned_payload_dir();
    let dir = unique_temp_dir(label);
    for name in ["conpty.dll", "OpenConsole.exe", "payload-manifest.json"] {
        std::fs::copy(src.join(name), dir.join(name)).expect("copy payload file");
    }
    dir
}

fn host_label(host: &ConsoleHost) -> String {
    match host {
        ConsoleHost::OpenConsole {
            version,
            passthrough,
        } => format!("OpenConsole {version} (passthrough={passthrough})"),
        ConsoleHost::Inbox => "inbox conhost".to_string(),
    }
}

struct Run {
    host: ConsoleHost,
    output: Vec<u8>,
    exit_code: Option<u32>,
}

impl Run {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Spawns `program args…` on `sel` and runs a minimal test responder in the reader loop: each
/// `ESC]7501;?` and DA1 query that reaches this side is answered in stream order.
fn run_on_host(sel: &HostSelection, program: &Path, args: &[&str], answer: bool) -> Run {
    let mut cmdline = quote_msvcrt(program.to_str().expect("utf8 path"));
    for a in args {
        cmdline.push(' ');
        cmdline.push_str(&quote_msvcrt(a));
    }
    let env: std::collections::BTreeMap<_, _> = std::env::vars_os().collect();
    let spawned = spawn_with_host(
        SpawnRequest {
            program: program.to_path_buf(),
            cmdline: cmdline.into(),
            cwd: std::env::temp_dir(),
            env,
            size: PtySize {
                cols: 120,
                rows: 30,
            },
        },
        sel,
    )
    .expect("spawn on host");
    let host = spawned.host.clone();
    eprintln!("VT-02 host for this run: {}", host_label(&host));

    let mut reader = spawned.reader;
    let mut writer = spawned.writer;
    let pump = std::thread::spawn(move || {
        let mut all = Vec::new();
        // Next search offset per query pattern; advanced only past complete matches.
        let mut next = [0_usize; 3];
        let patterns: [(&[u8], &[u8]); 3] = [
            (b"\x1b]7501;?\x1b\\", OSC7501_REPLY),
            (b"\x1b]7501;?\x07", OSC7501_REPLY),
            (b"\x1b[c", DA1_REPLY),
        ];
        let mut buf = [0_u8; 8192];
        loop {
            let n = reader.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
            if answer {
                // Answer queries in stream order (04 §8.1).
                let mut events: Vec<(usize, &[u8])> = Vec::new();
                for (k, (pat, reply)) in patterns.iter().enumerate() {
                    while let Some(p) = find(&all[next[k]..], pat) {
                        events.push((next[k] + p, reply));
                        next[k] += p + pat.len();
                    }
                }
                events.sort_by_key(|e| e.0);
                for (_, reply) in events {
                    let _ = writer.write_all(reply);
                }
            }
        }
        drop(writer);
        all
    });

    let exited = spawned
        .process
        .wait(Duration::from_secs(10))
        .expect("wait child");
    let exit_code = if exited {
        spawned.process.process_exit_code().ok()
    } else {
        let _ = spawned.job.terminate();
        None
    };
    (spawned.closer)();
    let output = pump.join().expect("pump thread");
    Run {
        host,
        output,
        exit_code,
    }
}

fn fake_agent() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-agent"))
}

#[test]
fn vt02_sc_h01_selects_bundled_openconsole_with_exact_capability_text() {
    let bin = staged_bin_dir("select");
    let sel = select_host(&bin);
    assert!(
        sel.is_openconsole(),
        "SC-H01 should pass with the pinned payload, got {sel:?}"
    );
    assert_eq!(sel.fallback_reason(), None);
    assert_eq!(
        sel.capability_text(),
        "Console host: OpenConsole 1.25.261109001 (bundled, passthrough)"
    );
    assert_eq!(
        sel.passthrough_text().as_deref(),
        Some("Passthrough mode: on")
    );
    let _ = std::fs::remove_dir_all(&bin);
}

#[test]
fn vt02_openconsole_osc7501_query_reaches_daemon_reply_reaches_agent_root_record_arrives() {
    let bin = staged_bin_dir("fd");
    let sel = select_host(&bin);
    assert!(sel.is_openconsole(), "SC-H01 failed: {sel:?}");
    let run = run_on_host(&sel, &fake_agent(), &["fd"], true);
    eprintln!("VT-02 fd on {}: {:?}", host_label(&run.host), run.text());
    assert_eq!(
        run.host,
        ConsoleHost::OpenConsole {
            version: OPENCONSOLE_VERSION.to_string(),
            passthrough: true
        },
        "SC-H02: OpenConsole must accept RESIZE_QUIRK|PASSTHROUGH_MODE"
    );
    assert_eq!(run.exit_code, Some(0));
    let out = run.text();
    assert!(
        out.contains("\x1b]7501;?\x1b\\") || out.contains("\x1b]7501;?\x07"),
        "OSC 7501 query must reach the daemon on OpenConsole: {out:?}"
    );
    assert!(
        out.contains("HANDSHAKE:OK"),
        "OSC 7501 reply written to input must reach the agent on OpenConsole: {out:?}"
    );
    assert!(
        out.contains("FD_FIRST:7501 before DA1"),
        "the 7501 reply must precede the DA1 reply (04 §8.1): {out:?}"
    );
    assert!(
        out.contains("\x1b]7501;state=working:app=fake-agent"),
        "root record must arrive after the handshake: {out:?}"
    );
    let _ = std::fs::remove_dir_all(&bin);
}

fn assert_inbox_fallback(sel: &HostSelection, expected: &HostFallbackReason) {
    assert!(
        !sel.is_openconsole(),
        "expected inbox fallback, got {sel:?}"
    );
    assert_eq!(sel.fallback_reason(), Some(expected));
    assert_eq!(
        sel.capability_text(),
        "Console host: Windows inbox conhost (fallback): structured OSC 7501 replies unavailable"
    );
    assert_eq!(sel.capability_text(), SC_H01_FALLBACK_TEXT);
    assert_eq!(sel.passthrough_text(), None);

    let run = run_on_host(sel, &fake_agent(), &["argv", "inbox fallback ok"], false);
    assert_eq!(run.host, ConsoleHost::Inbox);
    assert_eq!(run.exit_code, Some(0));
    assert!(
        run.text().contains("inbox fallback ok"),
        "session must still run on the inbox host: {:?}",
        run.text()
    );
}

#[test]
fn vt02_inbox_fallback_when_conpty_dll_missing() {
    let bin = staged_bin_dir("missing");
    std::fs::remove_file(bin.join("conpty.dll")).expect("remove dll");
    let sel = select_host(&bin);
    assert_inbox_fallback(
        &sel,
        &HostFallbackReason::MissingFile("conpty.dll".to_string()),
    );
    let _ = std::fs::remove_dir_all(&bin);
}

#[test]
fn vt02_inbox_fallback_when_conpty_dll_tampered() {
    let bin = staged_bin_dir("tampered");
    let dll = bin.join("conpty.dll");
    let mut bytes = std::fs::read(&dll).expect("read dll");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&dll, &bytes).expect("tamper dll");
    let sel = select_host(&bin);
    assert_inbox_fallback(
        &sel,
        &HostFallbackReason::HashMismatch("conpty.dll".to_string()),
    );
    let _ = std::fs::remove_dir_all(&bin);
}

#[test]
fn vt02_inbox_fallback_when_openconsole_exe_tampered_or_manifest_missing() {
    let bin = staged_bin_dir("tampered-exe");
    std::fs::write(bin.join("OpenConsole.exe"), b"MZ not the pinned host").expect("tamper exe");
    let sel = select_host(&bin);
    assert_inbox_fallback(
        &sel,
        &HostFallbackReason::HashMismatch("OpenConsole.exe".to_string()),
    );
    let _ = std::fs::remove_dir_all(&bin);

    let bin = staged_bin_dir("no-manifest");
    std::fs::remove_file(bin.join("payload-manifest.json")).expect("remove manifest");
    let sel = select_host(&bin);
    assert!(
        matches!(sel.fallback_reason(), Some(HostFallbackReason::Manifest(_))),
        "{sel:?}"
    );
    assert_eq!(sel.capability_text(), SC_H01_FALLBACK_TEXT);
    let _ = std::fs::remove_dir_all(&bin);
}

// ---- SC-H02: a host that rejects PASSTHROUGH_MODE (kernel32 wrapped as the "bundled" DLL) ----

use windows::Win32::Foundation::{E_INVALIDARG, HANDLE};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::core::HRESULT;

unsafe extern "system" fn reject_passthrough_create(
    size: COORD,
    input: HANDLE,
    output: HANDLE,
    flags: u32,
    out: *mut HPCON,
) -> HRESULT {
    if flags & 0x8 != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: Forwarding valid caller handles to kernel32.
    match unsafe { CreatePseudoConsole(size, input, output, flags) } {
        Ok(h) => {
            // SAFETY: `out` is the caller's valid out pointer.
            unsafe { *out = h };
            HRESULT(0)
        }
        Err(e) => e.code(),
    }
}

unsafe extern "system" fn always_fail_create(
    _size: COORD,
    _input: HANDLE,
    _output: HANDLE,
    _flags: u32,
    _out: *mut HPCON,
) -> HRESULT {
    E_INVALIDARG
}

unsafe extern "system" fn k32_resize(h: HPCON, size: COORD) -> HRESULT {
    // SAFETY: `h` is a live kernel32 pseudoconsole.
    match unsafe { ResizePseudoConsole(h, size) } {
        Ok(()) => HRESULT(0),
        Err(e) => e.code(),
    }
}

unsafe extern "system" fn k32_close(h: HPCON) {
    // SAFETY: `h` is a live kernel32 pseudoconsole closed once.
    unsafe { ClosePseudoConsole(h) };
}

#[test]
fn vt02_sc_h02_passthrough_rejected_retries_without_passthrough_on_same_host() {
    // SAFETY: wrapper signatures match the Win32 pseudoconsole entry points.
    let ex = unsafe { HostExports::from_raw(reject_passthrough_create, k32_resize, k32_close) };
    let sel = HostSelection::openconsole(ex, PathBuf::from("test"));
    let run = run_on_host(&sel, &fake_agent(), &["argv", "sc-h02 retry"], false);
    assert_eq!(
        run.host,
        ConsoleHost::OpenConsole {
            version: OPENCONSOLE_VERSION.to_string(),
            passthrough: false
        }
    );
    assert!(run.text().contains("sc-h02 retry"), "{:?}", run.text());
    assert!(sel.passthrough_rejected());
    assert_eq!(
        sel.passthrough_text().as_deref(),
        Some(
            "Passthrough mode: rejected by host; using OpenConsole 1.25.261109001 without passthrough"
        )
    );
}

#[test]
fn vt02_sc_h02_host_create_failure_spawns_on_inbox() {
    // SAFETY: wrapper signatures match the Win32 pseudoconsole entry points.
    let ex = unsafe { HostExports::from_raw(always_fail_create, k32_resize, k32_close) };
    let sel = HostSelection::openconsole(ex, PathBuf::from("test"));
    let run = run_on_host(&sel, &fake_agent(), &["argv", "sc-h02 inbox"], false);
    assert_eq!(run.host, ConsoleHost::Inbox);
    assert_eq!(run.exit_code, Some(0));
    assert!(run.text().contains("sc-h02 inbox"), "{:?}", run.text());
}

#[test]
fn vt02_inbox_control_fd_handshake_reply_is_dropped_by_inbox_conhost() {
    // Control run of the same fd flow on the inbox host (VT-01 expectation: the 7501 query is
    // forwarded, but the OSC reply written to input is dropped before the agent).
    let sel = HostSelection::inbox(None);
    let run = run_on_host(&sel, &fake_agent(), &["fd"], true);
    eprintln!(
        "VT-02 control on {}: {:?}",
        host_label(&run.host),
        run.text()
    );
    assert_eq!(run.host, ConsoleHost::Inbox);
    let out = run.text();
    assert!(
        out.contains("\x1b]7501;?"),
        "query forwarded inbox: {out:?}"
    );
    assert!(out.contains("HANDSHAKE:TIMEOUT"), "{out:?}");
}
