//! Minimal real-Win32 `ConPTY`, Job Object, descendant inspector, and Ctrl signal helper (`F-08`).

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use thiserror::Error;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, INVALID_HANDLE_VALUE, S_OK,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::{
    AttachConsole, COORD, CTRL_BREAK_EVENT, CTRL_C_EVENT, ClosePseudoConsole, CreatePseudoConsole,
    FreeConsole, GenerateConsoleCtrlEvent, HPCON, ResizePseudoConsole, SetConsoleCtrlHandler,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectAssociateCompletionPortInformation, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{BOOL, HRESULT, PCWSTR, PWSTR, s};

/// `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` Win32 constant (`0x00020016`).
const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE_VALUE: usize = 0x0002_0016;
/// `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` completion key notification (`4`).
const JOB_MSG_ACTIVE_PROCESS_ZERO: usize = 4;

/// Errors raised by [`ProbeSession`] or [`send_ctrl_helper`].
#[derive(Debug, Error)]
pub enum ProbeError {
    /// Win32 API failure.
    #[error("Win32 error at {step}: {source}")]
    Win32 {
        /// Phase where the call failed.
        step: &'static str,
        /// Underlying Win32 error.
        #[source]
        source: windows::core::Error,
    },
    /// `CreatePseudoConsole` returned a non-`S_OK` `HRESULT`.
    #[error("CreatePseudoConsole returned HRESULT {0:?}")]
    Hresult(HRESULT),
    /// Missing `ConPTY` function export inside external DLL.
    #[error("ConPTY symbol `{0}` missing from loaded DLL")]
    MissingSymbol(&'static str),
    /// Child process did not finish or attach as expected.
    #[error("probe error: {0}")]
    Message(String),
}

fn win32_err(step: &'static str, source: windows::core::Error) -> ProbeError {
    ProbeError::Win32 { step, source }
}

/// Configuration for launching a child inside a real Win32 `ConPTY` + Job Object.
#[derive(Debug, Clone)]
pub struct ProbeConfig {
    /// Full Win32 command line passed as `lpCommandLine`.
    pub command_line: String,
    /// Optional explicit executable path (`lpApplicationName`).
    pub application_name: Option<PathBuf>,
    /// Optional working directory (`lpCurrentDirectory`).
    pub cwd: Option<PathBuf>,
    /// Optional explicit environment variables (replaces inherited env when `Some`).
    pub env: Option<Vec<(String, String)>>,
    /// Terminal width in columns.
    pub cols: i16,
    /// Terminal height in rows.
    pub rows: i16,
    /// `ConPTY` creation flags (`PSEUDOCONSOLE_RESIZE_QUIRK = 2` by default).
    pub conpty_flags: u32,
    /// Pass `CREATE_NEW_PROCESS_GROUP` (false per S-11!).
    pub new_group: bool,
    /// Pass `CREATE_SUSPENDED`, assign to job, then `ResumeThread` (true per S-17!).
    pub suspended: bool,
    /// Optional artificial delay (microseconds) before `AssignProcessToJobObject` for VT-03 race tests.
    pub assign_delay_us: u64,
    /// Set `STARTF_USESTDHANDLES` + `INVALID_HANDLE_VALUE` x3 (true per S-01 Evidence 7!).
    pub use_stdhandles: bool,
    /// Optional path to `conpty.dll` (otherwise inbox `kernel32.dll`).
    pub conpty_dll: Option<PathBuf>,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            command_line: String::new(),
            application_name: None,
            cwd: None,
            env: None,
            cols: 80,
            rows: 25,
            conpty_flags: 2,
            new_group: false,
            suspended: true,
            assign_delay_us: 0,
            use_stdhandles: true,
            conpty_dll: None,
        }
    }
}

/// Summary of a finished `ConPTY` probe run.
#[derive(Debug, Clone)]
pub struct ProbeRunResult {
    /// Child process PID.
    pub pid: u32,
    /// Process exit code, or `None` if timed out before exit.
    pub exit_code: Option<u32>,
    /// Raw bytes received from `ConPTY` output pipe.
    pub output: Vec<u8>,
    /// Elapsed time spent in `ClosePseudoConsole`.
    pub close_elapsed: Duration,
    /// Whether `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` arrived within drain window.
    pub active_process_zero: bool,
    /// Elapsed microseconds between `CreateProcessW` return and `AssignProcessToJobObject` return.
    pub assign_window_us: u64,
}

struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel HANDLEs are process-wide waitable/closable handles across threads.
unsafe impl Send for OwnedHandle {}
// SAFETY: Shared references only read the raw handle value for WaitForSingleObject/IsProcessInJob.
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: `self.0` is exclusively owned by this wrapper.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

type CreatePseudoConsoleFn =
    unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type ResizePseudoConsoleFn = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type ClosePseudoConsoleFn = unsafe extern "system" fn(HPCON);

#[derive(Clone, Copy)]
enum ConptyDispatch {
    Inbox,
    Dll {
        create: CreatePseudoConsoleFn,
        resize: ResizePseudoConsoleFn,
        close: ClosePseudoConsoleFn,
    },
}

impl ConptyDispatch {
    fn load(conpty_dll: Option<&Path>) -> Result<Self, ProbeError> {
        let Some(dll) = conpty_dll else {
            return Ok(Self::Inbox);
        };
        let wide: Vec<u16> = dll
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated; `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` ensures `OpenConsole.exe` co-located resolution.
        let module = unsafe {
            LoadLibraryExW(
                PCWSTR(wide.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .map_err(|e| win32_err("LoadLibraryExW", e))?
        };
        // SAFETY: `module` is a valid loaded DLL handle; symbol names are NUL-terminated ASCII literals.
        let p_create = unsafe {
            windows::Win32::System::LibraryLoader::GetProcAddress(module, s!("CreatePseudoConsole"))
        }
        .ok_or(ProbeError::MissingSymbol("CreatePseudoConsole"))?;
        // SAFETY: `module` is valid.
        let p_resize = unsafe {
            windows::Win32::System::LibraryLoader::GetProcAddress(module, s!("ResizePseudoConsole"))
        }
        .ok_or(ProbeError::MissingSymbol("ResizePseudoConsole"))?;
        // SAFETY: `module` is valid.
        let p_close = unsafe {
            windows::Win32::System::LibraryLoader::GetProcAddress(module, s!("ClosePseudoConsole"))
        }
        .ok_or(ProbeError::MissingSymbol("ClosePseudoConsole"))?;

        // SAFETY: Export signatures in `conpty.dll` match Win32 `CreatePseudoConsole`/`ResizePseudoConsole`/`ClosePseudoConsole`.
        unsafe {
            Ok(Self::Dll {
                create: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    CreatePseudoConsoleFn,
                >(p_create),
                resize: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    ResizePseudoConsoleFn,
                >(p_resize),
                close: std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    ClosePseudoConsoleFn,
                >(p_close),
            })
        }
    }

    fn create(
        self,
        size: COORD,
        h_input: HANDLE,
        h_output: HANDLE,
        flags: u32,
    ) -> Result<HPCON, ProbeError> {
        match self {
            Self::Inbox => {
                // SAFETY: `h_input` and `h_output` are valid anonymous pipe handles.
                unsafe { CreatePseudoConsole(size, h_input, h_output, flags) }
                    .map_err(|e| win32_err("CreatePseudoConsole", e))
            }
            Self::Dll { create, .. } => {
                let mut hpc = HPCON::default();
                // SAFETY: `h_input`, `h_output`, and `&raw mut hpc` are valid for DLL ConPTY call.
                let hr = unsafe { (create)(size, h_input, h_output, flags, &raw mut hpc) };
                if hr == S_OK {
                    Ok(hpc)
                } else {
                    Err(ProbeError::Hresult(hr))
                }
            }
        }
    }

    fn resize(self, hpc: HPCON, size: COORD) -> Result<(), ProbeError> {
        match self {
            Self::Inbox => {
                // SAFETY: `hpc` is live.
                unsafe { ResizePseudoConsole(hpc, size) }
                    .map_err(|e| win32_err("ResizePseudoConsole", e))
            }
            Self::Dll { resize, .. } => {
                // SAFETY: `hpc` is live.
                let hr = unsafe { (resize)(hpc, size) };
                if hr == S_OK {
                    Ok(())
                } else {
                    Err(ProbeError::Hresult(hr))
                }
            }
        }
    }

    fn close(self, hpc: HPCON) {
        match self {
            Self::Inbox => {
                // SAFETY: `hpc` is owned and closed once.
                unsafe { ClosePseudoConsole(hpc) };
            }
            Self::Dll { close, .. } => {
                // SAFETY: `hpc` is owned and closed once via DLL export.
                unsafe { (close)(hpc) };
            }
        }
    }
}

/// Live real-ConPTY session with reader thread started before `CreateProcessW`.
pub struct ProbeSession {
    pid: u32,
    assign_window_us: u64,
    hpc: Option<HPCON>,
    dispatch: ConptyDispatch,
    in_w: Option<OwnedHandle>,
    process: OwnedHandle,
    job: OwnedHandle,
    port: OwnedHandle,
    reader_join: Option<JoinHandle<()>>,
    chunk_rx: mpsc::Receiver<Vec<u8>>,
    collected: Vec<u8>,
}

/// Clears any inherited `ignore Ctrl+C` flag (`SetConsoleCtrlHandler(NULL, FALSE)`) so
/// processes subsequently spawned inside `ConPTY` inherit normal `CTRL_C_EVENT` delivery
/// (`04 §6`). Safe and idempotent even when called without an attached console.
pub fn reset_inherited_ctrl_c_ignore() {
    // SAFETY: `SetConsoleCtrlHandler(None, false)` clears the process's inherited
    // ignore-Ctrl+C flag in `kernelbase`/PEB without installing a callback pointer.
    unsafe {
        let _ = SetConsoleCtrlHandler(None, false);
    }
}

impl ProbeSession {
    /// Spawns a child process attached to a real `ConPTY` following `04 §1.2`.
    ///
    /// # Errors
    /// Returns [`ProbeError`] if pipe, pseudoconsole, job, or process creation fails.
    pub fn spawn(cfg: &ProbeConfig) -> Result<Self, ProbeError> {
        Self::spawn_before_job_assignment(cfg, |_| Ok(()))
    }

    /// Runs a probe callback with access to the terminal output before assigning the child to its job.
    ///
    /// # Errors
    /// Returns a launch error or the error returned by the callback.
    pub fn spawn_before_job_assignment(
        cfg: &ProbeConfig,
        before_assignment: impl FnOnce(&mpsc::Receiver<Vec<u8>>) -> Result<(), ProbeError>,
    ) -> Result<Self, ProbeError> {
        reset_inherited_ctrl_c_ignore();
        let dispatch = ConptyDispatch::load(cfg.conpty_dll.as_deref())?;

        let mut in_r = HANDLE::default();
        let mut in_w = HANDLE::default();
        let mut out_r = HANDLE::default();
        let mut out_w = HANDLE::default();

        // SAFETY: Output pointers refer to stack variables; pipes use default security (non-inheritable).
        unsafe {
            CreatePipe(&raw mut in_r, &raw mut in_w, None, 0)
                .map_err(|e| win32_err("CreatePipe(in)", e))?;
            CreatePipe(&raw mut out_r, &raw mut out_w, None, 0)
                .map_err(|e| win32_err("CreatePipe(out)", e))?;
        }
        let pipe_in_read = OwnedHandle(in_r);
        let pipe_in_write = OwnedHandle(in_w);
        let pipe_out_read = OwnedHandle(out_r);
        let pipe_out_write = OwnedHandle(out_w);

        let size = COORD {
            X: cfg.cols,
            Y: cfg.rows,
        };
        let hpc = dispatch.create(size, pipe_in_read.0, pipe_out_write.0, cfg.conpty_flags)?;

        // Conhost duplicates `in_r` and `out_w`; close parent copies so EOF arrives on exit.
        drop(pipe_in_read);
        drop(pipe_out_write);

        // Start blocking reader thread BEFORE CreateProcessW (`04 §1.2` step 5).
        let (chunk_tx, chunk_rx) = mpsc::channel::<Vec<u8>>();
        let out_r_raw = pipe_out_read.0.0 as usize;
        let reader_join = thread::Builder::new()
            .name("sb-pty-probe-r".to_string())
            .spawn(move || {
                let handle = OwnedHandle(HANDLE(out_r_raw as *mut c_void));
                let mut buf = vec![0_u8; 65536];
                loop {
                    let mut read_bytes = 0_u32;
                    // SAFETY: `handle.0` is exclusively owned by this thread until `ERROR_BROKEN_PIPE`/EOF.
                    let ok = unsafe {
                        ReadFile(handle.0, Some(&mut buf), Some(&raw mut read_bytes), None)
                    };
                    match ok {
                        Ok(()) if read_bytes > 0 => {
                            let n = usize::try_from(read_bytes).unwrap_or(0);
                            if chunk_tx.send(buf[..n].to_vec()).is_err() {
                                break;
                            }
                        }
                        Ok(()) | Err(_) => break,
                    }
                }
            })
            .map_err(|e| ProbeError::Message(format!("spawn reader thread: {e}")))?;
        // Ownership transferred to reader thread (`out_r_raw`).
        std::mem::forget(pipe_out_read);

        let (job, port) = create_job_and_port()?;

        let pi = spawn_process_with_conpty(cfg, hpc)?;
        let spawn_done = Instant::now();
        let thread_guard = OwnedHandle(pi.hThread);
        let mut session = Self {
            pid: pi.dwProcessId,
            assign_window_us: 0,
            hpc: Some(hpc),
            dispatch,
            in_w: Some(pipe_in_write),
            process: OwnedHandle(pi.hProcess),
            job,
            port,
            reader_join: Some(reader_join),
            chunk_rx,
            collected: Vec::new(),
        };

        if cfg.assign_delay_us > 0 {
            busy_spin_us(cfg.assign_delay_us);
        }

        let assignment = before_assignment(&session.chunk_rx).and_then(|()| {
            // SAFETY: The session owns valid open job and process handles.
            unsafe { AssignProcessToJobObject(session.job.0, session.process.0) }
                .map_err(|err| win32_err("AssignProcessToJobObject", err))
        });
        session.assign_window_us =
            u64::try_from(spawn_done.elapsed().as_micros()).unwrap_or(u64::MAX);
        if let Err(err) = assignment {
            // SAFETY: Clean up orphaned process if job assignment fails.
            unsafe {
                let _ = TerminateProcess(session.process.0, 1);
            }
            return Err(err);
        }

        if cfg.suspended {
            // SAFETY: `thread_guard.0` is the main thread of `CREATE_SUSPENDED` process.
            let prev = unsafe { ResumeThread(thread_guard.0) };
            if prev == u32::MAX {
                session.terminate_job();
                return Err(ProbeError::Message("ResumeThread failed".to_string()));
            }
        }
        drop(thread_guard);

        Ok(session)
    }

    /// Returns the direct child OS process ID.
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// Returns elapsed microseconds from `CreateProcessW` return to `AssignProcessToJobObject` return.
    #[must_use]
    pub const fn assign_window_us(&self) -> u64 {
        self.assign_window_us
    }

    /// Writes VT input bytes directly to `ConPTY`'s input pipe.
    ///
    /// # Errors
    /// Returns [`ProbeError`] if the pipe is already closed or `WriteFile` fails.
    pub fn write_input(&self, data: &[u8]) -> Result<(), ProbeError> {
        let Some(ref handle) = self.in_w else {
            return Err(ProbeError::Message("input pipe closed".to_string()));
        };
        let mut written = 0_u32;
        // SAFETY: `handle.0` is a valid pipe write handle and `data` is readable for this call.
        unsafe {
            WriteFile(handle.0, Some(data), Some(&raw mut written), None)
                .map_err(|e| win32_err("WriteFile", e))?;
        }
        Ok(())
    }

    /// Resizes the `ConPTY` screen dimensions.
    ///
    /// # Errors
    /// Returns [`ProbeError`] if `ResizePseudoConsole` returns an error `HRESULT`.
    pub fn resize(&self, cols: i16, rows: i16) -> Result<(), ProbeError> {
        let Some(hpc) = self.hpc else {
            return Err(ProbeError::Message("ConPTY closed".to_string()));
        };
        self.dispatch.resize(hpc, COORD { X: cols, Y: rows })
    }

    /// Drains any newly arrived output pipe chunks without blocking.
    pub fn drain_available_output(&mut self) -> &[u8] {
        while let Ok(chunk) = self.chunk_rx.try_recv() {
            self.collected.extend_from_slice(&chunk);
        }
        &self.collected
    }

    /// Waits up to `timeout` for accumulated output to contain `needle`.
    pub fn wait_for_output(&mut self, needle: &[u8], timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let _ = self.drain_available_output();
            if self.collected.windows(needle.len()).any(|w| w == needle) {
                return true;
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            match self
                .chunk_rx
                .recv_timeout(rem.min(Duration::from_millis(25)))
            {
                Ok(chunk) => self.collected.extend_from_slice(&chunk),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Waits for the child process handle up to `timeout`, returning exit code if exited.
    #[must_use]
    pub fn wait_process(&self, timeout: Duration) -> Option<u32> {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(INFINITE);
        // SAFETY: `self.process.0` is a valid process handle.
        let wait_rc = unsafe { WaitForSingleObject(self.process.0, ms) };
        if wait_rc.0 != 0 {
            return None;
        }
        let mut code = 0_u32;
        // SAFETY: `self.process.0` is valid and `code` is writable.
        let ok = unsafe { GetExitCodeProcess(self.process.0, &raw mut code) };
        ok.ok().map(|()| code)
    }

    /// Terminates the entire Job Object (`TerminateJobObject`).
    pub fn terminate_job(&self) {
        // SAFETY: `self.job.0` is an owned job handle.
        unsafe {
            let _ = TerminateJobObject(self.job.0, 1);
        }
    }

    /// Checks whether `pid` is currently assigned to this session's Job Object (`IsProcessInJob`).
    #[must_use]
    pub fn is_pid_in_job(&self, pid: u32) -> Option<bool> {
        // SAFETY: Opens target PID with minimal query right only to inspect job membership.
        let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
        let Ok(h) = proc_handle else {
            return None;
        };
        let guard = OwnedHandle(h);
        let mut inside = BOOL(0);
        // SAFETY: Both `guard.0` and `self.job.0` are valid handles.
        let ok = unsafe { IsProcessInJob(guard.0, Some(self.job.0), &raw mut inside) };
        ok.ok().map(|()| inside.as_bool())
    }

    /// Closes `ConPTY` on a dedicated thread while draining `out_r` until broken-pipe EOF (`04 §5.5`).
    #[must_use]
    pub fn close_and_collect(mut self, drain_timeout: Duration) -> ProbeRunResult {
        let exit_code = self.wait_process(drain_timeout);
        if exit_code.is_none() {
            self.terminate_job();
        }
        let close_elapsed = self.close_conpty_threaded();

        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match self.chunk_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(chunk) => self.collected.extend_from_slice(&chunk),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if Instant::now() >= deadline {
                        break;
                    }
                }
            }
        }
        if let Some(join) = self.reader_join.take() {
            let _ = join.join();
        }
        let _ = self.in_w.take();

        let active_process_zero = wait_active_process_zero(self.port.0, Duration::from_millis(500));

        ProbeRunResult {
            pid: self.pid,
            exit_code,
            output: std::mem::take(&mut self.collected),
            close_elapsed,
            active_process_zero,
            assign_window_us: self.assign_window_us,
        }
    }

    fn close_conpty_threaded(&mut self) -> Duration {
        let Some(hpc) = self.hpc.take() else {
            return Duration::ZERO;
        };
        let dispatch = self.dispatch;
        let hpc_raw = hpc.0;
        let start = Instant::now();
        let closer = thread::Builder::new()
            .name("sb-conpty-close".to_string())
            .spawn(move || {
                dispatch.close(HPCON(hpc_raw));
            })
            .ok();
        if let Some(handle) = closer {
            let _ = handle.join();
        }
        start.elapsed()
    }
}

impl Drop for ProbeSession {
    fn drop(&mut self) {
        if self.hpc.is_some() {
            let _ = self.close_conpty_threaded();
        }
        let _ = self.in_w.take();
        if let Some(join) = self.reader_join.take() {
            let _ = join.join();
        }
    }
}

/// Sends a Ctrl+C or Ctrl+Break signal from a consoleless helper process (`04 §6`, `S-11`).
///
/// # Errors
/// Returns [`ProbeError`] if `AttachConsole`, `SetConsoleCtrlHandler`, or `GenerateConsoleCtrlEvent` fails.
pub fn send_ctrl_helper(
    pid: u32,
    event_break: bool,
    group: u32,
    install_real_handler: bool,
) -> Result<(), ProbeError> {
    // SAFETY: Detaching if currently attached to any console; safe to ignore `ERROR_INVALID_HANDLE`.
    unsafe {
        let _ = FreeConsole();
    }
    // SAFETY: Attaches this helper process to target process's console session.
    unsafe { AttachConsole(pid).map_err(|e| win32_err("AttachConsole", e))? };

    // SAFETY: Ignore CTRL_C so helper does not exit before event delivery completes.
    unsafe {
        SetConsoleCtrlHandler(None, true)
            .map_err(|e| win32_err("SetConsoleCtrlHandler(NULL)", e))?;
    };

    if install_real_handler {
        // SAFETY: `swallow_all` uses `system` ABI and catches `CTRL_BREAK_EVENT`.
        unsafe {
            SetConsoleCtrlHandler(Some(swallow_all_ctrl), true)
                .map_err(|e| win32_err("SetConsoleCtrlHandler(swallow)", e))?;
        }
    }

    let ctrl_event = if event_break {
        CTRL_BREAK_EVENT
    } else {
        CTRL_C_EVENT
    };
    // SAFETY: Dispatches console control event to process group `group` on the attached console.
    let gen_res = unsafe { GenerateConsoleCtrlEvent(ctrl_event, group) };
    std::thread::sleep(Duration::from_millis(100));
    // SAFETY: Detach helper from target console before exit.
    unsafe {
        let _ = FreeConsole();
    }
    gen_res.map_err(|e| win32_err("GenerateConsoleCtrlEvent", e))?;
    Ok(())
}

unsafe extern "system" fn swallow_all_ctrl(_ctrl_type: u32) -> BOOL {
    BOOL(1)
}

/// Whether a process with this PID and executable name is still running.
/// Matching the name as well as the PID guards against PID reuse.
#[must_use]
pub fn process_alive_with_name(pid: u32, name: &str) -> bool {
    // SAFETY: Captures system-wide process snapshot.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let _snap_guard = OwnedHandle(snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `snap` is valid and `entry.dwSize` was initialized above.
    if unsafe { Process32FirstW(snap, &raw mut entry) }.is_err() {
        return false;
    }
    loop {
        if entry.th32ProcessID == pid {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            return String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(name);
        }
        // SAFETY: Continuing snapshot iteration with same initialized `entry`.
        if unsafe { Process32NextW(snap, &raw mut entry) }.is_err() {
            return false;
        }
    }
}

/// Snapshots descendant PIDs + image names rooted at `root_pid` using `ToolHelp32`.
#[must_use]
pub fn list_descendant_pids(root_pid: u32) -> Vec<(u32, String)> {
    // SAFETY: Captures system-wide process snapshot.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let _snap_guard = OwnedHandle(snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    let mut children: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
    // SAFETY: `snap` is valid and `entry.dwSize` was initialized above.
    if unsafe { Process32FirstW(snap, &raw mut entry) }.is_ok() {
        loop {
            let name_len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
            children
                .entry(entry.th32ParentProcessID)
                .or_default()
                .push((entry.th32ProcessID, name));
            // SAFETY: Continuing snapshot iteration with same initialized `entry`.
            if unsafe { Process32NextW(snap, &raw mut entry) }.is_err() {
                break;
            }
        }
    }

    let mut out = Vec::new();
    let mut queue = vec![root_pid];
    let mut seen = HashSet::from([root_pid]);
    while let Some(cur) = queue.pop() {
        if let Some(kids) = children.get(&cur) {
            for (kid_pid, kid_name) in kids {
                if seen.insert(*kid_pid) {
                    out.push((*kid_pid, kid_name.clone()));
                    queue.push(*kid_pid);
                }
            }
        }
    }
    out
}

fn create_job_and_port() -> Result<(OwnedHandle, OwnedHandle), ProbeError> {
    // SAFETY: Creates anonymous Job Object.
    let job_h = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
        .map_err(|e| win32_err("CreateJobObjectW", e))?;
    let job = OwnedHandle(job_h);

    let mut ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    ext.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    let ext_len = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
        .map_err(|_| ProbeError::Message("ext limit size overflow".to_string()))?;
    // SAFETY: `job.0` is valid and `ext` is properly initialized on stack.
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const ext).cast::<c_void>(),
            ext_len,
        )
        .map_err(|e| win32_err("SetInformationJobObject(Limit)", e))?;
    }

    // SAFETY: Creates standalone I/O completion port for job notifications.
    let port_h = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
        .map_err(|e| win32_err("CreateIoCompletionPort", e))?;
    let port = OwnedHandle(port_h);

    let assoc = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
        CompletionKey: job.0.0,
        CompletionPort: port.0,
    };
    let assoc_len = u32::try_from(size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>())
        .map_err(|_| ProbeError::Message("assoc port size overflow".to_string()))?;
    // SAFETY: `job.0` and `port.0` are valid handles matching `assoc`.
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectAssociateCompletionPortInformation,
            (&raw const assoc).cast::<c_void>(),
            assoc_len,
        )
        .map_err(|e| win32_err("SetInformationJobObject(Port)", e))?;
    }

    Ok((job, port))
}

fn spawn_process_with_conpty(
    cfg: &ProbeConfig,
    hpc: HPCON,
) -> Result<PROCESS_INFORMATION, ProbeError> {
    struct AttrListGuard(LPPROC_THREAD_ATTRIBUTE_LIST);
    impl Drop for AttrListGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` was initialized below.
            unsafe {
                DeleteProcThreadAttributeList(self.0);
            }
        }
    }

    let mut attr_size = 0_usize;
    // SAFETY: Expected failure with `ERROR_INSUFFICIENT_BUFFER` queries required byte size.
    let size_res =
        unsafe { InitializeProcThreadAttributeList(None, 1, Some(0), &raw mut attr_size) };
    if let Err(err) = size_res
        && err.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
    {
        return Err(win32_err("InitializeProcThreadAttributeList(size)", err));
    }
    let mut attr_buf = vec![0_u8; attr_size.max(64)];
    let attr_list = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr().cast::<c_void>());
    // SAFETY: `attr_buf` has `attr_size` capacity matching `InitializeProcThreadAttributeList`.
    unsafe {
        InitializeProcThreadAttributeList(Some(attr_list), 1, Some(0), &raw mut attr_size)
            .map_err(|e| win32_err("InitializeProcThreadAttributeList(init)", e))?;
    }
    let _attr_guard = AttrListGuard(attr_list);

    // SAFETY: `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` takes the `HPCON` value itself directly.
    unsafe {
        UpdateProcThreadAttribute(
            attr_list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE_VALUE,
            Some(hpc.0 as *const c_void),
            size_of::<HPCON>(),
            None,
            None,
        )
        .map_err(|e| win32_err("UpdateProcThreadAttribute", e))?;
    }

    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>())
        .map_err(|_| ProbeError::Message("STARTUPINFOEXW size overflow".to_string()))?;
    if cfg.use_stdhandles {
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
        si.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    }
    si.lpAttributeList = attr_list;

    let app_wide: Option<Vec<u16>> = cfg.application_name.as_ref().map(|p| {
        p.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });
    let mut cmd_wide: Vec<u16> = cfg
        .command_line
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let work_dir_wide: Option<Vec<u16>> = cfg.cwd.as_ref().map(|p| {
        p.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });
    let env_wide = cfg.env.as_ref().map(|vars| build_env_block_utf16(vars));

    let mut flags: PROCESS_CREATION_FLAGS =
        EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
    if cfg.suspended {
        flags |= CREATE_SUSPENDED;
    }
    if cfg.new_group {
        flags |= CREATE_NEW_PROCESS_GROUP;
    }

    let mut pi = PROCESS_INFORMATION::default();
    let app_ptr = app_wide
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let cwd_ptr = work_dir_wide
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let env_ptr = env_wide.as_ref().map(|v| v.as_ptr().cast::<c_void>());

    // SAFETY: All strings and `si` remain live and NUL-terminated for `CreateProcessW`; `bInheritHandles = false`.
    unsafe {
        CreateProcessW(
            app_ptr,
            Some(PWSTR(cmd_wide.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            env_ptr,
            cwd_ptr,
            &raw const si.StartupInfo,
            &raw mut pi,
        )
        .map_err(|e| win32_err("CreateProcessW", e))?;
    }

    Ok(pi)
}

fn build_env_block_utf16(vars: &[(String, String)]) -> Vec<u16> {
    let mut sorted: Vec<(&str, &str)> =
        vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    sorted.sort_by_key(|a| a.0.to_ascii_uppercase());

    let mut out = Vec::new();
    for (k, v) in sorted {
        out.extend(k.encode_utf16());
        out.push(u16::from(b'='));
        out.extend(v.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

fn wait_active_process_zero(port: HANDLE, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let rem_ms = u32::try_from(
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis(),
        )
        .unwrap_or(0);
        let mut msg = 0_u32;
        let mut key = 0_usize;
        let mut overlapped = std::ptr::null_mut();
        // SAFETY: Output pointers refer to stack variables; `port` is a valid completion port.
        let res = unsafe {
            GetQueuedCompletionStatus(
                port,
                &raw mut msg,
                &raw mut key,
                &raw mut overlapped,
                rem_ms,
            )
        };
        if res.is_err() {
            return false;
        }
        if usize::try_from(msg).unwrap_or(0) == JOB_MSG_ACTIVE_PROCESS_ZERO {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
    }
}

fn busy_spin_us(us: u64) {
    let start = Instant::now();
    let target = Duration::from_micros(us);
    while start.elapsed() < target {
        std::hint::spin_loop();
    }
}
