#![forbid(unsafe_code)]
//! Fake Antigravity CLI (`fake-agy.exe`) for adapter & E2E tests.

use sb_testkit::record::record_invocation_if_requested;
use sb_testkit::script::{ScriptContext, execute_script, load_script};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(debug_assertions)]
    if let Some(marker) = std::env::var_os("SB_TESTKIT_AGY_USAGE_MARKER") {
        if args == ["--version"] {
            println!("1.5.22");
            return Ok(());
        }
        if args == ["usage", "--json"] {
            std::fs::write(
                marker,
                std::env::current_dir()?.to_string_lossy().as_bytes(),
            )?;
            println!(
                r#"{{"quota":{{"daily":{{"remaining_fraction":0.25,"reset_time":"2027-01-15T08:00:00Z"}}}}}}"#
            );
            return Ok(());
        }
    }
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("1.5.9");
        return Ok(());
    }

    if args.iter().any(|arg| arg == "--help") {
        println!("--settings --conversation --prompt-interactive --continue");
        return Ok(());
    }

    record_invocation_if_requested("fake-agy", &args)?;
    if let Some(reply) = sb_testkit::inventory_reply("agy", &args) {
        print!("{reply}");
        return Ok(());
    }

    let mut script_path = std::env::var_os("SWITCHBAY_FAKE_SCRIPT").map(PathBuf::from);
    #[cfg(debug_assertions)]
    if script_path.is_none() {
        script_path = std::env::var_os("SB_TESTKIT_AGY_SCRIPT").map(PathBuf::from);
    }
    let mut settings_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--script" if i + 1 < args.len() => {
                script_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--settings" if i + 1 < args.len() => {
                settings_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    if let Some(path) = script_path {
        let base_dir = path.parent().map(PathBuf::from);
        let script = load_script(&path)?;
        let ctx = ScriptContext {
            plugin_dir: None,
            settings_path,
            base_dir,
        };
        let code = execute_script(&script, &ctx)?;
        std::process::exit(code);
    }

    Ok(())
}
