#![forbid(unsafe_code)]
//! Fake Codex app-server CLI (`fake-codex-app-server.exe`) supporting WS, `AF_UNIX`, and `proxy --sock`.

use sb_testkit::app_server::{
    AppServerConfig, AppServerTransport, FakeThread, run_proxy_sync, serve,
};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("proxy") {
        let sock = args
            .windows(2)
            .find(|w| w[0] == "--sock")
            .map(|w| PathBuf::from(&w[1]))
            .ok_or_else(|| anyhow::anyhow!("proxy requires --sock <path>"))?;
        run_proxy_sync(&sock)?;
        return Ok(());
    }

    let mut listen = "ws://127.0.0.1:0".to_string();
    let mut token_sha256: Option<String> = None;
    let mut thread_id = "thr_01".to_string();
    let mut emit_approval = false;
    let mut ready_file: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--listen" if i + 1 < args.len() => {
                listen.clone_from(&args[i + 1]);
                i += 2;
            }
            "--ws-token-sha256" if i + 1 < args.len() => {
                token_sha256 = Some(args[i + 1].clone());
                i += 2;
            }
            "--thread" if i + 1 < args.len() => {
                thread_id.clone_from(&args[i + 1]);
                i += 2;
            }
            "--emit-approval" => {
                emit_approval = true;
                i += 1;
            }
            "--ready-file" if i + 1 < args.len() => {
                ready_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let transport = if let Some(sock) = listen.strip_prefix("unix://") {
        AppServerTransport::Unix(PathBuf::from(sock))
    } else if let Some(addr_str) = listen.strip_prefix("ws://") {
        let clean = addr_str.trim_end_matches('/');
        AppServerTransport::Ws {
            bind_addr: clean.parse()?,
            token_sha256,
        }
    } else {
        anyhow::bail!("unsupported --listen URI `{listen}`");
    };

    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<Option<std::net::SocketAddr>>();
    tokio::spawn(async move {
        if let Ok(maybe_addr) = ready_rx.await
            && let Some(path) = ready_file
        {
            let text = maybe_addr.map_or_else(|| "unix-ready".to_string(), |a| a.to_string());
            let _ = std::fs::write(path, text);
        }
    });

    let cfg = AppServerConfig {
        transport,
        threads: vec![FakeThread {
            id: thread_id,
            // Like a real app-server, report the thread's actual folder: the daemon starts the
            // server in the session's working directory.
            cwd: std::env::current_dir().map_or_else(
                |_| "C:\\repo".to_string(),
                |dir| dir.to_string_lossy().into_owned(),
            ),
        }],
        emit_approval_on_resume: emit_approval,
        emit_rate_limits_on_read: true,
        rollout_after_turn: std::env::var_os("SB_TESTKIT_CODEX_ROLLOUT_AFTER_TURN").is_some(),
    };

    serve(cfg, Some(ready_tx)).await?;
    Ok(())
}
