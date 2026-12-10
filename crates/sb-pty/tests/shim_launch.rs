//! C-05 / VT-04: shim launcher and quoting properties (`04 §3.1`, `§3.3`). The byte-exact round
//! trip through a real `ConPTY` is in `crates/sb-testkit/tests/it_pty_02.rs`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use proptest::prelude::*;
use sb_pty::quote::{
    MAX_CMD_LINE_CHARS, MAX_CREATE_PROCESS_CHARS, ShimArgError, cmd_shim_command_line,
};
use sb_pty::shim::{
    BuiltLaunchKind, NpmShimMode, build_cmd_launch, build_direct_launch, build_shim_launch,
    system_cmd_exe,
};

const BANNED: [char; 5] = ['"', '%', '\r', '\n', '\0'];

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-shim-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn shim_path() -> PathBuf {
    PathBuf::from(r"C:\Users\x\AppData\Roaming\npm\agent.cmd")
}

/// Any char except the five banned ones (all of Unicode scalar values otherwise).
fn allowed_char() -> impl Strategy<Value = char> {
    any::<char>().prop_filter("banned in cmd mode", |c| !BANNED.contains(c))
}

fn allowed_arg() -> impl Strategy<Value = String> {
    prop::collection::vec(allowed_char(), 0..24).prop_map(|v| v.into_iter().collect())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    /// cmd mode rejects `"`, `%`, CR, LF and NUL with -32017 naming the character, wherever it is.
    #[test]
    fn cmd_mode_rejects_every_banned_character(
        prefix in allowed_arg(),
        suffix in allowed_arg(),
        banned in prop::sample::select(BANNED.to_vec()),
        position in 0_usize..3,
    ) {
        let arg = format!("{prefix}{banned}{suffix}");
        let mut args = vec!["ok".to_string(); 3];
        args[position] = arg.clone();
        let err = build_cmd_launch(&shim_path(), &args).expect_err("banned char must be rejected");
        prop_assert_eq!(err.rpc_code(), -32017);
        match err {
            ShimArgError::UnsafeChar { arg: bad, ch, .. } => {
                prop_assert_eq!(bad, arg);
                prop_assert!(BANNED.contains(&ch));
                prop_assert_eq!(ch, banned);
            }
            other @ ShimArgError::TooLong { .. } => prop_assert!(false, "unexpected {other:?}"),
        }
    }

    /// Every allowed argument is accepted, wrapped in quotes, and a trailing backslash run of
    /// length n becomes 2n so the closing quote is not escaped.
    #[test]
    fn cmd_mode_doubles_trailing_backslashes_only(
        base in allowed_arg().prop_filter("no trailing backslash", |s| !s.ends_with('\\')),
        n in 0_usize..6,
    ) {
        let arg = format!("{base}{}", "\\".repeat(n));
        let built = build_cmd_launch(&shim_path(), std::slice::from_ref(&arg)).expect("allowed arg");
        prop_assert_eq!(built.kind, BuiltLaunchKind::Cmd);
        prop_assert_eq!(&built.program, &system_cmd_exe());
        let expected_tail = format!(
            "\"{}\" /d /v:off /s /c \"\"{}\" \"{}{}\"\"",
            system_cmd_exe().display(),
            shim_path().display(),
            base,
            "\\".repeat(2 * n)
        );
        prop_assert_eq!(built.cmdline, expected_tail);
    }

    /// Direct / node-direct accept everything except NUL.
    #[test]
    fn direct_mode_accepts_everything_but_nul(arg in any::<String>()) {
        let r = build_direct_launch(Path::new(r"C:\bin\agent.exe"), std::slice::from_ref(&arg));
        if arg.contains('\0') {
            prop_assert_eq!(r.expect_err("NUL").rpc_code(), -32017);
        } else {
            prop_assert!(r.is_ok());
        }
    }
}

#[test]
fn cmd_mode_shim_path_and_length_limits() {
    let long = "a".repeat(MAX_CMD_LINE_CHARS);
    let err = build_cmd_launch(&shim_path(), &[long]).expect_err("too long");
    assert_eq!(err.rpc_code(), -32013);
    assert!(matches!(
        err,
        ShimArgError::TooLong {
            limit: MAX_CMD_LINE_CHARS,
            ..
        }
    ));
    // Length counts UTF-16 units, not bytes: 3000 × "日" is 9000 bytes but 3000 units.
    assert!(build_cmd_launch(&shim_path(), &["日".repeat(3000)]).is_ok());

    let long = "a".repeat(MAX_CREATE_PROCESS_CHARS);
    let err = build_direct_launch(Path::new(r"C:\a.exe"), &[long]).expect_err("too long");
    assert_eq!(err.rpc_code(), -32013);
    assert!(build_direct_launch(Path::new(r"C:\a.exe"), &["a".repeat(30_000)]).is_ok());

    // A shim path with a banned character can never be run in cmd mode.
    let bad = PathBuf::from(r"C:\100%\agent.cmd");
    assert_eq!(
        build_cmd_launch(&bad, &[]).expect_err("percent").rpc_code(),
        -32017
    );
    // The unvalidated builder still exists only for the VT-04 "without validation" control.
    assert!(cmd_shim_command_line(&bad, &[], true).is_ok());
}

const NPM_NODE_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\a\\cli.js\" %*\r\n";

#[test]
fn shim_mode_selection_node_direct_npm_exe_cmd_and_forced_cmd() {
    let dir = temp_dir("select");
    let shim = dir.join("agent.cmd");
    std::fs::write(&shim, NPM_NODE_SHIM).expect("write shim");
    std::fs::create_dir_all(dir.join("node_modules").join("a")).expect("mkdir");
    std::fs::write(dir.join("node_modules").join("a").join("cli.js"), "").expect("script");
    std::fs::write(dir.join("node.exe"), "MZ").expect("local node");
    let args = vec!["say \"hi\" 100%".to_string()];

    let built = build_shim_launch(&shim, &args, NpmShimMode::Auto, "").expect("node-direct");
    assert_eq!(built.program, dir.join("node.exe"));
    assert!(matches!(built.kind, BuiltLaunchKind::NodeDirect { .. }));
    assert!(
        built.cmdline.ends_with(r#" "say \"hi\" 100%""#),
        "{}",
        built.cmdline
    );

    // launcher.npm_shim_mode = "cmd": always cmd mode, so the same args are refused.
    let err = build_shim_launch(&shim, &args, NpmShimMode::Cmd, "").expect_err("cmd mode");
    assert_eq!(err.rpc_code(), -32017);
    assert_eq!(NpmShimMode::from_config("cmd"), NpmShimMode::Cmd);
    assert_eq!(NpmShimMode::from_config("auto"), NpmShimMode::Auto);

    // npm exe template → the target exe directly.
    let exe_shim = dir.join("oc.cmd");
    std::fs::write(
        &exe_shim,
        "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\bin\\oc.exe\"   %*\r\n",
    )
    .expect("write exe shim");
    std::fs::create_dir_all(dir.join("bin")).expect("mkdir bin");
    std::fs::write(dir.join("bin").join("oc.exe"), "MZ").expect("exe");
    let built = build_shim_launch(&exe_shim, &args, NpmShimMode::Auto, "").expect("npm exe");
    assert_eq!(built.kind, BuiltLaunchKind::Direct);
    assert_eq!(built.program, dir.join("bin").join("oc.exe"));

    // Unrecognised shim and .bat files → cmd mode.
    let custom = dir.join("custom.cmd");
    std::fs::write(&custom, "@echo off\r\nnode \"%~dp0\\x.js\" %*\r\n").expect("custom");
    let built = build_shim_launch(&custom, &["a b".into()], NpmShimMode::Auto, "").expect("cmd");
    assert_eq!(built.kind, BuiltLaunchKind::Cmd);
    let bat = dir.join("x.bat");
    std::fs::write(&bat, NPM_NODE_SHIM).expect("bat");
    let built = build_shim_launch(&bat, &[], NpmShimMode::Auto, "").expect("bat cmd");
    assert_eq!(built.kind, BuiltLaunchKind::Cmd);

    // Shims larger than 64 KiB are not parsed → cmd mode.
    let big = dir.join("big.cmd");
    std::fs::write(
        &big,
        format!("{NPM_NODE_SHIM}{}", "REM x\r\n".repeat(10_000)),
    )
    .expect("big");
    let built = build_shim_launch(&big, &[], NpmShimMode::Auto, "").expect("big cmd");
    assert_eq!(built.kind, BuiltLaunchKind::Cmd);
    let _ = std::fs::remove_dir_all(&dir);
}
