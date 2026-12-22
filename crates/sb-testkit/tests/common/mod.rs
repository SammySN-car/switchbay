//! Shared harness for the C-09 tests: runs the real `switchbayd.exe` from a temp
//! `<data>\bin\<version>\` copy (next to `switchbay-ctrl.exe` and, for the `OpenConsole` host, the
//! pinned `conpty.dll` + `OpenConsole.exe` payload) against a temp data directory.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use sb_daemon::paths::{DaemonMetadata, SwitchbayPaths};
use sb_ipc::frame::Frame;
use sb_ipc::pipe::{DEFAULT_HELLO_TIMEOUT, IpcClient};
use sb_protocol::{ClientKind, JsonRpcError, JsonRpcResponse};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::timeout;

/// Daemon instances share the per-user pipe name and mutex: one at a time.
pub static DAEMON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Console host the daemon runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Inbox,
    OpenConsole,
}

impl Host {
    pub fn kind_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::OpenConsole => "openconsole",
        }
    }
}

/// `target\debug`, where cargo puts every workspace binary.
pub fn target_dir() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_fake-agent"))
        .parent()
        .expect("target dir")
        .to_path_buf()
}

pub fn fake_agent() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-agent"))
}

/// A workspace binary from another package; built on demand when this test package was built
/// alone (`cargo test -p sb-testkit`).
pub fn workspace_bin(package: &str, name: &str) -> PathBuf {
    let path = target_dir().join(format!("{name}.exe"));
    if !path.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .args(["build", "--offline", "-p", package, "--bin", name])
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .status()
            .expect("run cargo build");
        assert!(status.success(), "cargo build -p {package} failed");
    }
    assert!(path.is_file(), "{} missing", path.display());
    path
}

pub fn openconsole_payload() -> PathBuf {
    std::env::var_os("SWITCHBAY_CONPTY_DIR").map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.cache/conpty")
                .join(sb_pty::host::OPENCONSOLE_VERSION)
                .join("x64")
        },
        PathBuf::from,
    )
}

/// TOML single-quoted literal (paths contain backslashes).
pub fn toml_lit(s: &str) -> String {
    assert!(!s.contains('\''), "path with a quote: {s}");
    format!("'{s}'")
}

/// One `[[generic.presets]]` entry.
pub struct Preset<'a> {
    pub id: &'a str,
    pub command: &'a str,
    pub args: &'a [&'a str],
    pub resume_args: &'a [&'a str],
    pub initial_prompt_args: &'a [&'a str],
}

fn toml_list(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|s| toml_lit(s)).collect();
    format!("[{}]", inner.join(", "))
}

/// Refuses to start a test daemon from a build without debug assertions. Those builds compile
/// out `SWITCHBAY_DATA_DIR`, so the daemon would use the real `%LOCALAPPDATA%\Switchbay`
/// (AGENTS.md zero-footprint rule). Use the debug or `perf` profile, never `--release`.
pub fn assert_test_overrides_compiled_in() {
    #[cfg(not(debug_assertions))]
    panic!(
        "test daemons need debug assertions (debug or `--profile perf`): a release daemon \
         ignores SWITCHBAY_DATA_DIR and would write to the real data folder"
    );
}

/// A running daemon on a temp data directory.
pub struct Daemon {
    pub host: Host,
    pub data: Option<TempDir>,
    pub work: PathBuf,
    pub bin: PathBuf,
    child: Option<Child>,
    pub meta: DaemonMetadata,
    /// Spawn → `daemon.json` written (the pipe is listening by then; NFR-007).
    pub started_in: Duration,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Daemon {
    /// Starts `switchbayd.exe` with `presets` and the fake agents' directory in
    /// `launcher.extra_search_dirs`.
    pub fn start(host: Host, presets: &[Preset<'_>]) -> Self {
        let data = tempfile::Builder::new()
            .prefix("sb-c09-")
            .tempdir()
            .expect("temp data dir");
        Self::start_in(data, host, presets)
    }

    /// Starts a daemon on an existing data directory (a restart after [`Self::take_data`]).
    pub fn start_in(data: TempDir, host: Host, presets: &[Preset<'_>]) -> Self {
        Self::start_configured(data, host, presets, "")
    }

    pub fn start_configured(
        data: TempDir,
        host: Host,
        presets: &[Preset<'_>],
        extra_config: &str,
    ) -> Self {
        Self::start_configured_with_env(data, host, presets, extra_config, &[])
    }

    pub fn start_configured_with_env(
        data: TempDir,
        host: Host,
        presets: &[Preset<'_>],
        extra_config: &str,
        env: &[(&str, &Path)],
    ) -> Self {
        assert_test_overrides_compiled_in();
        let guard = DAEMON_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let work = data.path().join("work");
        std::fs::create_dir_all(&work).expect("work dir");
        // Hosted runners use an 8.3 short temp dir (`RUNNER~1`); the daemon resolves the long
        // form, so tests that compare or key by this path must start from it too.
        let work = sb_pty::winenv::normalize_path(&work);

        let bin = data.path().join("bin").join(env!("CARGO_PKG_VERSION"));
        std::fs::create_dir_all(&bin).expect("bin dir");
        let daemon_exe = workspace_bin("sb-daemon", "switchbayd");
        let ctrl_exe = workspace_bin("sb-ctrl", "switchbay-ctrl");
        copy_retry(&daemon_exe, &bin.join("switchbayd.exe"));
        copy_retry(&ctrl_exe, &bin.join("switchbay-ctrl.exe"));
        if host == Host::OpenConsole {
            let payload = openconsole_payload();
            for file in ["conpty.dll", "OpenConsole.exe", "payload-manifest.json"] {
                std::fs::copy(payload.join(file), bin.join(file)).unwrap_or_else(|e| {
                    panic!(
                        "copy {file} from {} (run scripts/fetch-conpty.ps1): {e}",
                        payload.display()
                    )
                });
            }
        }

        let mut config = format!(
            "schema = 1\n\n[launcher]\nextra_search_dirs = [{}]\n",
            toml_lit(&target_dir().to_string_lossy())
        );
        for p in presets {
            let _ = write!(
                config,
                "\n[[generic.presets]]\nid = {}\ndisplay_name = {}\ncommand = {}\nargs = {}\nresume_args = {}\ninitial_prompt_args = {}\nenabled = true\n",
                toml_lit(p.id),
                toml_lit(&format!("Fake {}", p.id)),
                toml_lit(p.command),
                toml_list(p.args),
                toml_list(p.resume_args),
                toml_list(p.initial_prompt_args),
            );
        }
        config.push_str(extra_config);
        std::fs::write(data.path().join("config.toml"), config).expect("config.toml");

        let paths = SwitchbayPaths::from_data_dir(data.path().to_path_buf());
        // A crashed daemon leaves its daemon.json behind.
        let _ = std::fs::remove_file(paths.daemon_json_path());
        let spawned = Instant::now();
        let child = Command::new(bin.join("switchbayd.exe"))
            .env("SWITCHBAY_DATA_DIR", data.path())
            // The footprint and inventory scanners honour these; a developer's own value would
            // point test daemons at a real agent folder.
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .env_remove("GEMINI_CLI_HOME")
            // A machine-wide Gemini hooks install (docs/11 §4.6) lives under Program Files; a test
            // daemon must not pick up whatever the developer machine has installed there. The
            // daemon reads the registry environment, so this debug-build override is needed.
            .env("SWITCHBAY_PROGRAM_FILES", data.path().join("Program Files"))
            .envs(env.iter().copied())
            .args(["--started-by", "manual"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn switchbayd");
        let deadline = Instant::now() + Duration::from_secs(20);
        let meta = loop {
            if let Ok(meta) = paths.read_daemon_json() {
                break meta;
            }
            // NFR-007 timing: poll finely so the measurement is not the poll interval.
            assert!(Instant::now() < deadline, "daemon.json never appeared");
            std::thread::sleep(Duration::from_millis(2));
        };
        let started_in = spawned.elapsed();
        Self {
            host,
            data: Some(data),
            work,
            bin,
            child: Some(child),
            meta,
            started_in,
            _guard: guard,
        }
    }

    pub fn data_dir(&self) -> &Path {
        self.data.as_ref().expect("data dir").path()
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().expect("daemon child").id()
    }

    pub async fn client(&self) -> Client {
        let mut client =
            IpcClient::connect_with_retry(&self.meta.pipe, None, DEFAULT_HELLO_TIMEOUT)
                .await
                .expect("connect to daemon");
        client
            .hello(&self.meta.token, ClientKind::Ui)
            .await
            .expect("hello");
        Client {
            ipc: client,
            next_id: 1000,
            pending: VecDeque::new(),
        }
    }

    /// Waits for the daemon to exit on its own (after `daemon.shutdown`).
    pub fn wait_exit(&mut self, limit: Duration) -> Option<i32> {
        let child = self.child.as_mut()?;
        let deadline = Instant::now() + limit;
        loop {
            if let Some(status) = child.try_wait().expect("try_wait daemon") {
                self.child = None;
                return status.code();
            }
            assert!(Instant::now() < deadline, "daemon did not exit");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Stops the daemon process and hands back the data directory (for a restart).
    pub fn take_data(mut self) -> TempDir {
        self.kill_process();
        self.data.take().expect("data dir")
    }

    /// Terminates the daemon process (crash stand-in).
    pub fn kill_process(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.kill_process();
        // Job handles close with the daemon; give the agents a moment to release the temp
        // directory, then delete it (also on panic).
        if let Some(data) = self.data.take() {
            let path = data.path().to_path_buf();
            for _ in 0..100 {
                if std::fs::remove_dir_all(&path).is_ok() || !path.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            drop(data);
        }
    }
}

/// Copies `from` to `to`, retrying while a just-exited process still maps the target.
fn copy_retry(from: &Path, to: &Path) {
    for attempt in 0..100 {
        match std::fs::copy(from, to) {
            Ok(_) => return,
            Err(e) if attempt == 99 => panic!("copy {} -> {}: {e}", from.display(), to.display()),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// A pipe client that keeps notifications and terminal frames that arrive between replies.
pub struct Client {
    pub ipc: IpcClient,
    next_id: i64,
    pub pending: VecDeque<Frame>,
}

pub const DEADLINE: Duration = Duration::from_secs(30);

impl Client {
    async fn wire(&mut self, limit: Duration) -> Option<Frame> {
        timeout(limit, self.ipc.recv_frame())
            .await
            .ok()
            .map(|r| r.expect("read frame").expect("pipe open"))
    }

    pub async fn request(&mut self, method: &str, params: Value) -> JsonRpcResponse {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.ipc
            .send_raw_frame(&Frame::Json(
                serde_json::to_vec(&body).expect("json").into(),
            ))
            .await
            .expect("send request");
        loop {
            let frame = self.wire(DEADLINE).await.expect("reply deadline");
            if let Frame::Json(bytes) = &frame
                && let Ok(reply) = serde_json::from_slice::<JsonRpcResponse>(bytes)
                && reply.id == id
                && (reply.result.is_some() || reply.error.is_some())
            {
                return reply;
            }
            self.pending.push_back(frame);
        }
    }

    pub async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let reply = self.request(method, params).await;
        assert!(reply.error.is_none(), "{method} failed: {:?}", reply.error);
        reply.result.expect("result")
    }

    pub async fn rpc_err(&mut self, method: &str, params: Value) -> JsonRpcError {
        let reply = self.request(method, params).await;
        reply
            .error
            .unwrap_or_else(|| panic!("{method} must fail, got {:?}", reply.result))
    }

    /// Asserts the `03 §4.1` code and `data.kind`.
    pub async fn expect_code(
        &mut self,
        method: &str,
        params: Value,
        code: i32,
        kind: &str,
    ) -> Value {
        let err = self.rpc_err(method, params).await;
        assert_eq!(err.code, code, "{method}: {err:?}");
        let data = err.data.unwrap_or(Value::Null);
        assert_eq!(data["kind"], kind, "{method}: {data}");
        data
    }

    /// Next frame matching `pred` (pending first), within `limit`.
    pub async fn next_matching(
        &mut self,
        limit: Duration,
        mut pred: impl FnMut(&Frame) -> bool,
    ) -> Option<Frame> {
        if let Some(pos) = self.pending.iter().position(&mut pred) {
            return self.pending.remove(pos);
        }
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let frame = self.wire(left).await?;
            if pred(&frame) {
                return Some(frame);
            }
            self.pending.push_back(frame);
        }
    }

    /// Next JSON notification `method` whose params satisfy `pred`.
    pub async fn notification(
        &mut self,
        method: &str,
        limit: Duration,
        mut pred: impl FnMut(&Value) -> bool,
    ) -> Value {
        let frame = self
            .next_matching(limit, |f| {
                notification_of(f, method).is_some_and(|p| pred(&p))
            })
            .await
            .unwrap_or_else(|| panic!("no {method} notification"));
        notification_of(&frame, method).expect("notification params")
    }

    /// Polls `term.snapshotText` until the screen contains `needle`.
    pub async fn wait_screen(&mut self, session_id: &str, needle: &str, limit: Duration) -> String {
        let deadline = Instant::now() + limit;
        loop {
            let reply = self
                .request("term.snapshotText", json!({ "sessionId": session_id }))
                .await;
            let text = reply
                .result
                .as_ref()
                .and_then(|r| r["text"].as_str())
                .unwrap_or_default()
                .to_string();
            if text.contains(needle) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "screen never showed {needle:?}; last screen:\n{text}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Polls `session.get` until `pred` holds for the summary.
    pub async fn wait_session(
        &mut self,
        session_id: &str,
        limit: Duration,
        mut pred: impl FnMut(&Value) -> bool,
    ) -> Value {
        let deadline = Instant::now() + limit;
        loop {
            let got = self
                .rpc("session.get", json!({ "sessionId": session_id }))
                .await;
            if pred(&got) {
                return got;
            }
            assert!(
                Instant::now() < deadline,
                "session never reached the expected state: {got}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

pub fn notification_of(frame: &Frame, method: &str) -> Option<Value> {
    let Frame::Json(bytes) = frame else {
        return None;
    };
    let v: Value = serde_json::from_slice(bytes).ok()?;
    (v["method"] == method).then(|| v["params"].clone())
}

/// `session.launch` params for preset `id` in `cwd`.
pub fn launch_params(preset: &str, cwd: &Path) -> Value {
    json!({
        "agent": "generic",
        "presetId": preset,
        "cwd": cwd.to_string_lossy(),
        "size": { "cols": 100, "rows": 30 },
    })
}

/// Writes a fake-agent JSON script and returns its path.
pub fn write_script(dir: &Path, name: &str, steps: &Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_vec(&json!({ "steps": steps })).expect("json"),
    )
    .expect("write script");
    path
}

/// Whether process `pid` is still running.
pub fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the handle is checked and closed; `code` is a valid out pointer.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0_u32;
        let ok = GetExitCodeProcess(handle, &raw mut code).is_ok();
        let _ = CloseHandle(handle);
        ok && code == u32::try_from(STILL_ACTIVE.0).unwrap_or(259)
    }
}

/// Waits until none of `pids` is running.
pub fn wait_all_dead(pids: &[u32], limit: Duration) -> Vec<u32> {
    let deadline = Instant::now() + limit;
    loop {
        let alive: Vec<u32> = pids.iter().copied().filter(|p| pid_alive(*p)).collect();
        if alive.is_empty() || Instant::now() >= deadline {
            return alive;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
