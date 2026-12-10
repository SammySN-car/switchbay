//! Console host selection: bundled `OpenConsole` (`conpty.dll` + `OpenConsole.exe`) with inbox
//! fallback (`04 §1`, `§1.2` steps 2–3; self-checks `SC-H01` and `SC-H02` of doc 16 §2).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use sb_ipc::payload::{PayloadManifest, verify_payload_dir};
use windows::Win32::Foundation::{HANDLE, S_OK};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{HRESULT, PCSTR, PCWSTR};

/// Pinned `NuGet` package version of Microsoft.Windows.Console.ConPTY (`04 §1`, `13 §3`).
pub const OPENCONSOLE_VERSION: &str = "1.25.261109001";
/// `PSEUDOCONSOLE_RESIZE_QUIRK`.
pub const PSEUDOCONSOLE_RESIZE_QUIRK: u32 = 0x2;
/// `PSEUDOCONSOLE_PASSTHROUGH_MODE` (`OpenConsole` host only; a no-op inbox).
pub const PSEUDOCONSOLE_PASSTHROUGH_MODE: u32 = 0x8;
/// Bundled host DLL file name.
pub const CONPTY_DLL: &str = "conpty.dll";
/// Bundled host executable file name (must sit next to `conpty.dll`).
pub const OPENCONSOLE_EXE: &str = "OpenConsole.exe";

/// `SC-H01` capability-table text when the bundled host passes (doc 16 §2; `<version>` filled).
#[must_use]
pub fn sc_h01_pass_text(version: &str) -> String {
    format!("Console host: OpenConsole {version} (bundled, passthrough)")
}

/// `SC-H01` capability-table text on fallback (doc 16 §2, verbatim).
pub const SC_H01_FALLBACK_TEXT: &str =
    "Console host: Windows inbox conhost (fallback): structured OSC 7501 replies unavailable";

/// `SC-H02` capability-table text when passthrough was accepted (doc 16 §2, verbatim).
pub const SC_H02_PASS_TEXT: &str = "Passthrough mode: on";

/// `SC-H02` capability-table text when the host rejected passthrough (`<host>` filled).
#[must_use]
pub fn sc_h02_fallback_text(host: &str) -> String {
    format!("Passthrough mode: rejected by host; using {host} without passthrough")
}

/// `CreatePseudoConsole` signature.
pub type CreatePseudoConsoleFn =
    unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
/// `ResizePseudoConsole` signature.
pub type ResizePseudoConsoleFn = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
/// `ClosePseudoConsole` signature.
pub type ClosePseudoConsoleFn = unsafe extern "system" fn(HPCON);

/// Exported pseudoconsole entry points of a loaded host DLL.
#[derive(Clone, Copy)]
pub struct HostExports {
    create: CreatePseudoConsoleFn,
    resize: ResizePseudoConsoleFn,
    close: ClosePseudoConsoleFn,
}

impl HostExports {
    /// Builds an export table from raw function pointers.
    ///
    /// # Safety
    /// Each pointer must have the exact Win32 signature of `CreatePseudoConsole`,
    /// `ResizePseudoConsole` and `ClosePseudoConsole` and stay valid for the process lifetime.
    #[must_use]
    pub unsafe fn from_raw(
        create: CreatePseudoConsoleFn,
        resize: ResizePseudoConsoleFn,
        close: ClosePseudoConsoleFn,
    ) -> Self {
        Self {
            create,
            resize,
            close,
        }
    }
}

/// Why `SC-H01` fell back to the inbox host (logged as `conpty_host_fallback{reason}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostFallbackReason {
    /// `conpty.dll` or `OpenConsole.exe` is not in the bin dir.
    MissingFile(String),
    /// `payload-manifest.json` is missing, unreadable or lacks an entry for a host file.
    Manifest(String),
    /// A host file's SHA-256 does not match `payload-manifest.json`.
    HashMismatch(String),
    /// `LoadLibraryExW` failed.
    LoadFailed(String),
    /// `GetProcAddress` returned null for a required export.
    MissingExport(&'static str),
}

impl std::fmt::Display for HostFallbackReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingFile(name) => write!(f, "missing_file:{name}"),
            Self::Manifest(detail) => write!(f, "manifest:{detail}"),
            Self::HashMismatch(name) => write!(f, "hash_mismatch:{name}"),
            Self::LoadFailed(detail) => write!(f, "load_failed:{detail}"),
            Self::MissingExport(name) => write!(f, "missing_export:{name}"),
        }
    }
}

/// Pseudoconsole implementation chosen by `SC-H01`.
#[derive(Clone, Copy)]
enum HostApi {
    Inbox,
    OpenConsole(HostExports),
}

/// Result of the once-per-daemon `SC-H01` host selection.
pub struct HostSelection {
    api: HostApi,
    bin_dir: PathBuf,
    fallback_reason: Option<HostFallbackReason>,
    /// `SC-H02`: set once the `OpenConsole` host rejected `PASSTHROUGH_MODE` (cached for the version).
    passthrough_rejected: AtomicBool,
}

impl std::fmt::Debug for HostSelection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostSelection")
            .field("openconsole", &self.is_openconsole())
            .field("bin_dir", &self.bin_dir)
            .field("fallback_reason", &self.fallback_reason)
            .field("passthrough_rejected", &self.passthrough_rejected())
            .finish_non_exhaustive()
    }
}

impl HostSelection {
    /// Inbox-only selection (no bundled host considered).
    #[must_use]
    pub fn inbox(reason: Option<HostFallbackReason>) -> Self {
        Self {
            api: HostApi::Inbox,
            bin_dir: PathBuf::new(),
            fallback_reason: reason,
            passthrough_rejected: AtomicBool::new(false),
        }
    }

    /// Selection that uses `exports` as the `OpenConsole` host (tests may inject a wrapper).
    #[must_use]
    pub fn openconsole(exports: HostExports, bin_dir: PathBuf) -> Self {
        Self {
            api: HostApi::OpenConsole(exports),
            bin_dir,
            fallback_reason: None,
            passthrough_rejected: AtomicBool::new(false),
        }
    }

    /// True when the bundled `OpenConsole` host passed `SC-H01`.
    #[must_use]
    pub fn is_openconsole(&self) -> bool {
        matches!(self.api, HostApi::OpenConsole(_))
    }

    /// The reason `SC-H01` fell back to inbox, if it did.
    #[must_use]
    pub fn fallback_reason(&self) -> Option<&HostFallbackReason> {
        self.fallback_reason.as_ref()
    }

    /// The bin dir that was probed.
    #[must_use]
    pub fn bin_dir(&self) -> &Path {
        &self.bin_dir
    }

    /// True once `SC-H02` saw the `OpenConsole` host reject `PSEUDOCONSOLE_PASSTHROUGH_MODE`.
    #[must_use]
    pub fn passthrough_rejected(&self) -> bool {
        self.passthrough_rejected.load(Ordering::SeqCst)
    }

    /// `SC-H01` capability-table text (doc 16 §2).
    #[must_use]
    pub fn capability_text(&self) -> String {
        if self.is_openconsole() {
            sc_h01_pass_text(OPENCONSOLE_VERSION)
        } else {
            SC_H01_FALLBACK_TEXT.to_string()
        }
    }

    /// `SC-H02` capability-table text, or `None` on the inbox host (no passthrough attempted).
    #[must_use]
    pub fn passthrough_text(&self) -> Option<String> {
        if !self.is_openconsole() {
            return None;
        }
        if self.passthrough_rejected() {
            Some(sc_h02_fallback_text(&format!(
                "OpenConsole {OPENCONSOLE_VERSION}"
            )))
        } else {
            Some(SC_H02_PASS_TEXT.to_string())
        }
    }
}

/// A live pseudoconsole together with the host functions that created it.
#[derive(Clone, Copy)]
pub(crate) struct HostPc {
    pub(crate) hpc: HPCON,
    api: HostApi,
}

// SAFETY: `HPCON` is an opaque handle usable from any thread; the function pointers are plain code addresses.
unsafe impl Send for HostPc {}
// SAFETY: see `Send`; `ResizePseudoConsole` and `ClosePseudoConsole` are thread-safe Win32 entry points.
unsafe impl Sync for HostPc {}

impl HostPc {
    pub(crate) fn resize(self, size: COORD) -> windows::core::Result<()> {
        match self.api {
            // SAFETY: `self.hpc` is a live pseudoconsole created by kernel32.
            HostApi::Inbox => unsafe { ResizePseudoConsole(self.hpc, size) },
            HostApi::OpenConsole(ex) => {
                // SAFETY: `self.hpc` is a live pseudoconsole created by the same DLL.
                let hr = unsafe { (ex.resize)(self.hpc, size) };
                hr.ok()
            }
        }
    }

    pub(crate) fn close(self) {
        match self.api {
            // SAFETY: Called once for a live kernel32 pseudoconsole.
            HostApi::Inbox => unsafe { ClosePseudoConsole(self.hpc) },
            // SAFETY: Called once for a live pseudoconsole of the same DLL.
            HostApi::OpenConsole(ex) => unsafe { (ex.close)(self.hpc) },
        }
    }
}

/// Outcome of creating a pseudoconsole through [`create_pseudoconsole`] (`04 §1.2` step 3, `SC-H02`).
pub(crate) struct CreatedPc {
    pub(crate) pc: HostPc,
    pub(crate) host: crate::ConsoleHost,
}

/// `04 §1.2` step 3 with the `SC-H02` fallback chain:
/// `OpenConsole` `0x2|0x8` → `OpenConsole` `0x2` (cache `passthrough=false`) → inbox `0x2`.
pub(crate) fn create_pseudoconsole(
    sel: &HostSelection,
    size: COORD,
    input: HANDLE,
    output: HANDLE,
) -> windows::core::Result<CreatedPc> {
    if let HostApi::OpenConsole(ex) = sel.api {
        if !sel.passthrough_rejected() {
            match dll_create(
                ex,
                size,
                input,
                output,
                PSEUDOCONSOLE_RESIZE_QUIRK | PSEUDOCONSOLE_PASSTHROUGH_MODE,
            ) {
                Ok(hpc) => {
                    return Ok(CreatedPc {
                        pc: HostPc { hpc, api: sel.api },
                        host: crate::ConsoleHost::OpenConsole {
                            version: OPENCONSOLE_VERSION.to_string(),
                            passthrough: true,
                        },
                    });
                }
                Err(err) => {
                    sel.passthrough_rejected.store(true, Ordering::SeqCst);
                    tracing::warn!(
                        check = "SC-H02",
                        event = "conpty_passthrough_rejected",
                        hresult = err.code().0,
                        "OpenConsole rejected PSEUDOCONSOLE_PASSTHROUGH_MODE; retrying with RESIZE_QUIRK only"
                    );
                }
            }
        }
        match dll_create(ex, size, input, output, PSEUDOCONSOLE_RESIZE_QUIRK) {
            Ok(hpc) => {
                return Ok(CreatedPc {
                    pc: HostPc { hpc, api: sel.api },
                    host: crate::ConsoleHost::OpenConsole {
                        version: OPENCONSOLE_VERSION.to_string(),
                        passthrough: false,
                    },
                });
            }
            Err(err) => {
                tracing::warn!(
                    check = "SC-H02",
                    event = "conpty_host_fallback",
                    reason = "create_failed",
                    hresult = err.code().0,
                    "OpenConsole CreatePseudoConsole failed; spawning on the inbox host"
                );
            }
        }
    }
    // SAFETY: `input`/`output` are valid pipe handles owned by the caller.
    let hpc = unsafe { CreatePseudoConsole(size, input, output, PSEUDOCONSOLE_RESIZE_QUIRK) }?;
    Ok(CreatedPc {
        pc: HostPc {
            hpc,
            api: HostApi::Inbox,
        },
        host: crate::ConsoleHost::Inbox,
    })
}

fn dll_create(
    ex: HostExports,
    size: COORD,
    input: HANDLE,
    output: HANDLE,
    flags: u32,
) -> windows::core::Result<HPCON> {
    let mut hpc = HPCON::default();
    // SAFETY: Valid pipe handles and an out pointer to a stack `HPCON`.
    let hr = unsafe { (ex.create)(size, input, output, flags, &raw mut hpc) };
    if hr == S_OK {
        Ok(hpc)
    } else {
        Err(windows::core::Error::from_hresult(hr))
    }
}

/// `SC-H01`: probes `<bin_dir>\conpty.dll` + `<bin_dir>\OpenConsole.exe` against
/// `<bin_dir>\payload-manifest.json`, then loads the DLL by exact path with
/// `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`. Any failure selects the
/// inbox host and logs `conpty_host_fallback{reason}`. Never fails.
#[must_use]
pub fn select_host(bin_dir: &Path) -> HostSelection {
    match try_load_openconsole(bin_dir) {
        Ok(exports) => {
            tracing::info!(
                check = "SC-H01",
                event = "conpty_host_selected",
                host = "openconsole",
                version = OPENCONSOLE_VERSION
            );
            HostSelection::openconsole(exports, bin_dir.to_path_buf())
        }
        Err(reason) => {
            tracing::warn!(
                check = "SC-H01",
                event = "conpty_host_fallback",
                reason = %reason,
                "using the inbox console host"
            );
            let mut sel = HostSelection::inbox(Some(reason));
            sel.bin_dir = bin_dir.to_path_buf();
            sel
        }
    }
}

fn try_load_openconsole(bin_dir: &Path) -> Result<HostExports, HostFallbackReason> {
    for name in [CONPTY_DLL, OPENCONSOLE_EXE] {
        if !bin_dir.join(name).is_file() {
            return Err(HostFallbackReason::MissingFile(name.to_string()));
        }
    }
    let manifest = PayloadManifest::read_from_dir(bin_dir)
        .map_err(|e| HostFallbackReason::Manifest(e.to_string()))?;
    let mut host_only = PayloadManifest {
        version: manifest.version.clone(),
        files: std::collections::BTreeMap::new(),
    };
    for name in [CONPTY_DLL, OPENCONSOLE_EXE] {
        let Some(sha) = manifest.files.get(name) else {
            return Err(HostFallbackReason::Manifest(format!("no entry for {name}")));
        };
        host_only.files.insert(name.to_string(), sha.clone());
    }
    verify_payload_dir(bin_dir, &host_only).map_err(|e| match e {
        sb_ipc::payload::PayloadError::Tampered { file, .. } => {
            HostFallbackReason::HashMismatch(file)
        }
        sb_ipc::payload::PayloadError::MissingFile { file, .. } => {
            HostFallbackReason::MissingFile(file)
        }
        other => HostFallbackReason::Manifest(other.to_string()),
    })?;

    let dll_path = bin_dir.join(CONPTY_DLL);
    let wide: Vec<u16> = dll_path.as_os_str().encode_wide_null();
    // SAFETY: `wide` is a NUL-terminated absolute path; the flags restrict dependency search to
    // the DLL's own directory and System32 (no current-dir or PATH planting).
    let module = unsafe {
        LoadLibraryExW(
            PCWSTR(wide.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }
    .map_err(|e| HostFallbackReason::LoadFailed(e.to_string()))?;

    let lookup = |name: &'static str, sym: PCSTR| {
        // SAFETY: `module` is a loaded DLL; `sym` is a NUL-terminated ASCII literal.
        unsafe { GetProcAddress(module, sym) }.ok_or(HostFallbackReason::MissingExport(name))
    };
    let p_create = lookup(
        "CreatePseudoConsole",
        windows::core::s!("CreatePseudoConsole"),
    )?;
    let p_resize = lookup(
        "ResizePseudoConsole",
        windows::core::s!("ResizePseudoConsole"),
    )?;
    let p_close = lookup(
        "ClosePseudoConsole",
        windows::core::s!("ClosePseudoConsole"),
    )?;

    // SAFETY: conpty.dll exports `CreatePseudoConsole`, `ResizePseudoConsole` and
    // `ClosePseudoConsole` with the Win32 signatures (conpty.h of the pinned package). The module
    // is never freed, so the pointers stay valid for the process lifetime.
    unsafe {
        Ok(HostExports::from_raw(
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CreatePseudoConsoleFn>(
                p_create,
            ),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, ResizePseudoConsoleFn>(
                p_resize,
            ),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, ClosePseudoConsoleFn>(
                p_close,
            ),
        ))
    }
}

trait EncodeWideNull {
    fn encode_wide_null(&self) -> Vec<u16>;
}

impl EncodeWideNull for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

/// Daemon-wide host selection: `SC-H01` runs once against the directory of the running executable
/// (`<data>\bin\<version>\`, next to `switchbayd.exe`).
pub fn default_host() -> &'static HostSelection {
    static HOST: OnceLock<HostSelection> = OnceLock::new();
    HOST.get_or_init(|| {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        match dir {
            Some(d) => select_host(&d),
            None => HostSelection::inbox(Some(HostFallbackReason::MissingFile(
                "current_exe".to_string(),
            ))),
        }
    })
}
