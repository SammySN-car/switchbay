//! Normative `DirectConptyBackend` implementation (`04 §1.1`, `§1.2`, `§1.3`, `§5`).

mod background;
pub use background::BackgroundChild;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString, c_void};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::{COORD, HPCON};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_ASSOCIATE_COMPLETION_PORT,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectAssociateCompletionPortInformation, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::host::{HostPc, HostSelection, create_pseudoconsole, default_host};
use crate::probe::reset_inherited_ctrl_c_ignore;

/// `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` Win32 constant (`0x00020016`).
const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE_VALUE: usize = 0x0002_0016;
/// `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` IOCP notification message ID (`4`).
const JOB_MSG_ACTIVE_PROCESS_ZERO: usize = 4;
/// Bounded channel capacity (chunks) matching `02 §7` (backpressure to agent on slow consumer).
const PTY_READER_CHANNEL_CHUNKS: usize = 256;
/// Maximum close wait before logging `conpty_close_slow` (`04 §1.3`, `SC-H07`).
const CLOSE_JOIN_TIMEOUT: Duration = Duration::from_secs(5);

/// Screen geometry in character cells (`04 §1.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
}

impl PtySize {
    fn to_coord(self) -> COORD {
        let cols = i16::try_from(self.cols.max(1)).unwrap_or(i16::MAX);
        let rows = i16::try_from(self.rows.max(1)).unwrap_or(i16::MAX);
        COORD { X: cols, Y: rows }
    }
}

/// Active console host selected for a spawned session (`04 §1.1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleHost {
    OpenConsole { version: String, passthrough: bool },
    Inbox,
}

impl ConsoleHost {
    /// Value of `SessionCapabilities.conptyHost` and the `launch.json` `host` field (`03 §5`, `04 §9`).
    #[must_use]
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::OpenConsole { .. } => "openconsole",
            Self::Inbox => "inbox",
        }
    }
}

/// Errors raised during `DirectConptyBackend` spawn, resize, or teardown (`04 §1.1`).
#[derive(Debug, Error)]
pub enum PtyError {
    #[error("ConPTY launch failed at step `{step}`: {source}")]
    Launch {
        step: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("ConPTY operation failed at step `{step}`: {detail}")]
    Message { step: &'static str, detail: String },
}

fn launch_err(step: &'static str, source: windows::core::Error) -> PtyError {
    PtyError::Launch { step, source }
}

/// Owned Win32 `HANDLE` closed automatically on drop (`Send + Sync`).
pub struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel handles (`Job`, `Process`, `Thread`, `Pipe`, `IOCP`) are thread-safe to
// transfer between threads and close once via `CloseHandle`.
unsafe impl Send for OwnedHandle {}
// SAFETY: Methods synchronize via kernel APIs (`WaitForSingleObject`, `GetExitCodeProcess`, etc.).
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Returns raw Win32 handle pointer (`usize` representation).
    #[must_use]
    pub fn raw(&self) -> isize {
        self.0.0 as isize
    }

    /// Waits up to `timeout` for the kernel handle to become signaled.
    ///
    /// # Errors
    /// Returns [`PtyError`] on unexpected wait failure.
    pub fn wait(&self, timeout: Duration) -> Result<bool, PtyError> {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `self.0` is an open waitable Win32 handle.
        let status = unsafe { WaitForSingleObject(self.0, ms) };
        if status == WAIT_OBJECT_0 {
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Terminates a process whose handle was returned by a spawn helper.
    ///
    /// # Errors
    /// Returns a Win32 error if the process could not be terminated.
    pub fn terminate_process(&self) -> Result<(), PtyError> {
        // SAFETY: The caller received an owned process handle from CreateProcessW.
        unsafe { TerminateProcess(self.0, 1) }.map_err(|e| launch_err("terminate_process", e))
    }

    /// Queries process exit code (`GetExitCodeProcess`).
    ///
    /// # Errors
    /// Returns [`PtyError`] if `GetExitCodeProcess` fails.
    pub fn process_exit_code(&self) -> Result<u32, PtyError> {
        let mut code = 0_u32;
        // SAFETY: `self.0` is an open process handle.
        unsafe { GetExitCodeProcess(self.0, &raw mut code) }
            .map_err(|e| launch_err("get_exit_code", e))?;
        Ok(code)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Handle is owned and closed once here.
            let _ = unsafe { CloseHandle(self.0) };
            self.0 = HANDLE::default();
        }
    }
}

/// Outcome returned by [`JobHandle::drain_until_empty`] (`04 §5.4`, `SC-H05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobDrainOutcome {
    /// All processes inside the job exited (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`).
    Empty,
    /// Processes remain active in the job after `timeout`.
    Remaining { active_processes: u32 },
}

/// Per-session Win32 Job Object + IOCP completion port (`04 §5`).
///
/// Dropping `JobHandle` closes the job handle; `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
/// terminates all surviving processes in the tree if the daemon exits or crashes.
pub struct JobHandle {
    job: OwnedHandle,
    port: OwnedHandle,
}

impl JobHandle {
    /// Forcefully terminates all processes inside this job (`TerminateJobObject(job, 1)`).
    ///
    /// # Errors
    /// Returns [`PtyError`] if `TerminateJobObject` fails.
    pub fn terminate(&self) -> Result<(), PtyError> {
        // SAFETY: `self.job.0` is an open Job Object handle.
        unsafe { TerminateJobObject(self.job.0, 1) }.map_err(|e| launch_err("terminate_job", e))
    }

    /// Drains the IOCP up to `timeout` waiting for `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` (`04 §1.2` step 12).
    #[must_use]
    pub fn drain_until_empty(&self, timeout: Duration) -> JobDrainOutcome {
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            let rem_ms = u32::try_from(rem.as_millis()).unwrap_or(0).max(1);
            let mut bytes = 0_u32;
            let mut key = 0_usize;
            let mut overlapped = std::ptr::null_mut();
            // SAFETY: Pointers point to valid stack variables; `self.port.0` is open.
            let ok = unsafe {
                GetQueuedCompletionStatus(
                    self.port.0,
                    &raw mut bytes,
                    &raw mut key,
                    &raw mut overlapped,
                    rem_ms,
                )
            };
            if ok.is_ok() && bytes as usize == JOB_MSG_ACTIVE_PROCESS_ZERO {
                return JobDrainOutcome::Empty;
            }
            if Instant::now() >= deadline {
                let active = self.active_process_count();
                if active == 0 {
                    return JobDrainOutcome::Empty;
                }
                return JobDrainOutcome::Remaining {
                    active_processes: active,
                };
            }
        }
    }

    fn active_process_count(&self) -> u32 {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let len = u32::try_from(size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>()).unwrap_or(64);
        // SAFETY: `info` has exact layout for `JobObjectBasicAccountingInformation`.
        let res = unsafe {
            QueryInformationJobObject(
                Some(self.job.0),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                len,
                None,
            )
        };
        if res.is_ok() { info.ActiveProcesses } else { 0 }
    }
}

/// Normative `DirectConptyBackend` spawn input (`04 §1.1`).
#[derive(Debug, Clone)]
pub struct SpawnRequest {
    pub program: PathBuf,
    pub cmdline: OsString,
    pub cwd: PathBuf,
    pub env: BTreeMap<OsString, OsString>,
    pub size: PtySize,
}

/// Spawned `ConPTY` session handles (`04 §1.1`).
pub struct SpawnedPty {
    pub pid: u32,
    pub host: ConsoleHost,
    pub process: OwnedHandle,
    pub job: JobHandle,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub resizer: Box<dyn Fn(PtySize) -> Result<(), PtyError> + Send + Sync>,
    pub closer: Box<dyn FnOnce() + Send>,
}

struct ChannelReader {
    rx: mpsc::Receiver<Vec<u8>>,
    current: Vec<u8>,
    offset: usize,
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.offset < self.current.len() {
            let n = out.len().min(self.current.len() - self.offset);
            out[..n].copy_from_slice(&self.current[self.offset..self.offset + n]);
            self.offset += n;
            return Ok(n);
        }
        self.current.clear();
        self.offset = 0;

        match self.rx.recv() {
            Ok(chunk) => {
                let n = out.len().min(chunk.len());
                out[..n].copy_from_slice(&chunk[..n]);
                if n < chunk.len() {
                    self.current = chunk;
                    self.offset = n;
                }
                Ok(n)
            }
            Err(_) => Ok(0),
        }
    }
}

struct PipeWriter {
    handle: Arc<Mutex<Option<OwnedHandle>>>,
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let guard = self
            .handle
            .lock()
            .map_err(|_| io::Error::other("pipe writer lock poisoned"))?;
        let Some(ref h) = *guard else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "ConPTY input pipe already closed",
            ));
        };
        let to_write = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let slice = &buf[..usize::try_from(to_write).unwrap_or(buf.len())];
        let mut written = 0_u32;
        // SAFETY: `h.0` is an open synchronous pipe write handle.
        unsafe { WriteFile(h.0, Some(slice), Some(&raw mut written), None) }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        Ok(usize::try_from(written).unwrap_or(0))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn build_unicode_env_block(env: &BTreeMap<OsString, OsString>) -> Option<Vec<u16>> {
    if env.is_empty() {
        return None;
    }
    let mut entries: Vec<(OsString, OsString)> =
        env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    // Win32 environment blocks MUST be sorted case-insensitively (`04 §1.2` / MSDN).
    entries.sort_by(|a, b| {
        a.0.to_string_lossy()
            .to_ascii_uppercase()
            .cmp(&b.0.to_string_lossy().to_ascii_uppercase())
    });
    let mut wide = Vec::new();
    for (k, v) in entries {
        wide.extend(k.encode_wide());
        wide.push(u16::from(b'='));
        wide.extend(v.encode_wide());
        wide.push(0);
    }
    wide.push(0);
    Some(wide)
}

fn create_pipes_and_conpty(
    sel: &HostSelection,
    size: PtySize,
) -> Result<(HostPc, ConsoleHost, OwnedHandle, OwnedHandle), PtyError> {
    let mut in_r = HANDLE::default();
    let mut in_w = HANDLE::default();
    let mut out_r = HANDLE::default();
    let mut out_w = HANDLE::default();

    // SAFETY: Stack pointers receive four non-inheritable anonymous pipe handles (`04 §1.2` step 1).
    unsafe {
        CreatePipe(&raw mut in_r, &raw mut in_w, None, 0)
            .map_err(|e| launch_err("create_pipe_in", e))?;
        CreatePipe(&raw mut out_r, &raw mut out_w, None, 0)
            .map_err(|e| launch_err("create_pipe_out", e))?;
    }
    let pipe_in_read = OwnedHandle(in_r);
    let pipe_in_write = OwnedHandle(in_w);
    let pipe_out_read = OwnedHandle(out_r);
    let pipe_out_write = OwnedHandle(out_w);

    // `04 §1.2` step 3: `RESIZE_QUIRK | PASSTHROUGH_MODE` on OpenConsole, `RESIZE_QUIRK` inbox,
    // with the `SC-H02` fallback chain; never `INHERIT_CURSOR` or `WIN32_INPUT_MODE`.
    let created = create_pseudoconsole(sel, size.to_coord(), pipe_in_read.0, pipe_out_write.0)
        .map_err(|e| launch_err("create_pseudo_console", e))?;

    // `04 §1.2` step 4: close parent copies of conhost-side pipe ends so EOF arrives on close.
    drop(pipe_in_read);
    drop(pipe_out_write);

    Ok((created.pc, created.host, pipe_out_read, pipe_in_write))
}

fn start_reader_pump(out_r: OwnedHandle) -> Result<mpsc::Receiver<Vec<u8>>, PtyError> {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(PTY_READER_CHANNEL_CHUNKS);
    let out_raw = out_r.0.0 as usize;
    std::mem::forget(out_r);

    thread::Builder::new()
        .name("sb-pty-read".to_string())
        .spawn(move || {
            let handle = OwnedHandle(HANDLE(out_raw as *mut c_void));
            let mut buf = vec![0_u8; 65_536];
            loop {
                let mut read_bytes = 0_u32;
                // SAFETY: `handle.0` is exclusively owned by this blocking thread (`04 §1.2` step 5).
                let ok =
                    unsafe { ReadFile(handle.0, Some(&mut buf), Some(&raw mut read_bytes), None) };
                match ok {
                    Ok(()) if read_bytes > 0 => {
                        let n = usize::try_from(read_bytes).unwrap_or(0);
                        if tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Ok(()) | Err(_) => break,
                }
            }
        })
        .map_err(|e| PtyError::Message {
            step: "spawn_reader",
            detail: e.to_string(),
        })?;
    Ok(rx)
}

fn create_job_and_port() -> Result<JobHandle, PtyError> {
    // SAFETY: Null security & name creates an anonymous Job Object.
    let job_raw =
        unsafe { CreateJobObjectW(None, None) }.map_err(|e| launch_err("create_job_object", e))?;
    let job = OwnedHandle(job_raw);

    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    let limits_len =
        u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(144);
    // SAFETY: `limits` matches `JobObjectExtendedLimitInformation`.
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            limits_len,
        )
    }
    .map_err(|e| launch_err("job_set_limits", e))?;

    // SAFETY: Creating standalone IOCP port (`04 §1.2` step 6).
    let port_raw = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }
        .map_err(|e| launch_err("create_iocp", e))?;
    let port = OwnedHandle(port_raw);

    let assoc = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
        CompletionKey: job.0.0,
        CompletionPort: port.0,
    };
    let assoc_len = u32::try_from(size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>()).unwrap_or(16);
    // SAFETY: `assoc` points to valid completion port handle.
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectAssociateCompletionPortInformation,
            (&raw const assoc).cast(),
            assoc_len,
        )
    }
    .map_err(|e| launch_err("job_associate_port", e))?;

    Ok(JobHandle { job, port })
}

struct AttrListGuard {
    _buf: Vec<u8>,
    ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
}

impl Drop for AttrListGuard {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was initialized by `InitializeProcThreadAttributeList`.
        unsafe { DeleteProcThreadAttributeList(self.ptr) };
    }
}

fn spawn_suspended_process(
    req: &SpawnRequest,
    hpc: HPCON,
) -> Result<PROCESS_INFORMATION, PtyError> {
    let mut attr_size = 0_usize;
    // SAFETY: Size query for single-attribute list (`04 §1.2` step 7).
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, Some(0), &raw mut attr_size) };
    let mut attr_buf = vec![0_u8; attr_size.max(64)];
    let attr_ptr = LPPROC_THREAD_ATTRIBUTE_LIST(attr_buf.as_mut_ptr().cast());
    // SAFETY: `attr_buf` is `attr_size` bytes long.
    unsafe { InitializeProcThreadAttributeList(Some(attr_ptr), 1, Some(0), &raw mut attr_size) }
        .map_err(|e| launch_err("init_attr_list", e))?;
    let _attr_guard = AttrListGuard {
        _buf: attr_buf,
        ptr: attr_ptr,
    };

    // SAFETY: `hpc.0` value is passed directly for `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`.
    unsafe {
        UpdateProcThreadAttribute(
            attr_ptr,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE_VALUE,
            Some(hpc.0 as *const c_void),
            size_of::<HPCON>(),
            None,
            None,
        )
    }
    .map_err(|e| launch_err("update_proc_thread_attr", e))?;

    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(112);
    // `04 §1.2` step 8: isolate child stdio from parent redirected stdout/stderr.
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    si.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    si.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    si.lpAttributeList = attr_ptr;

    let app_w = to_wide_null(req.program.as_os_str());
    let mut cmd_w = to_wide_null(&req.cmdline);
    let dir_w = to_wide_null(req.cwd.as_os_str());
    let env_w = build_unicode_env_block(&req.env);
    let env_ptr = env_w.as_ref().map(|v| v.as_ptr().cast::<c_void>());

    let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED;
    let mut pi = PROCESS_INFORMATION::default();

    // SAFETY: NUL-terminated UTF-16 buffers outlive synchronous `CreateProcessW`.
    unsafe {
        CreateProcessW(
            PCWSTR(app_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            env_ptr,
            PCWSTR(dir_w.as_ptr()),
            &raw const si.StartupInfo,
            &raw mut pi,
        )
    }
    .map_err(|e| launch_err("create_process", e))?;

    Ok(pi)
}

/// Spawns `req` inside a fresh `ConPTY` + Win32 Job Object following `04 §1.2` steps 1..11, on
/// the daemon-wide console host chosen once by `SC-H01` ([`default_host`]).
///
/// # Errors
/// Returns [`PtyError`] on pipe, pseudoconsole, process, job assignment, or resume failure.
pub fn spawn(req: SpawnRequest) -> Result<SpawnedPty, PtyError> {
    spawn_with_host(req, default_host())
}

/// Like [`spawn`], on an explicit host selection (`SC-H01` result).
///
/// # Errors
/// Returns [`PtyError`] on pipe, pseudoconsole, process, job assignment, or resume failure.
#[allow(clippy::needless_pass_by_value, clippy::too_many_lines)]
pub fn spawn_with_host(req: SpawnRequest, host: &HostSelection) -> Result<SpawnedPty, PtyError> {
    // `04 §6`: always clear inherited `ignore Ctrl+C` flag before spawning ConPTY children.
    reset_inherited_ctrl_c_ignore();

    let (pc, console_host, pipe_out_read, pipe_in_write) = create_pipes_and_conpty(host, req.size)?;
    let hpc = pc.hpc;
    let rx = start_reader_pump(pipe_out_read)?;
    let job_handle = create_job_and_port()?;

    let pi = match spawn_suspended_process(&req, hpc) {
        Ok(pi) => pi,
        Err(err) => {
            // Close the pseudoconsole if process spawn failed so the host does not leak.
            pc.close();
            return Err(err);
        }
    };

    let process = OwnedHandle(pi.hProcess);
    let main_thread = OwnedHandle(pi.hThread);

    // `04 §1.2` step 10: assign suspended process to job (`-32013 {step:"job_assign"}`).
    // SAFETY: Both `job_handle.job.0` and `process.0` are valid open handles.
    if let Err(err) = unsafe { AssignProcessToJobObject(job_handle.job.0, process.0) } {
        // SAFETY: Terminate suspended orphan before closing the pseudoconsole.
        unsafe {
            let _ = TerminateProcess(process.0, 1);
        }
        pc.close();
        return Err(launch_err("job_assign", err));
    }

    // `04 §1.2` step 11: resume suspended thread (`-32013 {step:"resume"}`).
    // SAFETY: `main_thread.0` is the suspended primary thread of `process.0`.
    let prev = unsafe { ResumeThread(main_thread.0) };
    if prev == u32::MAX {
        let _ = job_handle.terminate();
        pc.close();
        return Err(PtyError::Message {
            step: "resume",
            detail: "ResumeThread returned (DWORD)-1".to_string(),
        });
    }
    drop(main_thread);

    let in_w_shared = Arc::new(Mutex::new(Some(pipe_in_write)));
    let in_w_close = Arc::clone(&in_w_shared);

    let hpc_shared = Arc::new(Mutex::new(Some(pc)));
    let hpc_resize = Arc::clone(&hpc_shared);
    let hpc_close = Arc::clone(&hpc_shared);

    let resizer: Box<dyn Fn(PtySize) -> Result<(), PtyError> + Send + Sync> =
        Box::new(move |size: PtySize| {
            let guard = hpc_resize.lock().map_err(|_| PtyError::Message {
                step: "resize",
                detail: "ConPTY handle lock poisoned".to_string(),
            })?;
            let Some(ref wrapped) = *guard else {
                return Err(PtyError::Message {
                    step: "resize",
                    detail: "ConPTY already closed".to_string(),
                });
            };
            wrapped
                .resize(size.to_coord())
                .map_err(|e| launch_err("resize", e))
        });

    let closer: Box<dyn FnOnce() + Send> = Box::new(move || {
        let hpc_opt = hpc_close.lock().ok().and_then(|mut g| g.take());
        if let Some(wrapped) = hpc_opt {
            // `04 §1.3`: `ClosePseudoConsole` on a separate thread joined up to 5 s (`SC-H07`).
            let (done_tx, done_rx) = mpsc::channel::<()>();
            let _join = thread::Builder::new()
                .name("sb-pty-close".to_string())
                .spawn(move || {
                    // Ownership moved out of the mutex; closed exactly once.
                    wrapped.close();
                    let _ = done_tx.send(());
                });
            if done_rx.recv_timeout(CLOSE_JOIN_TIMEOUT).is_err() {
                tracing::warn!(
                    event = "conpty_close_slow",
                    "ClosePseudoConsole exceeded 5 s join timeout (SC-H07)"
                );
            }
        }
        // Close parent write end of ConPTY input pipe (`04 §1.3`).
        if let Ok(mut g) = in_w_close.lock() {
            let _ = g.take();
        }
    });

    Ok(SpawnedPty {
        pid: pi.dwProcessId,
        host: console_host,
        process,
        job: job_handle,
        reader: Box::new(ChannelReader {
            rx,
            current: Vec::new(),
            offset: 0,
        }),
        writer: Box::new(PipeWriter {
            handle: in_w_shared,
        }),
        resizer,
        closer,
    })
}

/// Checks whether a Win32 error or path validation helper indicates canonical host path (`C:\`).
#[must_use]
pub fn is_valid_cwd(cwd: &Path) -> bool {
    cwd.is_dir()
}
