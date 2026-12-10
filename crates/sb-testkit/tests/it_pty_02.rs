//! IT-PTY-02 / VT-04 (C-05): the shim launcher delivers arguments byte-exact through a real
//! `ConPTY` to the real `fake-agent.exe`, in node-direct and in validated cmd mode; cmd mode
//! rejects `"`, `%`, CR, LF and NUL with `-32017`; trailing backslashes survive; unrecognised
//! shims fall back to cmd mode.
//!
//! Node-direct uses `<shimDir>\node.exe` when it exists (04 §3.3), so the harness places a copy
//! of `fake-agent.exe` there; cmd mode runs a non-npm `.cmd` shim that calls `fake-agent.exe %*`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use proptest::prelude::*;
use sb_pty::shim::{BuiltLaunch, BuiltLaunchKind, NpmShimMode, build_shim_launch};
use sb_pty::{HostSelection, PtySize, SpawnRequest, spawn_with_host};
use serde_json::Value;

const BANNED: [char; 5] = ['"', '%', '\r', '\n', '\0'];

const NPM_NODE_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\fake\\cli.js\" %*\r\n";

struct Fixture {
    root: tempfile::TempDir,
    npm_shim: PathBuf,
    plain_shim: PathBuf,
}

fn fixture() -> Fixture {
    let root = tempfile::Builder::new()
        .prefix("sb it02 shim dir ")
        .tempdir()
        .expect("create temp dir");
    let npm = root.path().join("npm prefix");
    std::fs::create_dir_all(npm.join("node_modules").join("fake")).expect("mkdir npm");
    let fake = PathBuf::from(env!("CARGO_BIN_EXE_fake-agent"));
    std::fs::copy(&fake, npm.join("node.exe")).expect("copy fake-agent as node.exe");
    std::fs::write(
        npm.join("node_modules").join("fake").join("cli.js"),
        "// entry\n",
    )
    .expect("script");
    let npm_shim = npm.join("fakeagent.cmd");
    std::fs::write(&npm_shim, NPM_NODE_SHIM).expect("npm shim");
    let plain_shim = root.path().join("plain agent.cmd");
    std::fs::write(
        &plain_shim,
        format!("@echo off\r\n\"{}\" %*\r\n", fake.display()),
    )
    .expect("plain shim");
    Fixture {
        root,
        npm_shim,
        plain_shim,
    }
}

/// Spawns `built` on the inbox host via the `DirectConptyBackend` and returns the argv that
/// `fake-agent.exe` recorded (after `argv[0]`).
fn run_and_record(fixture: &Fixture, built: &BuiltLaunch) -> Vec<String> {
    let record = fixture.root.path().join("record.json");
    let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    env.insert("SWITCHBAY_FAKE_RECORD_ONLY".into(), "1".into());
    env.insert(
        "SWITCHBAY_RECORD_FILE".into(),
        record.clone().into_os_string(),
    );
    let spawned = spawn_with_host(
        SpawnRequest {
            program: built.program.clone(),
            cmdline: built.cmdline.clone().into(),
            cwd: fixture.root.path().to_path_buf(),
            env,
            size: PtySize {
                cols: 200,
                rows: 50,
            },
        },
        &HostSelection::inbox(None),
    )
    .expect("spawn in ConPTY");
    let mut reader = spawned.reader;
    let pump = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = reader.read_to_end(&mut all);
        all
    });
    let exited = spawned.process.wait(Duration::from_secs(15));
    if !matches!(exited, Ok(true)) {
        // The fixture contains the loaded node.exe and the child's current directory.
        let _ = spawned.job.terminate();
        let _ = spawned.process.wait(Duration::from_secs(5));
        let _ = spawned.job.drain_until_empty(Duration::from_secs(5));
    }
    (spawned.closer)();
    let out = pump.join().expect("pump");
    assert!(
        exited.expect("wait"),
        "launch did not exit: {}",
        built.cmdline
    );
    let code = spawned.process.process_exit_code().expect("exit code");
    assert_eq!(
        code,
        0,
        "exit {code} for {} output {:?}",
        built.cmdline,
        String::from_utf8_lossy(&out)
    );
    let rec: Value =
        serde_json::from_slice(&std::fs::read(&record).expect("record written")).expect("json");
    let _ = std::fs::remove_file(&record);
    serde_json::from_value(rec["argv"].clone()).expect("argv array")
}

fn node_direct(fixture: &Fixture, args: &[String]) -> Vec<String> {
    let built = build_shim_launch(&fixture.npm_shim, args, NpmShimMode::Auto, "")
        .expect("node-direct accepts all but NUL");
    let BuiltLaunchKind::NodeDirect { script } = &built.kind else {
        panic!("expected node-direct, got {:?}", built.kind);
    };
    assert_eq!(built.program, fixture.npm_shim.with_file_name("node.exe"));
    let mut got = run_and_record(fixture, &built);
    assert_eq!(
        Path::new(&got.remove(0)),
        script.as_path(),
        "script is the first argument"
    );
    got
}

fn cmd_mode(fixture: &Fixture, args: &[String]) -> Vec<String> {
    let built = build_shim_launch(&fixture.plain_shim, args, NpmShimMode::Auto, "")
        .expect("allowed args pass cmd-mode validation");
    assert_eq!(
        built.kind,
        BuiltLaunchKind::Cmd,
        "unrecognised shim → cmd mode"
    );
    run_and_record(fixture, &built)
}

fn forced_cmd_mode(fixture: &Fixture, args: &[String]) -> Vec<String> {
    let built = build_shim_launch(&fixture.npm_shim, args, NpmShimMode::Cmd, "")
        .expect("allowed args pass cmd-mode validation");
    assert_eq!(built.kind, BuiltLaunchKind::Cmd);
    let mut got = run_and_record(fixture, &built);
    // The npm shim runs `node.exe <script> %*`, so the script comes first here too.
    got.remove(0);
    got
}

fn allowed_arg() -> impl Strategy<Value = String> {
    prop::collection::vec(
        any::<char>().prop_filter("cmd-mode banned", |c| !BANNED.contains(c)),
        0..12,
    )
    .prop_map(|v| v.into_iter().collect())
}

fn node_direct_arg() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>().prop_filter("NUL", |c| *c != '\0'), 0..12)
        .prop_map(|v| v.into_iter().collect())
}

/// Biases generation towards the characters that matter for quoting.
fn tricky_arg(allow_banned: bool) -> BoxedStrategy<String> {
    let mut specials: Vec<char> = " \t&|<>^()!;,=\\*?~'`$#@[]{}éß日🚀".chars().collect();
    if allow_banned {
        specials.extend(['"', '%', '\r', '\n']);
    }
    prop::collection::vec(prop::sample::select(specials), 0..10)
        .prop_map(|v| v.into_iter().collect())
        .boxed()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..ProptestConfig::default() })]

    /// Arbitrary allowed args round-trip byte-exact through BOTH node-direct and cmd mode.
    #[test]
    fn it_pty_02_allowed_args_round_trip_node_direct_and_cmd_mode(
        args in prop::collection::vec(prop_oneof![allowed_arg(), tricky_arg(false)], 0..5),
        trailing in 0_usize..4,
    ) {
        let fixture = fixture();
        let mut args = args;
        if let Some(last) = args.last_mut() {
            last.push_str(&"\\".repeat(trailing));
        }
        prop_assert_eq!(&node_direct(&fixture, &args), &args);
        prop_assert_eq!(&cmd_mode(&fixture, &args), &args);
    }

    /// Node-direct has no character restriction except NUL (`"`, `%`, CR, LF included).
    #[test]
    fn it_pty_02_node_direct_round_trips_cmd_banned_characters(
        args in prop::collection::vec(prop_oneof![node_direct_arg(), tricky_arg(true)], 1..4),
    ) {
        let fixture = fixture();
        prop_assert_eq!(&node_direct(&fixture, &args), &args);
    }
}

#[test]
fn it_pty_02_matrix_trailing_backslashes_forced_cmd_mode_and_rejections() {
    let fixture = fixture();
    let matrix: Vec<String> = [
        "hello",
        "a b",
        "  lead and trail  ",
        r"C:\Program Files\x y",
        "",
        "a&b",
        "a|b",
        "a<b>c",
        "x && echo PWNED",
        "(paren)",
        "semi;colon,comma=eq",
        "^",
        "a^&b",
        "!PATH!",
        "café 日本語 🚀",
        r"C:\dir\",
        r"\\server\share\",
        r"trail\\",
        "a\tb",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    assert_eq!(node_direct(&fixture, &matrix), matrix);
    assert_eq!(cmd_mode(&fixture, &matrix), matrix);
    assert_eq!(forced_cmd_mode(&fixture, &matrix), matrix);

    for bad in ["100%", "%PATH%", "say \"hi\"", "a\rb", "a\nb", "a\0b"] {
        let err = build_shim_launch(
            &fixture.plain_shim,
            &[bad.to_string()],
            NpmShimMode::Auto,
            "",
        )
        .expect_err("banned character must be rejected in cmd mode");
        assert_eq!(err.rpc_code(), -32017, "{bad:?}");
    }
    // Node-direct delivers the cmd-banned ones (NUL aside) exactly.
    let ok: Vec<String> = ["100%", "%PATH%", "say \"hi\"", "a\rb", "a\nb"]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    assert_eq!(node_direct(&fixture, &ok), ok);
    let err = build_shim_launch(&fixture.npm_shim, &["a\0b".into()], NpmShimMode::Auto, "")
        .expect_err("NUL");
    assert_eq!(err.rpc_code(), -32017);
}
