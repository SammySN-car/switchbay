//! Win32 user SID, SDDL security descriptors, user-only ACL helpers, CSPRNG, and SHA-256.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::Read as _;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use thiserror::Error;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, GetLastError,
    HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SetNamedSecurityInfoW,
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegEnumKeyExW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

#[derive(Debug, Error)]
pub enum SecurityError {
    #[error("Win32 security error: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Win32 error code {0} in {1}")]
    Win32Code(u32, &'static str),
    #[error("CSPRNG failed with NTSTATUS {0:#x}")]
    Rng(i32),
    #[error("daemon single-instance mutex already held")]
    AlreadyRunning,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was returned by `OpenProcessToken` and is closed once on drop.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct LocalAllocGuard(*mut core::ffi::c_void);

impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by a Win32 API documented to require `LocalFree`.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0))) };
        }
    }
}

/// Returns the current process user's string SID (e.g. `S-1-5-21-...`).
///
/// # Errors
/// Returns [`SecurityError`] if querying the process token or converting the SID fails.
pub fn current_user_sid() -> Result<String, SecurityError> {
    let mut token = HANDLE::default();
    // SAFETY: `GetCurrentProcess()` returns a valid pseudo-handle; `token` receives the handle.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
    let token = OwnedHandle(token);

    let mut needed = 0u32;
    // SAFETY: Querying required buffer length with `None` buffer and `0` length.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut needed) };
    let byte_len = usize::try_from(needed).unwrap_or(128);
    let words = byte_len.div_ceil(size_of::<TOKEN_USER>()).max(1);
    let mut buf = vec![TOKEN_USER::default(); words];
    let buf_bytes = u32::try_from(words * size_of::<TOKEN_USER>()).unwrap_or(needed);
    // SAFETY: `buf` is `TOKEN_USER`-aligned and `buf_bytes` bytes long.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            buf_bytes,
            &raw mut needed,
        )
    }?;

    let user_sid: PSID = buf[0].User.Sid;
    let mut sid_pwstr = PWSTR::null();
    // SAFETY: `user_sid` points inside `buf`; `sid_pwstr` is freed via `LocalAllocGuard`.
    unsafe { ConvertSidToStringSidW(user_sid, &raw mut sid_pwstr) }?;
    let _guard = LocalAllocGuard(sid_pwstr.0.cast());
    // SAFETY: `ConvertSidToStringSidW` guarantees a valid NUL-terminated UTF-16 string on success.
    let s = unsafe { sid_pwstr.to_string() }.map_err(|_| SecurityError::Win32Code(87, "utf16"))?;
    Ok(s)
}

/// Builds the directory SDDL string `D:P(A;OICI;FA;;;<sid>)`.
#[must_use]
pub fn user_dir_sddl(sid: &str) -> String {
    format!("D:P(A;OICI;FA;;;{sid})")
}

/// How `sid` appears in an SDDL string that Windows generated.
///
/// Windows prints the local built-in Administrator (RID 500, the account GitHub's hosted
/// runners use) with the alias `LA` instead of its full SID. The ACL is the same; only the
/// text differs, so a comparison with a string built from the SID must use this form.
#[must_use]
pub fn sddl_sid_form(sid: &str) -> String {
    if sid.starts_with("S-1-5-21-") && sid.ends_with("-500") {
        "LA".to_owned()
    } else {
        sid.to_owned()
    }
}

/// Builds the file SDDL string `D:P(A;;FA;;;<sid>)`.
#[must_use]
pub fn user_file_sddl(sid: &str) -> String {
    format!("D:P(A;;FA;;;{sid})")
}

/// Builds the named-pipe SDDL string `D:P(A;;GA;;;<sid>)` (`03 §1`).
#[must_use]
pub fn user_pipe_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

/// Compares two byte slices in constant time.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Queries the DACL SDDL string of a live kernel handle (such as a Windows named pipe).
///
/// # Errors
/// Returns [`SecurityError`] if `GetSecurityInfo` or SDDL conversion fails.
pub fn inspect_handle_dacl_sddl(handle: HANDLE) -> Result<String, SecurityError> {
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `handle` is a valid kernel handle; `sd` is allocated by `GetSecurityInfo` and freed below.
    let err = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            Some(&raw mut sd),
        )
    };
    if err.0 != 0 {
        return Err(SecurityError::Win32Code(err.0, "GetSecurityInfo"));
    }
    let _sd_guard = LocalAllocGuard(sd.0);

    let mut sddl_pwstr = PWSTR::null();
    // SAFETY: `sd` is valid for `_sd_guard`; `sddl_pwstr` is freed via `LocalAllocGuard`.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut sddl_pwstr,
            None,
        )
    }?;
    let _sddl_guard = LocalAllocGuard(sddl_pwstr.0.cast());
    // SAFETY: Guaranteed valid NUL-terminated UTF-16 string on success.
    let s = unsafe { sddl_pwstr.to_string() }.map_err(|_| SecurityError::Win32Code(87, "utf16"))?;
    Ok(s)
}

/// Queries a process token's user SID by handle.
fn process_user_sid(proc_handle: HANDLE) -> Result<String, SecurityError> {
    let mut token = HANDLE::default();
    // SAFETY: `proc_handle` is valid for `OpenProcessToken`.
    unsafe { OpenProcessToken(proc_handle, TOKEN_QUERY, &raw mut token) }?;
    let token = OwnedHandle(token);

    let mut needed = 0_u32;
    // SAFETY: Length query with `None` buffer.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut needed) };
    let byte_len = usize::try_from(needed).unwrap_or(128);
    let words = byte_len.div_ceil(size_of::<TOKEN_USER>()).max(1);
    let mut buf = vec![TOKEN_USER::default(); words];
    let buf_bytes = u32::try_from(words * size_of::<TOKEN_USER>()).unwrap_or(needed);
    // SAFETY: `buf` is aligned and sized for `TOKEN_USER`.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            buf_bytes,
            &raw mut needed,
        )
    }?;
    let user_sid: PSID = buf[0].User.Sid;
    let mut sid_pwstr = PWSTR::null();
    // SAFETY: `user_sid` points inside `buf`.
    unsafe { ConvertSidToStringSidW(user_sid, &raw mut sid_pwstr) }?;
    let _guard = LocalAllocGuard(sid_pwstr.0.cast());
    // SAFETY: Guaranteed valid NUL-terminated UTF-16 string.
    let s = unsafe { sid_pwstr.to_string() }.map_err(|_| SecurityError::Win32Code(87, "utf16"))?;
    Ok(s)
}

/// Anti-squatting identity check on a connected client pipe handle (`03 §1`, `IPC-05`).
///
/// Verifies (a) server image path starts with `expected_bin_dir` (when provided) and
/// (b) server token user SID matches `expected_sid`.
///
/// # Errors
/// Returns [`SecurityError`] if identity lookup or validation fails.
pub fn verify_pipe_server_identity(
    pipe_handle: HANDLE,
    expected_bin_dir: Option<&Path>,
    expected_sid: &str,
) -> Result<u32, SecurityError> {
    verify_pipe_server_exact(pipe_handle, None, expected_bin_dir, None, expected_sid)
}

/// Anti-squatting identity check verifying peer SID, optional exact PID, `expected_bin_dir`,
/// and optional exact server image path (`03 §1`, `U-01`).
///
/// # Errors
/// Returns [`SecurityError`] if identity lookup, SID, PID, or exe path check fails.
pub fn verify_pipe_server_exact(
    pipe_handle: HANDLE,
    expected_pid: Option<u32>,
    expected_bin_dir: Option<&Path>,
    expected_exe: Option<&Path>,
    owner_sid_expected: &str,
) -> Result<u32, SecurityError> {
    let mut server_pid = 0_u32;
    // SAFETY: `pipe_handle` is a connected Win32 named pipe client handle.
    unsafe { GetNamedPipeServerProcessId(pipe_handle, &raw mut server_pid) }?;

    if let Some(pid) = expected_pid
        && server_pid != pid
    {
        return Err(SecurityError::Win32Code(5, "server_pid_mismatch"));
    }

    // SAFETY: Opening server PID with query-limited permission only.
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, server_pid) }?;
    let proc_guard = OwnedHandle(proc_handle);

    let owner_sid = process_user_sid(proc_guard.0)?;
    if !owner_sid.eq_ignore_ascii_case(owner_sid_expected) {
        return Err(SecurityError::Win32Code(5, "server_sid_mismatch"));
    }

    if expected_bin_dir.is_some() || expected_exe.is_some() {
        let mut path_buf = vec![0_u16; 4096];
        let mut path_len = u32::try_from(path_buf.len()).unwrap_or(4096);
        // SAFETY: `path_buf` has `path_len` u16 elements.
        unsafe {
            QueryFullProcessImageNameW(
                proc_guard.0,
                PROCESS_NAME_FORMAT(0),
                PWSTR(path_buf.as_mut_ptr()),
                &raw mut path_len,
            )
        }?;
        let n = usize::try_from(path_len).unwrap_or(0);
        let exe_path = std::path::PathBuf::from(String::from_utf16_lossy(&path_buf[..n]));
        let canon_exe = std::fs::canonicalize(&exe_path)?;
        if let Some(bin_dir) = expected_bin_dir {
            let canon_bin = std::fs::canonicalize(bin_dir)?;
            if !canon_exe.starts_with(&canon_bin) {
                return Err(SecurityError::Win32Code(5, "squatter_outside_bin_dir"));
            }
        }
        if let Some(want_exe) = expected_exe {
            let canon_want = std::fs::canonicalize(want_exe)?;
            if canon_exe != canon_want {
                return Err(SecurityError::Win32Code(5, "server_exe_mismatch"));
            }
        }
    }

    Ok(server_pid)
}

/// Creates `path` (and missing parents) and applies protected user-only DACL `D:P(A;OICI;FA;;;<sid>)`.
///
/// # Errors
/// Returns [`SecurityError`] if directory creation or applying the DACL fails.
pub fn create_dir_user_only(path: &Path) -> Result<(), SecurityError> {
    let sid = current_user_sid()?;
    let sddl = user_dir_sddl(&sid);
    std::fs::create_dir_all(path)?;
    apply_sddl_to_path(path, &sddl)
}

/// Writes `bytes` to `path` and applies protected user-only DACL `D:P(A;;FA;;;<sid>)`.
///
/// # Errors
/// Returns [`SecurityError`] if writing or applying the DACL fails.
pub fn write_file_user_only(path: &Path, bytes: &[u8]) -> Result<(), SecurityError> {
    let sid = current_user_sid()?;
    let sddl = user_file_sddl(&sid);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    std::fs::write(&tmp_path, bytes)?;
    apply_sddl_to_path(&tmp_path, &sddl)?;
    std::fs::rename(&tmp_path, path)?;
    apply_sddl_to_path(path, &sddl)?;
    Ok(())
}

/// Reads the DACL SDDL string for `path` (for verification and tests).
///
/// # Errors
/// Returns [`SecurityError`] if reading or converting the security descriptor fails.
pub fn inspect_dacl_sddl(path: &Path) -> Result<String, SecurityError> {
    let wide = to_wide_null(path.as_os_str());
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `wide` is NUL-terminated; `sd` is allocated by `GetNamedSecurityInfoW` and freed below.
    let err = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(wide.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &raw mut sd,
        )
    };
    if err.0 != 0 {
        return Err(SecurityError::Win32Code(err.0, "GetNamedSecurityInfoW"));
    }
    let _sd_guard = LocalAllocGuard(sd.0);

    let mut sddl_pwstr = PWSTR::null();
    // SAFETY: `sd` is a valid security descriptor; `sddl_pwstr` is freed via `LocalAllocGuard`.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut sddl_pwstr,
            None,
        )
    }?;
    let _sddl_guard = LocalAllocGuard(sddl_pwstr.0.cast());
    // SAFETY: `ConvertSecurityDescriptorToStringSecurityDescriptorW` returns NUL-terminated UTF-16.
    let s = unsafe { sddl_pwstr.to_string() }.map_err(|_| SecurityError::Win32Code(87, "utf16"))?;
    Ok(s)
}

/// Generates `N` cryptographically random bytes via `BCryptGenRandom`.
///
/// # Errors
/// Returns [`SecurityError::Rng`] if `BCryptGenRandom` fails.
pub fn random_token_bytes<const N: usize>() -> Result<[u8; N], SecurityError> {
    let mut buf = [0u8; N];
    // SAFETY: `buf` is a mutable slice of `N` bytes and uses the system-preferred RNG.
    let status = unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 < 0 {
        return Err(SecurityError::Rng(status.0));
    }
    Ok(buf)
}

/// Computes an SDDL-backed `SECURITY_DESCRIPTOR` and applies its protected DACL to `path`.
fn apply_sddl_to_path(path: &Path, sddl: &str) -> Result<(), SecurityError> {
    let sddl_w = to_wide_null(OsStr::new(sddl));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sddl_w` is NUL-terminated; `sd` is freed via `LocalAllocGuard`.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &raw mut sd,
            None,
        )
    }?;
    let _sd_guard = LocalAllocGuard(sd.0);

    let mut dacl_present = BOOL(0);
    let mut dacl: *mut ACL = ptr::null_mut();
    let mut dacl_defaulted = BOOL(0);
    // SAFETY: `sd` is valid for the lifetime of `_sd_guard`.
    unsafe {
        GetSecurityDescriptorDacl(
            sd,
            &raw mut dacl_present,
            &raw mut dacl,
            &raw mut dacl_defaulted,
        )
    }?;

    let path_w = to_wide_null(path.as_os_str());
    let dacl_opt = if dacl_present.as_bool() {
        Some(dacl.cast_const())
    } else {
        None
    };
    // SAFETY: `path_w` is NUL-terminated and `dacl_opt` points inside `sd`.
    let err = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(path_w.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            dacl_opt,
            None,
        )
    };
    if err.0 != 0 {
        return Err(SecurityError::Win32Code(err.0, "SetNamedSecurityInfoW"));
    }
    Ok(())
}

/// Helper for building Win32 `SECURITY_ATTRIBUTES` from an SDDL string for pipes/handles.
pub struct OwnedSecurityAttributes {
    sd: PSECURITY_DESCRIPTOR,
    pub attrs: SECURITY_ATTRIBUTES,
}

impl OwnedSecurityAttributes {
    /// Parses `sddl` into a self-owning `SECURITY_ATTRIBUTES` with `bInheritHandle = FALSE`.
    ///
    /// # Errors
    /// Returns [`SecurityError`] if `ConvertStringSecurityDescriptorToSecurityDescriptorW` fails.
    pub fn from_sddl(sddl: &str) -> Result<Self, SecurityError> {
        let sddl_w = to_wide_null(OsStr::new(sddl));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl_w` is NUL-terminated; `sd` is freed in `Drop`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_w.as_ptr()),
                SDDL_REVISION_1,
                &raw mut sd,
                None,
            )
        }?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(24),
            lpSecurityDescriptor: sd.0,
            bInheritHandle: BOOL(0),
        };
        Ok(Self { sd, attrs })
    }
}

impl Drop for OwnedSecurityAttributes {
    fn drop(&mut self) {
        if !self.sd.0.is_null() {
            // SAFETY: `self.sd.0` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.sd.0))) };
        }
    }
}

fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Guard owning a Win32 named mutex handle (`Local\Switchbay.Daemon.<SID>`).
pub struct DaemonMutex(HANDLE);

impl Drop for DaemonMutex {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was created by `CreateMutexW`.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Acquires the single-instance named mutex `name`, returning [`SecurityError::AlreadyRunning`] if held.
///
/// # Errors
/// Returns [`SecurityError::AlreadyRunning`] when `ERROR_ALREADY_EXISTS` is set, or [`SecurityError::Win32`].
pub fn acquire_daemon_mutex(name: &str) -> Result<DaemonMutex, SecurityError> {
    let wide = to_wide_null(OsStr::new(name));
    // SAFETY: `wide` is NUL-terminated; `CreateMutexW` returns a valid handle on success.
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }?;
    // SAFETY: Reading last-error immediately after `CreateMutexW` on this thread.
    let last_err = unsafe { GetLastError() };
    if last_err == ERROR_ALREADY_EXISTS {
        drop(DaemonMutex(handle));
        return Err(SecurityError::AlreadyRunning);
    }
    Ok(DaemonMutex(handle))
}

/// Returns `true` if the current process runs with an elevated UAC token (`02 §5`, exit code 4).
///
/// # Errors
/// Returns [`SecurityError`] if querying `TokenElevation` fails.
pub fn is_current_process_elevated() -> Result<bool, SecurityError> {
    let mut token = HANDLE::default();
    // SAFETY: `GetCurrentProcess()` pseudo-handle is valid.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
    let token = OwnedHandle(token);

    let mut elev = TOKEN_ELEVATION::default();
    let mut needed = 0_u32;
    let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).unwrap_or(4);
    // SAFETY: `elev` is properly aligned and `size` matches `TOKEN_ELEVATION`.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elev).cast()),
            size,
            &raw mut needed,
        )
    }?;
    Ok(elev.TokenIsElevated != 0)
}

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was opened by `RegCreateKeyExW`/`RegOpenKeyExW`.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }
}

/// Sets or removes a `REG_SZ` value under `HKEY_CURRENT_USER\<subkey>` (`02 §5.1`).
///
/// # Errors
/// Returns [`SecurityError::Win32Code`] if registry operations fail unexpectedly.
pub fn sync_hkcu_run_value(
    subkey: &str,
    value_name: &str,
    command: Option<&str>,
) -> Result<(), SecurityError> {
    let subkey_w = to_wide_null(OsStr::new(subkey));
    let val_w = to_wide_null(OsStr::new(value_name));

    if let Some(cmd) = command {
        let mut hkey = HKEY::default();
        // SAFETY: Output `hkey` receives the opened/created key under `HKEY_CURRENT_USER`.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &raw mut hkey,
                None,
            )
        };
        if status.is_err() {
            return Err(SecurityError::Win32Code(status.0, "RegCreateKeyExW"));
        }
        let key_guard = RegKeyGuard(hkey);
        let cmd_w = to_wide_null(OsStr::new(cmd));
        // SAFETY: `cmd_w` is valid UTF-16 with NUL terminator; converting slice to bytes is aligned-safe for `u8`.
        let bytes = unsafe {
            std::slice::from_raw_parts(cmd_w.as_ptr().cast::<u8>(), cmd_w.len() * size_of::<u16>())
        };
        // SAFETY: `key_guard.0` is opened with `KEY_WRITE`.
        let set_status = unsafe {
            RegSetValueExW(
                key_guard.0,
                PCWSTR(val_w.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
        };
        if set_status.is_err() {
            return Err(SecurityError::Win32Code(set_status.0, "RegSetValueExW"));
        }
        return Ok(());
    }

    let mut hkey = HKEY::default();
    // SAFETY: Opening key under `HKEY_CURRENT_USER` to remove `value_name`.
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &raw mut hkey,
        )
    };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_status.is_err() {
        return Err(SecurityError::Win32Code(open_status.0, "RegOpenKeyExW"));
    }
    let key_guard = RegKeyGuard(hkey);
    // SAFETY: `key_guard.0` has `KEY_SET_VALUE`.
    let del_status = unsafe { RegDeleteValueW(key_guard.0, PCWSTR(val_w.as_ptr())) };
    if del_status.is_err() && del_status != ERROR_FILE_NOT_FOUND {
        return Err(SecurityError::Win32Code(del_status.0, "RegDeleteValueW"));
    }
    Ok(())
}

/// Reads a `REG_SZ` string from `HKEY_CURRENT_USER\<subkey>\<value_name>`, or `None` if absent.
///
/// # Errors
/// Returns [`SecurityError::Win32Code`] if reading fails with an error other than not-found.
pub fn read_hkcu_run_value(
    subkey: &str,
    value_name: &str,
) -> Result<Option<String>, SecurityError> {
    let subkey_w = to_wide_null(OsStr::new(subkey));
    let val_w = to_wide_null(OsStr::new(value_name));
    let mut bytes_len = 0_u32;
    // SAFETY: First query gets required byte size for `REG_SZ` data.
    let probe = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut bytes_len),
        )
    };
    if probe == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if probe.is_err() {
        return Err(SecurityError::Win32Code(probe.0, "RegGetValueW(probe)"));
    }
    let words = usize::try_from(bytes_len).unwrap_or(0).div_ceil(2).max(1);
    let mut buf = vec![0_u16; words];
    // SAFETY: `buf` holds at least `bytes_len` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut bytes_len),
        )
    };
    if status.is_err() {
        return Err(SecurityError::Win32Code(status.0, "RegGetValueW"));
    }
    let str_len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(Some(String::from_utf16_lossy(&buf[..str_len])))
}

/// Names of the keys directly under `HKEY_CURRENT_USER\<subkey>`; empty if it does not exist.
///
/// # Errors
/// Returns [`SecurityError::Win32Code`] on unexpected registry failure.
pub fn hkcu_subkeys(subkey: &str) -> Result<Vec<String>, SecurityError> {
    let subkey_w = to_wide_null(OsStr::new(subkey));
    let mut hkey = HKEY::default();
    // SAFETY: `subkey_w` is NUL-terminated and `hkey` is a valid out-pointer.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            Some(0),
            KEY_READ,
            &raw mut hkey,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(Vec::new());
    }
    if status.is_err() {
        return Err(SecurityError::Win32Code(status.0, "RegOpenKeyExW"));
    }
    let key = RegKeyGuard(hkey);
    let mut names = Vec::new();
    for index in 0.. {
        // A registry key name has at most 255 characters.
        let mut name = [0_u16; 256];
        let mut len = 256_u32;
        // SAFETY: `key.0` is open for reading and `name` has room for `len` UTF-16 units.
        let status = unsafe {
            RegEnumKeyExW(
                key.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &raw mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status.is_err() {
            return Err(SecurityError::Win32Code(status.0, "RegEnumKeyExW"));
        }
        names.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    Ok(names)
}

/// Deletes an empty registry subkey under `HKEY_CURRENT_USER` (intended for test cleanup).
///
/// # Errors
/// Returns [`SecurityError::Win32Code`] on unexpected registry failure.
pub fn delete_hkcu_subkey(subkey: &str) -> Result<(), SecurityError> {
    let subkey_w = to_wide_null(OsStr::new(subkey));
    // SAFETY: `subkey_w` is NUL-terminated.
    let status = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr())) };
    if status.is_err() && status != ERROR_FILE_NOT_FOUND {
        return Err(SecurityError::Win32Code(status.0, "RegDeleteKeyW"));
    }
    Ok(())
}

/// Enumerates `(pid, executable_path)` for active Windows processes (`02 §6`).
///
/// # Errors
/// Returns [`SecurityError`] if `CreateToolhelp32Snapshot` fails.
pub fn running_process_images() -> Result<Vec<(u32, std::path::PathBuf)>, SecurityError> {
    // SAFETY: Process snapshot requires no special privilege and is closed via `OwnedHandle`.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    let snap_guard = OwnedHandle(snap);

    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(568),
        ..PROCESSENTRY32W::default()
    };
    let mut out = Vec::new();
    // SAFETY: `entry.dwSize` initialized; iterating snapshot safely.
    if unsafe { Process32FirstW(snap_guard.0, &raw mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            // SAFETY: Query-limited open ignores system/protected processes gracefully on failure.
            if let Ok(proc_h) =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                let proc_guard = OwnedHandle(proc_h);
                let mut buf = vec![0_u16; 4096];
                let mut len = u32::try_from(buf.len()).unwrap_or(4096);
                // SAFETY: `buf` holds `len` UTF-16 units.
                if unsafe {
                    QueryFullProcessImageNameW(
                        proc_guard.0,
                        PROCESS_NAME_FORMAT(0),
                        PWSTR(buf.as_mut_ptr()),
                        &raw mut len,
                    )
                }
                .is_ok()
                {
                    let n = usize::try_from(len).unwrap_or(0);
                    let path = String::from_utf16_lossy(&buf[..n]);
                    out.push((pid, std::path::PathBuf::from(path)));
                }
            }
            // SAFETY: Advances iterator until `ERROR_NO_MORE_FILES`.
            if unsafe { Process32NextW(snap_guard.0, &raw mut entry) }.is_err() {
                break;
            }
        }
    }
    Ok(out)
}

/// Computes lowercase hex SHA-256 of `data` (FIPS 180-4).
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Computes lowercase hex SHA-256 of a file by streaming chunks.
///
/// # Errors
/// Returns `std::io::Error` if opening or reading `path` fails.
pub fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 65_536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    Ok(out)
}

struct Sha256 {
    state: [u32; 8],
    len_bits: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    const fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            len_bits: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn digest(data: &[u8]) -> [u8; 32] {
        let mut h = Self::new();
        h.update(data);
        h.finalize()
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len_bits = self.len_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&self.len_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (idx, word) in self.state.iter().enumerate() {
            out[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut schedule = [0u32; 64];
        for (idx, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            schedule[idx] = u32::from_be_bytes(*chunk);
        }
        for idx in 16..64 {
            let s0 = schedule[idx - 15].rotate_right(7)
                ^ schedule[idx - 15].rotate_right(18)
                ^ (schedule[idx - 15] >> 3);
            let s1 = schedule[idx - 2].rotate_right(17)
                ^ schedule[idx - 2].rotate_right(19)
                ^ (schedule[idx - 2] >> 10);
            schedule[idx] = schedule[idx - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[idx - 7])
                .wrapping_add(s1);
        }

        let [
            mut v0,
            mut v1,
            mut v2,
            mut v3,
            mut v4,
            mut v5,
            mut v6,
            mut v7,
        ] = self.state;
        for (k_word, w_word) in Self::K.iter().zip(schedule) {
            let s1 = v4.rotate_right(6) ^ v4.rotate_right(11) ^ v4.rotate_right(25);
            let ch = (v4 & v5) ^ ((!v4) & v6);
            let temp1 = v7
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k_word)
                .wrapping_add(w_word);
            let s0 = v0.rotate_right(2) ^ v0.rotate_right(13) ^ v0.rotate_right(22);
            let maj = (v0 & v1) ^ (v0 & v2) ^ (v1 & v2);
            let temp2 = s0.wrapping_add(maj);

            v7 = v6;
            v6 = v5;
            v5 = v4;
            v4 = v3.wrapping_add(temp1);
            v3 = v2;
            v2 = v1;
            v1 = v0;
            v0 = temp1.wrapping_add(temp2);
        }
        for (dst, add) in self.state.iter_mut().zip([v0, v1, v2, v3, v4, v5, v6, v7]) {
            *dst = dst.wrapping_add(add);
        }
    }
}
