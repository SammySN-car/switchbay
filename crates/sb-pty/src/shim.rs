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
