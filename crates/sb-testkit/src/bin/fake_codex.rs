#![forbid(unsafe_code)]
//! Fake Codex CLI (`fake-codex.exe`) for adapter & E2E tests.

use sb_testkit::app_server::run_proxy_sync;
use sb_testkit::record::record_invocation_if_requested;
use sb_testkit::script::{ScriptContext, execute_script, load_script};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("codex-cli 0.177.1");
        return Ok(());
    }

    record_invocation_if_requested("fake-codex", &args)?;
    if let Some(reply) = sb_testkit::inventory_reply("codex", &args) {
        print!("{reply}");
        return Ok(());
    }
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("SB_TESTKIT_CODEX_ARGV") {
        std::fs::write(path, serde_json::to_vec(&args)?)?;
    }

    if args.first().map(String::as_str) == Some("app-server")
        && args.get(1).map(String::as_str) == Some("proxy")
        && let Some(idx) = args.iter().position(|a| a == "--sock")
        && let Some(sock) = args.get(idx + 1)
    {
        run_proxy_sync(std::path::Path::new(sock))?;
        return Ok(());
    }

    #[cfg(debug_assertions)]
    if let Some(helper) = std::env::var_os("SB_TESTKIT_CODEX_APP_SERVER")
        && args.first().is_some_and(|arg| arg == "app-server")
    {
        if let Some(socket) = args
            .windows(2)
            .find(|w| w[0] == "--listen")
            .and_then(|w| w[1].strip_prefix("unix://"))
        {
            let leaf = std::path::Path::new(socket)
                .parent()
                .ok_or_else(|| anyhow::anyhow!("socket leaf"))?;
            std::fs::create_dir(leaf)?;
        }
        let mut fake_server = std::process::Command::new(helper);
        fake_server
            .args(&args[1..])
            .args(["--thread", "01bf4e2c-c860-49ef-9eca-406754361cf5"]);
        if std::env::var_os("SB_TESTKIT_CODEX_APPROVAL_LOG").is_some()
            || std::env::var_os("SB_TESTKIT_CODEX_PERMISSIONS_ONLY").is_some()
        {
            fake_server.arg("--emit-approval");
        }
        let status = fake_server.status()?;
        std::process::exit(status.code().unwrap_or(1));
    }

    let mut script_path = std::env::var_os("SWITCHBAY_FAKE_SCRIPT").map(PathBuf::from);
    #[cfg(debug_assertions)]
    if script_path.is_none() {
        script_path = std::env::var_os("SB_TESTKIT_CODEX_SCRIPT").map(PathBuf::from);
    }
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--script" && i + 1 < args.len() {
            script_path = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            i += 1;
        }
    }

    if let Some(path) = script_path {
        let base_dir = path.parent().map(PathBuf::from);
        let script = load_script(&path)?;
        let ctx = ScriptContext {
            plugin_dir: None,
            settings_path: None,
            base_dir,
        };
        let code = execute_script(&script, &ctx)?;
        std::process::exit(code);
    }

    Ok(())
}
