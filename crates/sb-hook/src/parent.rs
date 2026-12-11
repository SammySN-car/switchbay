//! Discover the Windows shell and argv prefix used to invoke a Claude statusline.

use std::ffi::{OsString, c_void};
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::io::{AsRawHandle as _, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr;

use super::{job::own_handle, json::quote};

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    image: [u16; 260],
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
    fn Process32FirstW(snapshot: RawHandle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: RawHandle, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn QueryFullProcessImageNameW(
        process: RawHandle,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn LocalFree(handle: RawHandle) -> RawHandle;
    fn lstrlenW(text: *const u16) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process: RawHandle,
        class: u32,
        buffer: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn CommandLineToArgvW(command: *const u16, count: *mut i32) -> *mut *const u16;
}

pub(super) struct Shell {
    pub(super) image: PathBuf,
    pub(super) prefix: Vec<OsString>,
}

impl Shell {
    pub(super) fn record(&self, root: &Path, version: Option<&str>) {
        let mut record = String::from("{\"claudeVersion\":");
        quote(version.unwrap_or("unknown"), &mut record);
        record.push_str(",\"image\":");
        quote(&self.image.to_string_lossy(), &mut record);
        record.push_str(",\"prefix\":[");
        for (index, arg) in self.prefix.iter().enumerate() {
            if index != 0 {
                record.push(',');
            }
            quote(&arg.to_string_lossy(), &mut record);
        }
        record.push_str("]}");
        let cache = root.join("cache");
        if std::fs::create_dir_all(&cache).is_ok() {
            let _ = std::fs::write(cache.join("claude-statusline-shell.json"), record);
        }
    }
}

pub(super) fn shell() -> Option<Shell> {
    let pid = parent_id()?;
    // SAFETY: limited-query access to the parent is enough for image and command-line inspection.
    let process = own_handle(unsafe { OpenProcess(0x1000, 0, pid) })?;
    let mut image = vec![0u16; 32_768];
    let mut size = u32::try_from(image.len()).ok()?;
    // SAFETY: image is a writable UTF-16 buffer with size elements; the process remains open.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            0,
            image.as_mut_ptr(),
            &raw mut size,
        )
    };
    if ok == 0 {
        return None;
    }
    let image = PathBuf::from(OsString::from_wide(image.get(..size as usize)?));
    let name = image.file_name()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        name.as_str(),
        "bash.exe" | "sh.exe" | "pwsh.exe" | "powershell.exe"
    ) {
        return None;
    }
    let command = split_command_line(&command_line(process.as_raw_handle())?)?;
    let args = command.get(1..)?;
    let end = args.iter().position(|arg| {
        arg.to_string_lossy()
            .to_ascii_lowercase()
            .contains("switchbay-hook")
    })?;
    let prefix = args.get(..end)?.to_vec();
    if !prefix.last().is_some_and(|arg| {
        matches!(
            arg.to_string_lossy().to_ascii_lowercase().as_str(),
            "-c" | "-command"
        )
    }) {
        return None;
    }
    Some(Shell { image, prefix })
}

fn parent_id() -> Option<u32> {
    // SAFETY: 0x2 requests a system process snapshot; no input pointers are used.
    let snapshot = own_handle(unsafe { CreateToolhelp32Snapshot(0x2, 0) })?;
    // SAFETY: PROCESSENTRY32W can be zero-initialized before setting its required size.
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    let size = u32::try_from(size_of::<ProcessEntry>()).ok()?;
    entry.size = size;
    // SAFETY: entry is sized for PROCESSENTRY32W and the snapshot is open.
    let mut found = unsafe { Process32FirstW(snapshot.as_raw_handle(), &raw mut entry) };
    let current = std::process::id();
    while found != 0 {
        if entry.id == current {
            return Some(entry.parent);
        }
        entry.size = size;
        // SAFETY: entry remains writable and the snapshot remains open.
        found = unsafe { Process32NextW(snapshot.as_raw_handle(), &raw mut entry) };
    }
    None
}

fn command_line(process: RawHandle) -> Option<Vec<u16>> {
    // ProcessCommandLineInformation returns UNICODE_STRING followed by its UTF-16 storage.
    let mut storage = vec![0usize; 8192];
    let base = storage.as_mut_ptr();
    let size = storage.len() * size_of::<usize>();
    // SAFETY: storage is aligned and writable for size bytes, and process is open.
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            60,
            base.cast(),
            u32::try_from(size).ok()?,
            ptr::null_mut(),
        )
    };
    if status < 0 {
        return None;
    }
    // SAFETY: a successful query initialized the aligned UNICODE_STRING at the buffer start.
    let data = unsafe { &*base.cast::<UnicodeString>() };
    let offset = data.buffer.addr().checked_sub(base.addr())?;
    let length = usize::from(data.length);
    if offset % 2 != 0 || length % 2 != 0 || offset.checked_add(length)? > size {
        return None;
    }
    // SAFETY: the validated offset and length cover UTF-16 words entirely inside storage.
    let words =
        unsafe { std::slice::from_raw_parts(base.cast::<u16>().add(offset / 2), length / 2) };
    let mut command = words.to_vec();
    command.push(0);
    Some(command)
}

fn split_command_line(command: &[u16]) -> Option<Vec<OsString>> {
    let mut count = 0;
    // SAFETY: command_line supplies a NUL-terminated UTF-16 string; count is writable.
    let argv = unsafe { CommandLineToArgvW(command.as_ptr(), &raw mut count) };
    if argv.is_null() {
        return None;
    }
    let result = usize::try_from(count).ok().map(|count| {
        // SAFETY: argv points to count pointers until LocalFree, each a NUL-terminated string.
        unsafe { std::slice::from_raw_parts(argv, count) }
            .iter()
            .map(|&arg| {
                // SAFETY: CommandLineToArgvW supplies a valid terminated string for each argument.
                let len = unsafe { lstrlenW(arg) };
                // SAFETY: lstrlenW measured the initialized UTF-16 units starting at arg.
                OsString::from_wide(unsafe {
                    std::slice::from_raw_parts(arg, len.unsigned_abs() as usize)
                })
            })
            .collect()
    });
    // SAFETY: CommandLineToArgvW allocated this buffer with LocalAlloc and it is no longer borrowed.
    let _ = unsafe { LocalFree(argv.cast()) };
    result
}
