//! npm `.cmd` shim recognition and node-direct / exe-direct resolution (`04 §3.3`).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

/// `<System32>\cmd.exe` from `GetSystemDirectoryW` (`04 §3.3` step 3: never `cmd` from `PATH`).
#[must_use]
pub fn system_cmd_exe() -> PathBuf {
    let mut buf = [0_u16; 520];
    // SAFETY: `buf` is a writable UTF-16 buffer of the given length.
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let dir = if n == 0 || n >= buf.len() {
        PathBuf::from(r"C:\Windows\System32")
    } else {
        PathBuf::from(OsString::from_wide(&buf[..n]))
    };
    dir.join("cmd.exe")
}

/// Parsed resolution of an npm `.cmd` shim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedNpmShim {
    /// Recognised Node.js npm shim template (`node.exe <script> <args...>`).
    Node {
        /// Resolved `node.exe` executable path.
        program: PathBuf,
        /// Target `.js`/`.cjs`/`.mjs` entrypoint script.
        script: PathBuf,
    },
    /// Recognised native executable npm shim (`<target.exe> <args...>`).
    Exe {
        /// Resolved native `.exe` path.
        program: PathBuf,
    },
    /// Custom or unrecognised batch shim; fall back to `cmd.exe /s /c`.
    Unknown {
        /// Diagnostic reason for falling back.
        reason: String,
    },
}

/// Finds the first `<name>.exe` on `path_env` (only `.exe`, never `.cmd`/`.js`).
#[must_use]
pub fn find_exe_on_path(name: &str, path_env: &str) -> Option<PathBuf> {
    let target = format!("{name}.exe");
    for raw_dir in path_env.split(';').filter(|s| !s.is_empty()) {
        let cleaned = raw_dir.trim_matches('"');
        let candidate = Path::new(cleaned).join(&target);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Recognises npm cmd-shim templates (`npm 7+` and `npm 6`), matching `spikes/shim-launch/shimlaunch.js`.
#[must_use]
pub fn parse_npm_shim(content: &str, shim_path: &Path, path_env: &str) -> ParsedNpmShim {
    let Some(dir) = shim_path.parent() else {
        return ParsedNpmShim::Unknown {
            reason: "shim has no parent directory".to_string(),
        };
    };

    let lines: Vec<&str> = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    let has_dp0 = lines
        .iter()
        .any(|l| l.eq_ignore_ascii_case("SET dp0=%~dp0"))
        && lines.iter().any(|l| l.eq_ignore_ascii_case(":find_dp0"));
    if !has_dp0 {
        return ParsedNpmShim::Unknown {
            reason: "no :find_dp0 / SET dp0=%~dp0".to_string(),
        };
    }

    let run_lines: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.ends_with("%*"))
        .collect();
    if run_lines.len() != 1 {
        return ParsedNpmShim::Unknown {
            reason: format!(
                "expected exactly one line ending in %*, got {}",
                run_lines.len()
            ),
        };
    }
    let run_line = run_lines[0];

    if let Some(rel_script) = match_node_template(run_line) {
        let has_node_probe = lines.iter().any(|l| {
            let lower = l.to_ascii_lowercase();
            lower.starts_with("if exist \"%dp0%\\node.exe\"")
        });
        if !has_node_probe {
            return ParsedNpmShim::Unknown {
                reason: "interpreter is not node".to_string(),
            };
        }
        let script = normalize_join(dir, rel_script);
        if !script.is_file() {
            return ParsedNpmShim::Unknown {
                reason: format!("script missing {}", script.display()),
            };
        }
        let local_node = dir.join("node.exe");
        let program = if local_node.is_file() {
            Some(local_node)
        } else {
            find_exe_on_path("node", path_env)
        };
        return match program {
            Some(prog) => ParsedNpmShim::Node {
                program: prog,
                script,
            },
            None => ParsedNpmShim::Unknown {
                reason: "node.exe not found".to_string(),
            },
        };
    }

    if let Some(rel_exe) = match_exe_template(run_line) {
        let program = normalize_join(dir, rel_exe);
        return if program.is_file() {
            ParsedNpmShim::Exe { program }
        } else {
            ParsedNpmShim::Unknown {
                reason: format!("exe missing {}", program.display()),
            }
        };
    }

    ParsedNpmShim::Unknown {
        reason: format!("run line not recognised: {run_line}"),
    }
}

fn match_node_template(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    let tail_offset =
        if lower.starts_with("endlocal & goto #_undefined_# 2>nul || title %comspec% & ") {
            "endlocal & goto #_undefined_# 2>nul || title %comspec% & ".len()
        } else {
            0
        };
    let rest = line[tail_offset..].trim_start();
    let rest_lower = rest.to_ascii_lowercase();
    let after_prog = rest_lower
        .strip_prefix("\"%_prog%\"")
        .map(|s| &rest[rest.len() - s.len()..])?
        .trim_start();

    let after_dp0 = after_prog
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("\"%dp0%\\"))
        .map(|_| &after_prog[7..])?;

    let quote_end = after_dp0.find('"')?;
    let rel = &after_dp0[..quote_end];
    let after_quote = after_dp0[quote_end + 1..].trim();
    if after_quote != "%*" {
        return None;
    }
    if rel
        .chars()
        .any(|c| matches!(c, '"' | '%' | '*' | '?' | '<' | '>' | '|'))
    {
        return None;
    }
    if Path::new(rel).extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("js")
            || ext.eq_ignore_ascii_case("cjs")
            || ext.eq_ignore_ascii_case("mjs")
    }) {
        Some(rel)
    } else {
        None
    }
}

fn match_exe_template(line: &str) -> Option<&str> {
    let after_dp0 = line
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("\"%dp0%\\"))
        .map(|_| &line[7..])?;
    let quote_end = after_dp0.find('"')?;
    let rel = &after_dp0[..quote_end];
    let after_quote = after_dp0[quote_end + 1..].trim();
    if after_quote != "%*" {
        return None;
    }
    if rel
        .chars()
        .any(|c| matches!(c, '"' | '%' | '*' | '?' | '<' | '>' | '|'))
    {
        return None;
    }
    if rel.to_ascii_lowercase().ends_with(".exe") {
        Some(rel)
    } else {
        None
    }
}

fn normalize_join(base: &Path, rel: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for part in rel
        .split(['\\', '/'])
        .filter(|p| !p.is_empty() && *p != ".")
    {
        out.push(part);
    }
    out
}

// ---- Launch builder (`04 §3.1`, `§3.3`; task C-05) ----

use crate::quote::{
    MAX_CREATE_PROCESS_CHARS, ShimArgError, cmd_shim_command_line, quote_msvcrt, reject_nul,
    utf16_len,
};

/// Largest shim file read for template recognition (`04 §3.3` step 1).
pub const MAX_SHIM_BYTES: u64 = 64 * 1024;

/// `launcher.npm_shim_mode` (`04 §3.3` step 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpmShimMode {
    /// Recognise npm templates (node-direct / npm exe), else cmd mode.
    Auto,
    /// Always cmd mode.
    Cmd,
}

impl NpmShimMode {
    /// Parses the config value (`auto` | `cmd`); anything else is `Auto`.
    #[must_use]
    pub fn from_config(value: &str) -> Self {
        if value.eq_ignore_ascii_case("cmd") {
            Self::Cmd
        } else {
            Self::Auto
        }
    }
}

/// How the built launch runs the agent (`SessionCapabilities.launchMode`, `SC-H04`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuiltLaunchKind {
    /// A native executable (also the npm *exe* template).
    Direct,
    /// `node.exe <script> …` from a recognised npm *node* template.
    NodeDirect { script: PathBuf },
    /// `cmd.exe /d /v:off /s /c ""<shim>" …"` with validated arguments.
    Cmd,
}

/// Program and complete command line for a `SpawnRequest` (`04 §1.1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltLaunch {
    /// Absolute path of the program actually executed.
    pub program: PathBuf,
    /// Complete command line (program included).
    pub cmdline: String,
    pub kind: BuiltLaunchKind,
}

/// `04 §3.1`: `quote(program) + " " + join(quote(arg))` with MSVCRT rules; NUL rejected
/// (`-32017`); longer than 32,767 UTF-16 units (NUL terminator included) → `-32013`.
///
/// # Errors
/// [`ShimArgError::UnsafeChar`] for NUL, [`ShimArgError::TooLong`] past the limit.
pub fn build_direct_launch(program: &Path, args: &[String]) -> Result<BuiltLaunch, ShimArgError> {
    build_quoted(program, &[], args, BuiltLaunchKind::Direct)
}

fn build_quoted(
    program: &Path,
    leading: &[String],
    args: &[String],
    kind: BuiltLaunchKind,
) -> Result<BuiltLaunch, ShimArgError> {
    let program_str = program.to_string_lossy();
    reject_nul(&program_str)?;
    let mut line = quote_msvcrt(&program_str);
    for arg in leading.iter().chain(args) {
        reject_nul(arg)?;
        line.push(' ');
        line.push_str(&quote_msvcrt(arg));
    }
    let len = utf16_len(&line) + 1;
    if len > MAX_CREATE_PROCESS_CHARS {
        return Err(ShimArgError::TooLong {
            len,
            limit: MAX_CREATE_PROCESS_CHARS,
        });
    }
    Ok(BuiltLaunch {
        program: program.to_path_buf(),
        cmdline: line,
        kind,
    })
}

/// `04 §3.3` step 3: validated cmd mode for `shim` (`-32017` on `"` `%` CR LF NUL, `-32013` past
/// 8,191 characters). The program is `<System32>\cmd.exe` from `GetSystemDirectoryW`.
///
/// # Errors
/// See [`cmd_shim_command_line`].
pub fn build_cmd_launch(shim: &Path, args: &[String]) -> Result<BuiltLaunch, ShimArgError> {
    let line = cmd_shim_command_line(shim, args, false)?;
    Ok(BuiltLaunch {
        program: system_cmd_exe(),
        cmdline: line,
        kind: BuiltLaunchKind::Cmd,
    })
}

/// Reads a shim for template recognition: ≤ 64 KiB, UTF-8, else decoded lossily (the template
/// lines are ASCII; a non-UTF-8 script name then fails the existence check and falls back to
/// cmd mode).
#[must_use]
pub fn read_shim_text(shim: &Path) -> Option<String> {
    let meta = std::fs::metadata(shim).ok()?;
    if meta.len() > MAX_SHIM_BYTES {
        return None;
    }
    let bytes = std::fs::read(shim).ok()?;
    Some(match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

/// `04 §3.3`: launches a `.cmd`/`.bat` shim. In `Auto` mode a recognised npm *node* template runs
/// node-direct (`node.exe <script> …`, any argument except NUL), an npm *exe* template runs the
/// target `.exe` directly, and anything else (or `NpmShimMode::Cmd`) uses validated cmd mode.
/// `path_env` is the session `PATH` used to find `node.exe` when the shim dir has none.
///
/// # Errors
/// [`ShimArgError`] from the selected mode's validation.
pub fn build_shim_launch(
    shim: &Path,
    args: &[String],
    mode: NpmShimMode,
    path_env: &str,
) -> Result<BuiltLaunch, ShimArgError> {
    let is_cmd = shim
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    if mode == NpmShimMode::Auto
        && is_cmd
        && let Some(text) = read_shim_text(shim)
    {
        match parse_npm_shim(&text, shim, path_env) {
            ParsedNpmShim::Node { program, script } => {
                let leading = [script.to_string_lossy().into_owned()];
                return build_quoted(
                    &program,
                    &leading,
                    args,
                    BuiltLaunchKind::NodeDirect { script },
                );
            }
            ParsedNpmShim::Exe { program } => return build_direct_launch(&program, args),
            ParsedNpmShim::Unknown { reason } => {
                tracing::debug!(check = "SC-H04", reason = %reason, "npm shim not recognised; cmd mode");
            }
        }
    }
    build_cmd_launch(shim, args)
}
