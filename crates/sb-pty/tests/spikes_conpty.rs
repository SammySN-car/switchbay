//! Real Win32 `ConPTY` verification tests porting `spikes/` (`VT-01`, `VT-03`, `VT-04`, `VT-05`).

use sb_pty::probe::{ProbeConfig, ProbeSession, list_descendant_pids};
use sb_pty::quote::{cmd_shim_command_line, quote_msvcrt, validate_shim_arg};
use sb_pty::shim::{ParsedNpmShim, find_exe_on_path, parse_npm_shim};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn node_exe() -> PathBuf {
    let path_env = std::env::var("PATH").unwrap_or_default();
    find_exe_on_path("node", &path_env).expect("node.exe on PATH")
}

#[test]
fn vt01_osc_passthrough_and_ordering_inbox_conpty() {
    let dir = tempfile::Builder::new()
        .prefix("sb-pty-vt01-osc-")
        .tempdir()
        .expect("create temp dir");
    let script_path = dir.path().join("osc_emit.js");
    std::fs::write(
        &script_path,
        r"
process.stdout.write('<<7501b>>\x1b]7501;state=working;kind=x\x07<</7501b>>\r\n');
setTimeout(() => {
  process.stdout.write('<<7501s>>\x1b]7501;state=blocked;kind=permission;msg=Allow%20Bash?\x1b\\<</7501s>>\r\n');
}, 40);
setTimeout(() => {
  process.stdout.write('<<9u>>\x1b]9;caf\u00e9 \u2713 \ud83d\ude80\x07<</9u>>\r\n');
}, 80);
setTimeout(() => {
  process.stdout.write('<<777>>\x1b]777;notify;Claude Code;Permission needed\x07<</777>>\r\n');
}, 120);
setTimeout(() => {
  process.stdout.write('<<2>>\x1b]2;title-two\x1b\\<</2>>\r\n');
}, 160);
setTimeout(() => {
  process.stdout.write('<<same>>S1a\x1b]7501;state=working;n=1\x1b\\S1b\r\n');
}, 200);
setTimeout(() => process.exit(0), 280);
",
    )
    .expect("write osc_emit.js");

    let node = node_exe();
    let cmd = format!(
        "{} {}",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(script_path.to_str().expect("utf8"))
    );
    let session = ProbeSession::spawn(&ProbeConfig {
        command_line: cmd,
        conpty_flags: 2, // PSEUDOCONSOLE_RESIZE_QUIRK
        suspended: true,
        use_stdhandles: true,
        ..ProbeConfig::default()
    })
    .expect("spawn ConPTY");

    let result = session.close_and_collect(Duration::from_secs(6));
    assert_eq!(result.exit_code, Some(0));

    let out = &result.output;
    let out_lossy = String::from_utf8_lossy(out);

    // Byte-exact OSC 7501 BEL & ST, UTF-8 OSC 9, OSC 777.
    assert!(
        out.windows(b"\x1b]7501;state=working;kind=x\x07".len())
            .any(|w| w == b"\x1b]7501;state=working;kind=x\x07"),
        "missing byte-exact OSC 7501 BEL in: {out_lossy:?}"
    );
    assert!(
        out.windows(b"\x1b]7501;state=blocked;kind=permission;msg=Allow%20Bash?\x1b\\".len())
            .any(|w| w == b"\x1b]7501;state=blocked;kind=permission;msg=Allow%20Bash?\x1b\\"),
        "missing byte-exact OSC 7501 ST in: {out_lossy:?}"
    );
    let expected_utf8_osc9 = "\x1b]9;caf\u{00e9} \u{2713} \u{1f680}\x07".as_bytes();
    assert!(
        out.windows(expected_utf8_osc9.len())
            .any(|w| w == expected_utf8_osc9),
        "missing UTF-8 byte-exact OSC 9"
    );
    assert!(
        out.windows(b"\x1b]777;notify;Claude Code;Permission needed\x07".len())
            .any(|w| w == b"\x1b]777;notify;Claude Code;Permission needed\x07"),
        "missing OSC 777"
    );
    // Inbox conhost rewrites OSC 2 ST -> OSC 0 BEL.
    assert!(
        out.windows(b"\x1b]0;title-two\x07".len())
            .any(|w| w == b"\x1b]0;title-two\x07"),
        "expected inbox conhost rewrite OSC 2 -> OSC 0 BEL in: {out_lossy:?}"
    );
    // Inbox conhost emits passthrough OSC ahead of text in the same write.
    let osc_pos = out_lossy
        .find("\x1b]7501;state=working;n=1\x1b\\")
        .expect("same-write OSC 7501");
    let text_pos = out_lossy.find("S1a").expect("same-write text");
    assert!(
        osc_pos < text_pos,
        "expected OSC before same-write text (osc={osc_pos}, text={text_pos})"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn vt01_conhost_query_answers_swallows_and_dropped_input_oscs() {
    let dir = tempfile::Builder::new()
        .prefix("sb-pty-vt01-queries-")
        .tempdir()
        .expect("create temp dir");
    let log_path = dir.path().join("stdin.json");
    let script_path = dir.path().join("queries.js");
    std::fs::write(
        &script_path,
        r"
const fs = require('fs');
const logPath = process.argv[2];
process.stdin.setRawMode(true);
process.stdin.resume();
let rx = Buffer.alloc(0);
process.stdin.on('data', (c) => { rx = Buffer.concat([rx, c]); });

// Emit queries that conhost handles vs swallows vs forwards.
process.stdout.write('\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?2004$p\x1b[18t');
process.stdout.write('\x1b]10;?\x1b\\\x1b]11;?\x07\x1b]52;c;?\x1b\\');
process.stdout.write('\x1b]7501;?\x1b\\\x1b[>q\r\nREADY_INPUT\r\n');

setTimeout(() => {
  fs.writeFileSync(logPath, JSON.stringify({ stdinHex: rx.toString('hex'), stdinText: rx.toString('utf8') }));
  process.exit(0);
}, 500);
",
    )
    .expect("write queries.js");

    let node = node_exe();
    let cmd = format!(
        "{} {} {}",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(script_path.to_str().expect("utf8")),
        quote_msvcrt(log_path.to_str().expect("utf8"))
    );
    let mut session = ProbeSession::spawn(&ProbeConfig {
        command_line: cmd,
        conpty_flags: 2,
        suspended: true,
        use_stdhandles: true,
        ..ProbeConfig::default()
    })
    .expect("spawn ConPTY");

    assert!(
        session.wait_for_output(b"READY_INPUT", Duration::from_secs(4)),
        "child did not emit READY_INPUT"
    );
    // Host writes plain text, CSI reply, AND two OSC replies (which conhost drops!).
    session.write_input(b"abc").expect("write abc");
    session
        .write_input(b"\x1b[?62;22c")
        .expect("write CSI reply");
    session
        .write_input(b"\x1b]7501;?:states=idle\x1b\\")
        .expect("write OSC 7501 reply");
    session
        .write_input(b"\x1b]11;rgb:1111/1111/1111\x1b\\")
        .expect("write OSC 11 reply");
    session.write_input(b"xyz").expect("write xyz");

    let result = session.close_and_collect(Duration::from_secs(5));
    assert_eq!(result.exit_code, Some(0));

    let out_str = String::from_utf8_lossy(&result.output);
    // Forwarded queries MUST appear on output pipe.
    assert!(
        out_str.contains("\x1b]7501;?\x1b\\"),
        "expected OSC 7501;? forwarded on output pipe"
    );
    assert!(
        out_str.contains("\x1b[>q"),
        "expected XTVERSION forwarded on output pipe"
    );
    // Conhost-answered or swallowed queries MUST NOT reach output pipe.
    assert!(
        !out_str.contains("\x1b]10;?"),
        "OSC 10;? should be swallowed"
    );
    assert!(
        !out_str.contains("\x1b]11;?"),
        "OSC 11;? should be swallowed"
    );
    assert!(
        !out_str.contains("\x1b]52;c;?"),
        "OSC 52;? should be swallowed"
    );
    assert!(
        !out_str.contains("\x1b[5n"),
        "DSR should be handled by conhost"
    );

    let rec: Value =
        serde_json::from_slice(&std::fs::read(&log_path).expect("read stdin log")).expect("json");
    let stdin_text = rec["stdinText"].as_str().expect("stdinText");

    // Conhost answers DA1/DA2/DSR/CPR/DECRQM/18t directly to the agent's stdin.
    assert!(
        stdin_text.contains("\x1b[?") && stdin_text.contains("$y"),
        "expected conhost DECRQM answer in stdin: {stdin_text:?}"
    );
    assert!(
        stdin_text.contains("\x1b[0n"),
        "expected conhost DSR answer in stdin: {stdin_text:?}"
    );
    // Host input CSI passed through; OSC replies on input were dropped by inbox conhost.
    assert!(stdin_text.contains("abc"), "expected abc in stdin");
    assert!(
        stdin_text.contains("\x1b[?62;22c"),
        "expected CSI reply in stdin"
    );
    assert!(stdin_text.contains("xyz"), "expected xyz in stdin");
    assert!(
        !stdin_text.contains("7501"),
        "inbox conhost must drop OSC 7501 on input: {stdin_text:?}"
    );
    assert!(
        !stdin_text.contains("rgb:1111"),
        "inbox conhost must drop OSC 11 on input: {stdin_text:?}"
    );
}

#[test]
fn vt01_no_startup_cpr_hang_with_flags_0x2_and_stdio_isolation() {
    // flags=0x2 (PSEUDOCONSOLE_RESIZE_QUIRK only) does NOT emit startup \x1b[6n nor hang.
    let session = ProbeSession::spawn(&ProbeConfig {
        command_line: "C:\\Windows\\System32\\cmd.exe /d /c echo ISOLATED_OK".to_string(),
        conpty_flags: 2,
        suspended: true,
        use_stdhandles: true,
        ..ProbeConfig::default()
    })
    .expect("spawn cmd");

    // The failure this guards against is a startup stall (a pending cursor-position request holds
    // input for a minute or more), so the bound is generous: it must hold on a loaded CI runner or
    // a busy workstation running its sibling tests in parallel, where cmd.exe can take seconds to
    // start. A stall still ends in `exit_code == None` at the collect timeout.
    let start = Instant::now();
    let result = session.close_and_collect(Duration::from_secs(15));
    assert_eq!(
        result.exit_code,
        Some(0),
        "flags=0x2 stalled: {:?}",
        start.elapsed()
    );
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "flags=0x2 stalled: {:?}",
        start.elapsed()
    );
    let out_str = String::from_utf8_lossy(&result.output);
    assert!(
        out_str.contains("ISOLATED_OK"),
        "expected output on ConPTY pipe, got {out_str:?}"
    );
    assert!(
        !out_str.contains("\x1b[6n"),
        "flags=0x2 should not emit startup CPR: {out_str:?}"
    );
}

fn run_job_race_batch(launches: usize, suspended: bool, delay_us: u64) -> (usize, usize) {
    let mut escapes = 0_usize;
    let mut no_grandchild = 0_usize;

    for _ in 0..launches {
        let session = ProbeSession::spawn(&ProbeConfig {
            command_line: "C:\\Windows\\System32\\cmd.exe /d /c C:\\Windows\\System32\\ping.exe -n 2 127.0.0.1".to_string(),
            conpty_flags: 2,
            suspended,
            assign_delay_us: delay_us,
            ..ProbeConfig::default()
        })
        .expect("spawn race child");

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

    (escapes, no_grandchild)
}

#[test]
fn vt03_detector_observes_a_grandchild_spawned_before_job_assignment() {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };

    let node = node_exe();
    let script = r"
        const { spawn } = require('node:child_process');
        // Keep the grandchild independent of the parent's console lifetime.
        const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 30000)'],
            { stdio: 'ignore', detached: true, windowsHide: true });
        child.once('spawn', () => process.stdout.write('GRANDCHILD=' + child.pid + ';\n'));
    ";
    let command_line = format!(
        "{} -e {}",
        quote_msvcrt(&node.to_string_lossy()),
        quote_msvcrt(script),
    );
    let mut grandchild = None;
    let session = ProbeSession::spawn_before_job_assignment(
        &ProbeConfig {
            command_line,
            application_name: Some(node),
            suspended: false,
            ..ProbeConfig::default()
        },
        |output| {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut bytes = Vec::new();
            while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                let Ok(chunk) = output.recv_timeout(remaining) else {
                    break;
                };
                bytes.extend_from_slice(&chunk);
                if let Some(pid) = String::from_utf8_lossy(&bytes)
                    .split_once("GRANDCHILD=")
                    .and_then(|(_, rest)| rest.split_once(';'))
                    .and_then(|(pid, _)| pid.parse::<u32>().ok())
                {
                    grandchild = Some(pid);
                    return Ok(());
                }
            }
            Err(sb_pty::probe::ProbeError::Message(
                "grandchild did not signal its PID".into(),
            ))
        },
    );
    let pid = grandchild.expect("grandchild PID signaled before assignment");
    // SAFETY: The fake child provided its grandchild's PID. The returned handle is owned here.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }
        .expect("open grandchild for liveness check and cleanup");
    let mut membership = None;
    let mut parent_exit = None;
    if let Ok(session) = &session {
        membership = session.is_pid_in_job(pid);
        session.terminate_job();
        parent_exit = session.wait_process(Duration::from_secs(5));
    }
    // SAFETY: The handle is valid until CloseHandle. Clean up even when an assertion will fail.
    let (after_job_kill, after_cleanup) = unsafe {
        let after_job_kill = WaitForSingleObject(process, 0);
        let _ = TerminateProcess(process, 1);
        let after_cleanup = WaitForSingleObject(process, 5_000);
        let _ = CloseHandle(process);
        (after_job_kill, after_cleanup)
    };
    let _ = session.expect("assign parent after grandchild signal");
    assert!(
        parent_exit.is_some(),
        "job termination must stop the parent"
    );
    assert_eq!(membership, Some(false), "grandchild must escape the job");
    assert_eq!(
        after_job_kill, WAIT_TIMEOUT,
        "escaped grandchild must survive"
    );
    assert_eq!(
        after_cleanup, WAIT_OBJECT_0,
        "grandchild cleanup must finish"
    );
}

#[test]
#[ignore = "timing measurement, requires a representative Windows host"]
fn vt03_job_race_timing_diagnostic() {
    let (post_escapes, post_missing) = run_job_race_batch(10, false, 20_000);
    let (suspended_escapes, suspended_missing) = run_job_race_batch(200, true, 20_000);
    println!(
        "20 ms job assignment delay: post-spawn {post_escapes}/10 escapes ({post_missing} grandchild not observed), suspended {suspended_escapes}/200 escapes ({suspended_missing} grandchild not observed)"
    );
}

#[test]
fn vt03_suspended_start_prevents_job_race_escapes_across_200_launches() {
    // VT-03 requirement: zero escapes in 200 launches with CREATE_SUSPENDED + 20 ms delay.
    let (suspended_escapes, _no_grand) = run_job_race_batch(200, true, 20_000);
    assert_eq!(
        suspended_escapes, 0,
        "CREATE_SUSPENDED escaped {suspended_escapes}/200 times!"
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn vt04_shim_argv_matrix_node_direct_and_cmd_mode_through_real_conpty() {
    let shim = repo_root().join("spikes/fake-agent/npm-prefix/fakeagent.cmd");
    let shim_text = std::fs::read_to_string(&shim).expect("read fakeagent.cmd");
    let path_env = std::env::var("PATH").unwrap_or_default();
    let parsed = parse_npm_shim(&shim_text, &shim, &path_env);
    let ParsedNpmShim::Node { program, script } = parsed else {
        panic!("expected npm node shim, got {parsed:?}");
    };

    let dir = tempfile::Builder::new()
        .prefix("sb-pty-vt04-argv-")
        .tempdir()
        .expect("create temp dir");

    let cases: &[(&str, &[&str])] = &[
        ("plain", &["hello", "world"]),
        (
            "spaces",
            &["a b", "  lead and trail  ", r"C:\Program Files\x y"],
        ),
        ("empty", &["", "x", ""]),
        (
            "amp-pipe-redir",
            &[
                "a&b",
                "a|b",
                "a<b>c",
                "x && echo PWNED",
                "(paren)",
                "semi;colon,comma=eq",
            ],
        ),
        ("caret", &["^", "a^b", "^^", "a^&b"]),
        ("bang", &["!", "hi!", "!PATH!", "a!b!c"]),
        ("unicode", &["café", "日本語", "🚀 rocket", "İstanbul ß"]),
        (
            "backslash",
            &[r"C:\dir\", r"a\\b", r"\\server\share\", r"trail\\"],
        ),
        ("tab", &["a\tb"]),
        (
            "percent",
            &[
                "100%",
                "%PATH%",
                "%NOPE_SB%",
                "%%",
                "%~dp0",
                "50% off %USERNAME%",
            ],
        ),
        ("dquote", &["say \"hi\"", "\"", "a\\\"b", "\"\""]),
        ("newline", &["a\nb"]),
    ];

    for (name, args) in cases {
        let log_file = dir.path().join(format!("{name}.direct.json"));
        let mut full_args = vec!["argv".to_string(), log_file.to_string_lossy().into_owned()];
        full_args.extend(args.iter().map(|s| (*s).to_string()));

        // D: node-direct must be exact for ALL 12 nasty cases.
        let mut d_parts = vec![
            quote_msvcrt(program.to_str().expect("utf8")),
            quote_msvcrt(script.to_str().expect("utf8")),
        ];
        for a in &full_args {
            d_parts.push(quote_msvcrt(a));
        }
        let d_cmd = d_parts.join(" ");
        let sess = ProbeSession::spawn(&ProbeConfig {
            command_line: d_cmd,
            conpty_flags: 2,
            suspended: true,
            ..ProbeConfig::default()
        })
        .expect("spawn node-direct");
        let res = sess.close_and_collect(Duration::from_secs(6));
        assert_eq!(res.exit_code, Some(0), "node-direct {name} failed");

        let logged: Value = serde_json::from_slice(
            std::fs::read_to_string(&log_file)
                .expect("read direct log")
                .trim()
                .lines()
                .last()
                .expect("line")
                .as_bytes(),
        )
        .expect("parse json");
        let got: Vec<String> = serde_json::from_value(logged["argv"].clone()).expect("argv");
        let expected: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(got, expected, "node-direct mismatch on case {name}");

        // A: validated cmd mode must reject % / " / newline, and match exact for all others.
        let has_unsafe = args.iter().any(|a| validate_shim_arg(a).is_err());
        if has_unsafe {
            assert!(cmd_shim_command_line(&shim, &full_args, false).is_err());
        } else {
            let cmd_log = dir.path().join(format!("{name}.cmd.json"));
            let mut cmd_args = vec!["argv".to_string(), cmd_log.to_string_lossy().into_owned()];
            cmd_args.extend(args.iter().map(|s| (*s).to_string()));
            let cmd_line = cmd_shim_command_line(&shim, &cmd_args, false).expect("valid cmd");
            let sess_a = ProbeSession::spawn(&ProbeConfig {
                command_line: cmd_line,
                conpty_flags: 2,
                suspended: true,
                ..ProbeConfig::default()
            })
            .expect("spawn cmd shim");
            let res_a = sess_a.close_and_collect(Duration::from_secs(6));
            assert_eq!(res_a.exit_code, Some(0), "cmd mode {name} failed");

            let logged_a: Value = serde_json::from_slice(
                std::fs::read_to_string(&cmd_log)
                    .expect("read cmd log")
                    .trim()
                    .lines()
                    .last()
                    .expect("line")
                    .as_bytes(),
            )
            .expect("parse json");
            let got_a: Vec<String> =
                serde_json::from_value(logged_a["argv"].clone()).expect("argv");
            assert_eq!(got_a, expected, "cmd mode mismatch on case {name}");
        }
    }
}

#[test]
fn vt05_ctrl_c_via_npm_shim_no_batch_prompt_and_kill_tree_leaves_zero_orphans() {
    let dir = tempfile::Builder::new()
        .prefix("sb-pty-vt05-sig-tree-")
        .tempdir()
        .expect("create temp dir");
    let shim = repo_root().join("spikes/fake-agent/npm-prefix/fakeagent.cmd");
    let sig_log = dir.path().join("sig.log");

    let cmd = cmd_shim_command_line(
        &shim,
        &[
            "sig".to_string(),
            sig_log.to_string_lossy().into_owned(),
            "cooked".to_string(),
            "5".to_string(),
        ],
        false,
    )
    .expect("build shim cmd");

    let mut session = ProbeSession::spawn(&ProbeConfig {
        command_line: cmd,
        conpty_flags: 2,
        suspended: true,
        new_group: false,
        ..ProbeConfig::default()
    })
    .expect("spawn shim sig");

    assert!(
        session.wait_for_output(b"READY", Duration::from_secs(4)),
        "shim child did not reach READY"
    );
    session.write_input(b"\x03").expect("send Ctrl+C");

    let res = session.close_and_collect(Duration::from_secs(5));
    let out_str = String::from_utf8_lossy(&res.output);
    assert!(
        !out_str.contains("Terminate batch job"),
        "npm shim unexpectedly emitted batch prompt: {out_str:?}"
    );
    let sig_contents = std::fs::read_to_string(&sig_log).expect("read sig.log");
    assert!(
        sig_contents.contains("SIGINT"),
        "expected SIGINT in log: {sig_contents}"
    );

    // Now test tree kill: spawn node with 3 children (including detached) and TerminateJobObject.
    let node = node_exe();
    let fake_js = repo_root().join("spikes/fake-agent/fake-agent.js");
    let tree_log = dir.path().join("tree.log");
    let tree_cmd = format!(
        "{} {} tree {} 3",
        quote_msvcrt(node.to_str().expect("utf8")),
        quote_msvcrt(fake_js.to_str().expect("utf8")),
        quote_msvcrt(tree_log.to_str().expect("utf8")),
    );
    let mut tree_session = ProbeSession::spawn(&ProbeConfig {
        command_line: tree_cmd,
        conpty_flags: 2,
        suspended: true,
        ..ProbeConfig::default()
    })
    .expect("spawn tree");

    assert!(
        tree_session.wait_for_output(b"TREE ", Duration::from_secs(4)),
        "tree child did not emit TREE"
    );
    std::thread::sleep(Duration::from_millis(200));
    let before = list_descendant_pids(tree_session.pid());
    assert!(
        !before.is_empty(),
        "expected spawned grandchildren before kill"
    );

    tree_session.terminate_job();
    let tree_res = tree_session.close_and_collect(Duration::from_secs(4));
    assert!(
        tree_res.active_process_zero,
        "expected JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO"
    );
    std::thread::sleep(Duration::from_millis(150));
    // Once the root exits Windows may reuse its PID, and unrelated processes
    // (e.g. OneDrive) can then appear as its "children". Only the processes this
    // test actually spawned count as orphans; anything spawned later is covered by
    // JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO above.
    let survivors: Vec<_> = before
        .iter()
        .filter(|(pid, name)| sb_pty::probe::process_alive_with_name(*pid, name))
        .collect();
    assert!(
        survivors.is_empty(),
        "expected 0 surviving descendants after job kill, found {survivors:?}"
    );
}

#[test]
fn vt05_recovers_from_inherited_ctrl_c_ignore() {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    if std::env::var_os("SB_VT05_INHERITED_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current test exe");
        let output = std::process::Command::new(exe)
            .args(["--exact", "vt05_recovers_from_inherited_ctrl_c_ignore"])
            .env("SB_VT05_INHERITED_CHILD", "1")
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .output()
            .expect("spawn CREATE_NEW_PROCESS_GROUP child");
        assert!(
            output.status.success(),
            "child created with CREATE_NEW_PROCESS_GROUP failed VT-05 ({}): stdout={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        return;
    }

    let dir = tempfile::Builder::new()
        .prefix("sb-pty-vt05-inherited-ignore-")
        .tempdir()
        .expect("create temp dir");
    let shim = repo_root().join("spikes/fake-agent/npm-prefix/fakeagent.cmd");
    let sig_log = dir.path().join("sig.log");

    let cmd = cmd_shim_command_line(
        &shim,
        &[
            "sig".to_string(),
            sig_log.to_string_lossy().into_owned(),
            "cooked".to_string(),
            "5".to_string(),
        ],
        false,
    )
    .expect("build shim cmd");

    let mut session = ProbeSession::spawn(&ProbeConfig {
        command_line: cmd,
        conpty_flags: 2,
        suspended: true,
        new_group: false,
        ..ProbeConfig::default()
    })
    .expect("spawn shim sig");

    assert!(
        session.wait_for_output(b"READY", Duration::from_secs(4)),
        "shim child did not reach READY"
    );
    session.write_input(b"\x03").expect("send Ctrl+C");

    let _res = session.close_and_collect(Duration::from_secs(5));
    let sig_contents = std::fs::read_to_string(&sig_log).expect("read sig.log");
    assert!(
        sig_contents.contains("SIGINT"),
        "expected SIGINT in log from CREATE_NEW_PROCESS_GROUP parent: {sig_contents}"
    );
}
