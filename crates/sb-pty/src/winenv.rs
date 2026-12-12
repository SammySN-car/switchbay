//! Win32 helpers for executable detection (`04 §2`): the user's registry `PATH`, path
//! normalisation (`GetFullPathNameW` + `GetLongPathNameW`) and a bounded one-shot process run
//! (no PTY, `CREATE_NO_WINDOW`, stdin null, killed as a tree on timeout).

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE};
use windows::Win32::Storage::FileSystem::{GetFullPathNameW, GetLongPathNameW, GetShortPathNameW};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows::core::PCWSTR;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Waits for a child file creation or write without opening any files in the directory.
/// A timeout or unsupported directory returns false.
#[must_use]
pub fn wait_directory_write(path: &Path, timeout: Duration) -> bool {
    use windows::Win32::Foundation::{ERROR_IO_PENDING, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING, ReadDirectoryChangesW,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: This wrapper exclusively owns the open handle.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    let path = wide(path.as_os_str());
    // SAFETY: The path is NUL terminated and the resulting handle is owned by the caller.
    let Ok(dir) = (unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }) else {
        return false;
    };
    let dir = Handle(dir);
    // SAFETY: Creates an unnamed event without borrowed security attributes.
    let Ok(event) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
        return false;
    };
    let event = Handle(event);
    let mut operation = OVERLAPPED {
        hEvent: event.0,
        ..OVERLAPPED::default()
    };
    let mut buffer = [0_u32; 1024];
    // SAFETY: The buffer is DWORD-aligned and both it and OVERLAPPED remain live until completion.
    let submitted = unsafe {
        ReadDirectoryChangesW(
            dir.0,
            buffer.as_mut_ptr().cast(),
            4096,
            false,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
            None,
            Some(&raw mut operation),
            None,
        )
    };
    if let Err(error) = submitted
        && error.code() != windows::core::HRESULT::from_components(1, 7, ERROR_IO_PENDING.0)
    {
        return false;
    }
    let timeout = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    // SAFETY: Both handles and all operation storage are valid. Always drain the operation
    // after cancellation before allowing the stack storage to go out of scope.
    unsafe {
        let changed = WaitForSingleObject(event.0, timeout) == WAIT_OBJECT_0;
        if !changed {
            let _ = CancelIoEx(dir.0, Some(&raw const operation));
        }
        let mut bytes = 0;
        let completed = GetOverlappedResult(dir.0, &raw const operation, &raw mut bytes, true);
        changed && completed.is_ok()
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Returns a Windows short path when the filesystem supplies one.
#[must_use]
pub fn short_path(path: &Path) -> Option<PathBuf> {
    let src = wide(path.as_os_str());
    // SAFETY: The input is NUL-terminated and the first call queries the required buffer size.
    let need = unsafe { GetShortPathNameW(PCWSTR(src.as_ptr()), None) };
    if need == 0 {
        return None;
    }
    let mut buf = vec![0; need as usize];
    // SAFETY: The output slice holds the number of UTF-16 units requested above.
    let got = unsafe { GetShortPathNameW(PCWSTR(src.as_ptr()), Some(&mut buf)) };
    if got == 0 || got >= need {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..got as usize])))
}

/// Returns the local calendar clock for a Unix epoch millisecond timestamp.
#[must_use]
pub fn local_clock(millis: i64) -> Option<[u16; 6]> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
    let ticks = u64::try_from(millis)
        .ok()?
        .checked_mul(10_000)?
        .checked_add(116_444_736_000_000_000)?;
    let parts = ticks.to_le_bytes();
    let filetime = FILETIME {
        dwLowDateTime: u32::from_le_bytes(parts[..4].try_into().ok()?),
        dwHighDateTime: u32::from_le_bytes(parts[4..].try_into().ok()?),
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: All structures are valid and live for both calls. None selects the system zone.
    unsafe {
        FileTimeToSystemTime(&raw const filetime, &raw mut utc).ok()?;
        SystemTimeToTzSpecificLocalTimeEx(None, &raw const utc, &raw mut local).ok()?;
    }
    Some([
        local.wYear,
        local.wMonth,
        local.wDay,
        local.wHour,
        local.wMinute,
        local.wSecond,
    ])
}

/// Windows build number for scoping capability cache entries to the host OS.
#[must_use]
pub fn windows_build_number() -> Option<String> {
    reg_string(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )?
    .into_string()
    .ok()
    .filter(|build| !build.is_empty() && build.bytes().all(|byte| byte.is_ascii_digit()))
}

fn reg_string(root: HKEY, subkey: &str, value: &str) -> Option<OsString> {
    let sub = wide(OsStr::new(subkey));
    let val = wide(OsStr::new(value));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut size = 0_u32;
    // SAFETY: Size query with valid NUL-terminated key/value names.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            flags,
            None,
            None,
            Some(&raw mut size),
        )
    };
    if status != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut buf = vec![0_u16; (size as usize).div_ceil(2) + 1];
    let mut bytes = u32::try_from(buf.len() * 2).unwrap_or(u32::MAX);
    // SAFETY: `buf` holds `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(sub.as_ptr()),
            PCWSTR(val.as_ptr()),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(OsString::from_wide(&buf[..len]))
}

/// Expands `%VAR%` references with the current process environment (`ExpandEnvironmentStringsW`).
#[must_use]
pub fn expand_env_strings(s: &OsStr) -> OsString {
    let src = wide(s);
    // SAFETY: Size query with a NUL-terminated source.
    let need = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), None) };
    if need == 0 {
        return s.to_os_string();
    }
    let mut buf = vec![0_u16; need as usize];
    // SAFETY: `buf` has `need` UTF-16 units.
    let got = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) };
    if got == 0 || got > need {
        return s.to_os_string();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
}

/// The user's current `PATH` as a fresh Explorer process would build it (`04 §2` step 3):
/// `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment\Path` followed by
/// `HKCU\Environment\Path`, each expanded. Empty entries are dropped.
#[must_use]
pub fn registry_path_dirs() -> Vec<PathBuf> {
    let machine = reg_string(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        "Path",
    );
    let user = reg_string(HKEY_CURRENT_USER, "Environment", "Path");
    let mut out = Vec::new();
    for raw in [machine, user].into_iter().flatten() {
        let expanded = expand_env_strings(&raw);
        for part in expanded.to_string_lossy().split(';') {
            let t = part.trim().trim_matches('"');
            if !t.is_empty() {
                out.push(PathBuf::from(t));
            }
        }
    }
    out
}

/// `04 §2` step 6: strip trailing `\r`/whitespace, then `GetFullPathNameW`, then
/// `GetLongPathNameW` (expands 8.3 names; kept as the full path if the long-name call fails).
#[must_use]
pub fn normalize_path(path: &Path) -> PathBuf {
    let trimmed = path.to_string_lossy().trim_end().to_string();
    let src = wide(OsStr::new(&trimmed));
    // SAFETY: Size query.
    let need = unsafe { GetFullPathNameW(PCWSTR(src.as_ptr()), None, None) };
    let full = if need == 0 {
        PathBuf::from(&trimmed)
    } else {
        let mut buf = vec![0_u16; need as usize];
        // SAFETY: `buf` has `need` units.
        let got = unsafe { GetFullPathNameW(PCWSTR(src.as_ptr()), Some(&mut buf), None) };
        if got == 0 || got >= need {
            PathBuf::from(&trimmed)
        } else {
            PathBuf::from(OsString::from_wide(&buf[..got as usize]))
        }
    };
    let full_w = wide(full.as_os_str());
    // SAFETY: Size query.
    let need = unsafe { GetLongPathNameW(PCWSTR(full_w.as_ptr()), None) };
    if need == 0 {
        return full;
    }
    let mut buf = vec![0_u16; need as usize];
    // SAFETY: `buf` has `need` units.
    let got = unsafe { GetLongPathNameW(PCWSTR(full_w.as_ptr()), Some(&mut buf)) };
    if got == 0 || got >= need {
        return full;
    }
    PathBuf::from(OsString::from_wide(&buf[..got as usize]))
}

/// Captured result of [`run_captured`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedRun {
    /// Exit code, `None` when the run timed out and was killed.
    pub exit_code: Option<u32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

struct OwnedH(HANDLE);

impl Drop for OwnedH {
    fn drop(&mut self) {
        // SAFETY: Owned handle, closed once (for a job, `KILL_ON_JOB_CLOSE` ends any survivors).
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn kill_on_close_job() -> Option<OwnedH> {
    // SAFETY: Anonymous job object.
    let h = unsafe { CreateJobObjectW(None, None) }.ok()?;
    let job = OwnedH(h);
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let len = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).ok()?;
    // SAFETY: `limits` has the layout of `JobObjectExtendedLimitInformation`.
    unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            len,
        )
    }
    .ok()?;
    Some(job)
}

/// Runs `program` with the raw command-line tail `args_raw` (no PTY, `CREATE_NO_WINDOW`, stdin
/// null), capturing stdout/stderr. The process is placed in a kill-on-close Job Object so a
/// timeout ends the whole tree (`04 §2` step 8 version probes).
///
/// # Errors
/// Returns the spawn error if the process cannot be started.
pub fn run_captured(
    program: &Path,
    args_raw: &str,
    env: Option<&std::collections::BTreeMap<OsString, OsString>>,
    timeout: Duration,
) -> std::io::Result<CapturedRun> {
    run_captured_with_flags(program, args_raw, env, None, timeout, CREATE_NO_WINDOW)
}

/// [`run_captured`] in working directory `cwd` (inventory commands run in the repo, `11 §3.1`).
///
/// # Errors
/// Returns an error when the process cannot be started or waited on.
pub fn run_captured_in(
    program: &Path,
    args_raw: &str,
    env: Option<&std::collections::BTreeMap<OsString, OsString>>,
    cwd: &Path,
    timeout: Duration,
) -> std::io::Result<CapturedRun> {
    run_captured_with_flags(program, args_raw, env, Some(cwd), timeout, CREATE_NO_WINDOW)
}

/// Runs a bounded native Claude registry fallback without a console.
///
/// # Errors
/// Returns an error when the native process cannot be started or waited on.
pub fn run_claude_agents(
    program: &Path,
    env: &std::collections::BTreeMap<OsString, OsString>,
) -> std::io::Result<CapturedRun> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    run_captured_with_flags(
        program,
        "agents --json",
        Some(env),
        None,
        Duration::from_secs(10),
        CREATE_NO_WINDOW | DETACHED_PROCESS,
    )
}

fn run_captured_with_flags(
    program: &Path,
    args_raw: &str,
    env: Option<&std::collections::BTreeMap<OsString, OsString>>,
    cwd: Option<&Path>,
    timeout: Duration,
    flags: u32,
) -> std::io::Result<CapturedRun> {
    let mut cmd = Command::new(program);
    if !args_raw.is_empty() {
        cmd.raw_arg(args_raw);
    }
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    if let Some(env) = env {
        cmd.env_clear();
        cmd.envs(env);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(flags);
    let mut child = cmd.spawn()?;
    let job = kill_on_close_job();
    if let Some(ref j) = job {
        // SAFETY: Valid job and child process handles.
        let _ = unsafe { AssignProcessToJobObject(j.0, HANDLE(child.as_raw_handle())) };
    }
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_t = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.take(4 * 1024 * 1024).read_to_end(&mut v);
        }
        v
    });
    let err_t = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.take(4 * 1024 * 1024).read_to_end(&mut v);
        }
        v
    });
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break Some(st);
        }
        if Instant::now() >= deadline {
            timed_out = true;
            if let Some(ref j) = job {
                // SAFETY: Valid job handle.
                let _ = unsafe { TerminateJobObject(j.0, 1) };
            }
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Kill anything the probe left behind before joining the readers (open pipes would block).
    if let Some(ref j) = job {
        // SAFETY: Valid job handle.
        let _ = unsafe { TerminateJobObject(j.0, 1) };
    }
    drop(job);
    let stdout = out_t.join().unwrap_or_default();
    let stderr = err_t.join().unwrap_or_default();
    Ok(CapturedRun {
        exit_code: status.and_then(|s| s.code()).map(i32::cast_unsigned),
        stdout,
        stderr,
        timed_out,
    })
}

/// `04 §4` step 1: the user's current environment as Explorer would provide it —
/// `CreateEnvironmentBlock(token, inherit = FALSE)` for the calling process's own user token.
/// Entries whose name starts with `=` (per-drive cwd markers) are skipped.
///
/// # Errors
/// Returns the Win32 error if the token cannot be opened or the block cannot be created.
pub fn user_environment_block()
-> windows::core::Result<std::collections::BTreeMap<OsString, OsString>> {
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    // SAFETY: Pseudo-handle of the current process; `token` receives an owned handle.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
            &raw mut token,
        )
    }?;
    let token_guard = OwnedH(token);
    let mut block: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: Valid token; `block` receives a system-allocated UTF-16 environment block.
    unsafe { CreateEnvironmentBlock(&raw mut block, Some(token_guard.0), false) }?;
    let mut out = std::collections::BTreeMap::new();
    let mut p = block.cast::<u16>();
    // SAFETY: The block is a sequence of NUL-terminated UTF-16 strings ended by an empty string.
    unsafe {
        loop {
            let mut len = 0_usize;
            while *p.add(len) != 0 {
                len += 1;
            }
            if len == 0 {
                break;
            }
            let entry = std::slice::from_raw_parts(p, len);
            if entry.first() != Some(&u16::from(b'='))
                && let Some(eq) = entry.iter().position(|&c| c == u16::from(b'='))
            {
                out.insert(
                    OsString::from_wide(&entry[..eq]),
                    OsString::from_wide(&entry[eq + 1..]),
                );
            }
            p = p.add(len + 1);
        }
        let _ = DestroyEnvironmentBlock(block);
    }
    drop(token_guard);
    Ok(out)
}
