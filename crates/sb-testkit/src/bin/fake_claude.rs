#![forbid(unsafe_code)]
//! Fake Claude Code CLI (`fake-claude.exe`) for adapter & E2E tests.

use sb_testkit::record::record_invocation_if_requested;
use sb_testkit::script::{ScriptContext, execute_script, load_script};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("2.1.340 (Claude Code)");
        return Ok(());
    }
    if args.windows(2).any(|w| w == ["agents", "--json"]) {
        #[cfg(debug_assertions)]
        if let Some(path) = std::env::var_os("SB_TESTKIT_CLAUDE_AGENTS_JSON")
            && let Ok(listing) = std::fs::read_to_string(path)
        {
            print!("{listing}");
            return Ok(());
        }
        println!("[]");
        return Ok(());
    }

    record_invocation_if_requested("fake-claude", &args)?;
    if let Some(reply) = sb_testkit::inventory_reply("claude", &args) {
        print!("{reply}");
        return Ok(());
    }

    #[cfg(debug_assertions)]
    if std::env::var_os("SB_TESTKIT_CLAUDE_SIDELOAD_DISABLED").is_some()
        && args.iter().any(|arg| arg == "--plugin-dir")
    {
        eprintln!("Plugin loading disabled by your organization");
        std::process::exit(1);
    }

    let mut script_path = std::env::var_os("SWITCHBAY_FAKE_SCRIPT").map(PathBuf::from);
    #[cfg(debug_assertions)]
    if script_path.is_none() {
        script_path = std::env::var_os("SB_TESTKIT_CLAUDE_SCRIPT").map(PathBuf::from);
    }
    let mut plugin_dir: Option<PathBuf> = None;
    let mut settings_path: Option<PathBuf> = None;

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
            _ => i += 1,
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

    Ok(())
}
