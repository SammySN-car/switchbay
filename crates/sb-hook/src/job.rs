//! Windows Job Object ownership for statusline and title chains.

use std::ffi::{OsStr, c_void};
use std::io::{Read, Write};
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
const THREAD_SUSPEND_RESUME: u32 = 0x0002;

#[repr(C)]
#[derive(Default)]
struct BasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimitInformation {
    basic_limit_information: BasicLimitInformation,
    io_info: [u64; 6],
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    owner: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(job: RawHandle, class: u32, info: *const c_void, length: u32)
    -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
    fn Thread32First(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> RawHandle;
    fn ResumeThread(thread: RawHandle) -> u32;
}

pub(super) fn own_handle(raw: RawHandle) -> Option<OwnedHandle> {
    if raw.is_null() || raw.addr() == usize::MAX {
        return None;
    }
    // SAFETY: all callers transfer a newly opened Win32 handle after checking both failure sentinels.
    Some(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn kill_on_close_job() -> Option<OwnedHandle> {
    // SAFETY: null attributes and name create a private, non-inheritable job.
    let job = own_handle(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
    let limits = ExtendedLimitInformation {
        basic_limit_information: BasicLimitInformation {
            limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            ..BasicLimitInformation::default()
        },
        ..ExtendedLimitInformation::default()
    };
    let length = u32::try_from(size_of::<ExtendedLimitInformation>()).ok()?;
    // SAFETY: the job is valid and limits has the exact layout and size for information class 9.
    let configured = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            ptr::from_ref(&limits).cast(),
            length,
        )
    };
    (configured != 0).then_some(job)
}

fn resume_start_thread(pid: u32) -> Option<()> {
    // SAFETY: a system thread snapshot takes flags and an ignored process ID.
    let snapshot = own_handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
    let size = u32::try_from(size_of::<ThreadEntry>()).ok()?;
    let mut entry = ThreadEntry {
        size,
        ..ThreadEntry::default()
    };
    // SAFETY: snapshot is open and entry points at a correctly sized writable THREADENTRY32.
    let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &raw mut entry) };
    while found != 0 {
        if entry.owner == pid {
            // SAFETY: OpenThread opens the ID reported by Toolhelp; the suspended child is still owned.
            let thread = own_handle(unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.thread) })?;
            // SAFETY: thread is open with suspend/resume access and assigned to the job via its process.
            return (unsafe { ResumeThread(thread.as_raw_handle()) } == 1).then_some(());
        }
        entry.size = size;
        // SAFETY: the snapshot and entry remain valid, and the size is reset before advancing.
        found = unsafe { Thread32Next(snapshot.as_raw_handle(), &raw mut entry) };
    }
    None
}

fn capture(command: &mut Command, input: &[u8]) -> Option<Vec<u8>> {
    let job = kill_on_close_job()?;
    let mut child = command
        .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // SAFETY: job and process handles remain open. The child's start thread is still suspended.
    let assigned = unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) };
    if assigned == 0 || resume_start_thread(child.id()).is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    thread::scope(|scope| {
        let write_input = scope.spawn(move || {
            let mut stdin = stdin;
            let _ = stdin.write_all(input);
        });
        let read_output = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
            Some(bytes)
        });
        let exited = loop {
            match child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                _ => break false,
            }
        };
        drop(job);
        let _ = child.wait();
        let _ = write_input.join();
        let output = read_output.join().ok().flatten();
        if exited { output } else { None }
    })
}

pub(super) fn title(command: &str, input: &[u8]) -> Option<Vec<u8>> {
    let shell = std::env::var_os("SystemRoot")
        .map(|root| Path::new(&root).join("System32").join("cmd.exe"))?;
    capture(
        Command::new(shell).args(["/d", "/c"]).raw_arg(command),
        input,
    )
}

pub(super) fn statusline(
    command: &str,
    fallback: Option<&str>,
    cwd: Option<&str>,
    root: &Path,
    version: Option<&str>,
    input: &[u8],
) -> Option<Vec<u8>> {
    let mut chain = if let Some(shell) = super::parent::shell() {
        shell.record(root, version);
        let mut chain = Command::new(shell.image);
        chain.args(shell.prefix);
        chain
    } else {
        let shell = fallback?;
        let name = Path::new(shell).file_name().and_then(OsStr::to_str)?;
        let mut chain = Command::new(shell);
        if matches!(name.to_ascii_lowercase().as_str(), "bash.exe" | "sh.exe") {
            chain.arg("-c");
        } else {
            chain.args(["-NoProfile", "-NonInteractive", "-Command"]);
        }
        chain
    };
    chain.arg(command);
    if let Some(cwd) = cwd {
        chain.current_dir(cwd);
    }
    capture(&mut chain, input)
}
