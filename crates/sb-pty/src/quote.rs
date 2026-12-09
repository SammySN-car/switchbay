#![allow(clippy::module_name_repetitions)]
//! MSVCRT argument quoting and Windows `cmd.exe` shim command-line validation (`04 §3.2–3.3`).

use std::path::Path;
use thiserror::Error;

/// Maximum Windows command-line length accepted through `cmd.exe`.
pub const MAX_CMD_LINE_CHARS: usize = 8191;

/// Validation error when an argument contains characters unsafe for `cmd.exe` shims (`-32017` / `-32013`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ShimArgError {
    /// Argument contains `"`, `%`, CR, LF, or NUL which cannot be safely passed through `cmd.exe`.
    #[error("UnsafeArgumentForShim: {description}")]
    UnsafeChar { description: &'static str },
    /// Constructed command line exceeds Windows' 8191-character `cmd.exe` limit.
    #[error("cmdline_too_long: {len} chars exceeds {MAX_CMD_LINE_CHARS}")]
    TooLong { len: usize },
}

/// Quotes a single argument using Windows MSVCRT / `CommandLineToArgvW` rules.
#[must_use]
pub fn quote_msvcrt(arg: &str) -> String {
    if !arg.is_empty()
        && !arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"'))
    {
        return arg.to_string();
    }

    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let bytes = arg.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let mut backslashes = 0;
        while i < bytes.len() && bytes[i] == b'\\' {
            backslashes += 1;
            i += 1;
        }
        if i == bytes.len() {
            for _ in 0..(backslashes * 2) {
                out.push('\\');
            }
            break;
        }
        if bytes[i] == b'"' {
            for _ in 0..=(backslashes * 2) {
                out.push('\\');
            }
            out.push('"');
            i += 1;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            // Advance one full UTF-8 char from `&arg[i..]`.
            let ch = arg[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out.push('"');
    out
}

/// Validates an argument for the `cmd.exe` fallback launcher (`BatBadBut` protections).
///
/// Trailing backslashes are allowed because [`cmd_shim_command_line`] doubles them.
///
/// # Errors
/// Returns [`ShimArgError::UnsafeChar`] if `"`, `%`, `\r`, `\n`, or `\0` is present.
pub fn validate_shim_arg(arg: &str) -> Result<(), ShimArgError> {
    for (ch, description) in [
        ('"', "U+0022 double quote"),
        ('%', "U+0025 percent"),
        ('\r', "CR"),
        ('\n', "LF"),
        ('\0', "NUL"),
    ] {
        if arg.contains(ch) {
            return Err(ShimArgError::UnsafeChar { description });
        }
    }
    Ok(())
}

/// Builds `"<SystemRoot>\System32\cmd.exe" /d /v:off /s /c ""<shim>" "<a1>" ...""`.
///
/// Doubles any trailing backslash run inside quotes so MSVCRT does not consume `"`.
///
/// # Errors
/// Returns [`ShimArgError`] if validation is enabled and any arg has banned characters or exceeds 8191 chars.
pub fn cmd_shim_command_line(
    shim: &Path,
    args: &[String],
    skip_validation: bool,
) -> Result<String, ShimArgError> {
    let shim_str = shim.to_string_lossy().into_owned();
    if !skip_validation {
        validate_shim_arg(&shim_str)?;
        for arg in args {
            validate_shim_arg(arg)?;
        }
    }

    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let cmd_exe = Path::new(&system_root).join("System32").join("cmd.exe");

    let mut inner = Vec::with_capacity(args.len() + 1);
    inner.push(quote_for_cmd_double(&shim_str));
    for arg in args {
        inner.push(quote_for_cmd_double(arg));
    }

    let line = format!(
        "\"{}\" /d /v:off /s /c \"{}\"",
        cmd_exe.display(),
        inner.join(" ")
    );
    if !skip_validation && line.len() > MAX_CMD_LINE_CHARS {
        return Err(ShimArgError::TooLong { len: line.len() });
    }
    Ok(line)
}

fn quote_for_cmd_double(s: &str) -> String {
    let trailing_bs = s.chars().rev().take_while(|&c| c == '\\').count();
    let mut out = String::with_capacity(s.len() + trailing_bs + 2);
    out.push('"');
    out.push_str(s);
    for _ in 0..trailing_bs {
        out.push('\\');
    }
    out.push('"');
    out
}
