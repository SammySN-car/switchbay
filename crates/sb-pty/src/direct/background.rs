//! No-window child processes started inside an existing session server job.

use std::fs::{File, OpenOptions};
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};

use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, PROC_THREAD_ATTRIBUTE_HANDLE_LIST};

use super::{
    CREATE_UNICODE_ENVIRONMENT, CreatePipe, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT, HANDLE,
    InitializeProcThreadAttributeList, JobHandle, LPPROC_THREAD_ATTRIBUTE_LIST, OwnedHandle,
    PCWSTR, PROCESS_INFORMATION, PWSTR, PtyError, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    SpawnRequest, UpdateProcThreadAttribute, build_unicode_env_block, create_job_and_port,
    launch_err, to_wide_null,
};

const JOB_LIST: usize = 0x0002_000d;

/// A child process in a server job, optionally exposing stdin/stdout to a proxy.
pub struct BackgroundChild {
    pub process: OwnedHandle,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
}

impl JobHandle {
    /// Creates a kill-on-close server job without a pseudoconsole.
    ///
    /// # Errors
    /// Returns a Win32 error if the job cannot be created.
    pub fn background() -> Result<Self, PtyError> {
        create_job_and_port()
    }

    /// Starts a no-window process in this job. Only the listed standard handles are inherited.
    ///
    /// # Errors
    /// Returns a Win32 error if creation or handle setup fails.
    pub fn spawn_background(
        &self,
        req: &SpawnRequest,
        proxy: bool,
    ) -> Result<BackgroundChild, PtyError> {
        let null = OpenOptions::new()
            .read(true)
            .write(true)
            .open("NUL")
            .map_err(|e| PtyError::Message {
                step: "open_null_device",
                detail: e.to_string(),
            })?;
        let null_handle = HANDLE(null.as_raw_handle());
        let mut stdin = None;
        let mut stdout = None;
        let mut proxy_in = None;
        let mut proxy_out = None;
        if proxy {
            let (reader, writer) = pipe()?;
            proxy_in = Some(reader);
            stdin = Some(as_file(writer));
            let (reader, writer) = pipe()?;
            stdout = Some(as_file(reader));
            proxy_out = Some(writer);
        }
        let in_handle = proxy_in.as_ref().map_or(null_handle, |handle| handle.0);
        let out_handle = proxy_out.as_ref().map_or(null_handle, |handle| handle.0);
        let mut inherited = vec![null_handle];
        if proxy {
            inherited.extend([in_handle, out_handle]);
        }
        for handle in &inherited {
            // SAFETY: Each handle is owned locally and stays alive until CreateProcessW returns.
            unsafe { SetHandleInformation(*handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
                .map_err(|e| launch_err("proxy_pipe_inherit", e))?;
        }
        let process =
            self.spawn_with_handles(req, in_handle, out_handle, null_handle, &inherited)?;
        Ok(BackgroundChild {
            process,
            stdin,
            stdout,
        })
    }

    fn spawn_with_handles(
        &self,
        req: &SpawnRequest,
        input: HANDLE,
        output: HANDLE,
        error: HANDLE,
        inherited: &[HANDLE],
    ) -> Result<OwnedHandle, PtyError> {
        let mut bytes = 0;
        // SAFETY: The null attribute list requests the required allocation size.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 2, Some(0), &raw mut bytes) };
        let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let ptr = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
        // SAFETY: The buffer has at least the requested size and pointer alignment.
        unsafe { InitializeProcThreadAttributeList(Some(ptr), 2, Some(0), &raw mut bytes) }
            .map_err(|e| launch_err("server_attributes", e))?;
        // This buffer uses pointer-aligned storage, unlike the ConPTY-only attribute guard.
        struct Guard(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for Guard {
            fn drop(&mut self) {
                // SAFETY: The list is initialized and outlives this guard.
                unsafe { super::DeleteProcThreadAttributeList(self.0) };
            }
        }
        let _guard = Guard(ptr);
        let job = [self.job.0];
        // SAFETY: Both attribute arrays and their handles outlive the process creation call.
        unsafe {
            UpdateProcThreadAttribute(
                ptr,
                0,
                JOB_LIST,
                Some(job.as_ptr().cast()),
                size_of_val(&job),
                None,
                None,
            )
            .map_err(|e| launch_err("server_job_list", e))?;
            UpdateProcThreadAttribute(
                ptr,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(inherited.as_ptr().cast()),
                size_of_val(inherited),
                None,
                None,
            )
            .map_err(|e| launch_err("proxy_handle_list", e))?;
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(112);
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = input;
        startup.StartupInfo.hStdOutput = output;
        startup.StartupInfo.hStdError = error;
        startup.lpAttributeList = ptr;
        let program = to_wide_null(req.program.as_os_str());
        let mut command = to_wide_null(&req.cmdline);
        let cwd = to_wide_null(req.cwd.as_os_str());
        let env = build_unicode_env_block(&req.env).unwrap_or_else(|| vec![0, 0]);
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: All UTF-16 buffers retain their allocation throughout CreateProcessW, and
        // the job list binds the child to the server's job before its first instruction.
        unsafe {
            CreateProcessW(
                PCWSTR(program.as_ptr()),
                Some(PWSTR(command.as_mut_ptr())),
                None,
                None,
                true,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                Some(env.as_ptr().cast()),
                PCWSTR(cwd.as_ptr()),
                &raw const startup.StartupInfo,
                &raw mut pi,
            )
        }
        .map_err(|e| launch_err("create_server_process", e))?;
        drop(OwnedHandle(pi.hThread));
        Ok(OwnedHandle(pi.hProcess))
    }
}

fn pipe() -> Result<(OwnedHandle, OwnedHandle), PtyError> {
    let mut reader = HANDLE::default();
    let mut writer = HANDLE::default();
    // SAFETY: Outputs are stack storage for two newly owned, non-inheritable handles.
    unsafe { CreatePipe(&raw mut reader, &raw mut writer, None, 0) }
        .map_err(|e| launch_err("proxy_create_pipe", e))?;
    Ok((OwnedHandle(reader), OwnedHandle(writer)))
}

fn as_file(handle: OwnedHandle) -> File {
    let handle = std::mem::ManuallyDrop::new(handle);
    // SAFETY: Transfer the pipe handle's sole ownership to File.
    unsafe { File::from_raw_handle(handle.0.0) }
}
