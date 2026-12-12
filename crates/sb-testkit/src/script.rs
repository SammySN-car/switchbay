//! Script parser and runner for `fake-agent` and fake CLI personas (YAML subset + JSON).

use crate::TestkitError;
use crate::relay::{gemini_hook_payload, post_json_sync};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Parsed sequence of fake-agent steps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// Ordered list of steps to execute.
    pub steps: Vec<ScriptStep>,
}

/// Supported VT query types emitted by a TUI application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueryKind {
    /// Primary Device Attributes (`CSI c`).
    Da1,
    /// Cursor Position Report (`CSI 6 n`).
    Cpr,
    /// OSC 7501 capability probe (`ESC ] 7501 ; ? BEL`).
    Osc7501,
}

/// Individual action in a fake-agent script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScriptStep {
    /// Print text to stdout.
    Print { text: String },
    /// Stream a fixture file to stdout without altering its bytes.
    PrintFile { path: PathBuf },
    /// Emit an OSC 7501 record (`ESC ] 7501 ; k=v:... BEL`).
    Osc7501 { pairs: Vec<(String, String)> },
    /// Emit an OSC 9 notification (`ESC ] 9 ; <text> BEL`).
    Osc9 { text: String },
    /// Emit an OSC 0 window title (`ESC ] 0 ; <title> BEL`).
    Osc0 { title: String },
    /// Emit a single terminal bell (`0x07`).
    Bell,
    /// Emit a terminal capability/status query.
    Query { kind: QueryKind },
    /// Read stdin until a regex matches or `timeout_ms` elapses.
    ExpectInput {
        regex: String,
        timeout_ms: Option<u64>,
    },
    /// Sleep for `ms` milliseconds.
    Sleep { ms: u64 },
    /// Spawn `count` sleeping child processes.
    SpawnChildren { count: u32, hold_ms: Option<u64> },
    /// Toggle Win32 console raw input mode.
    RawMode { on: bool },
    /// Terminate script execution with `code`.
    Exit { code: i32 },
    /// Look up `event` in `--plugin-dir`'s `hooks/hooks.json` (or `--settings`) and POST `json_file`.
    HttpHook { event: String, json_file: PathBuf },
    /// Look up `event` in `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` and run its command via PowerShell.
    GeminiHook {
        event: String,
        json_file: Option<PathBuf>,
    },
    /// Run `statusLine.command` from `--settings` piping `json_file` on stdin.
    Statusline { json_file: PathBuf },
    /// Run `title.command` from `--settings` via `cmd /c` piping `json_file` on stdin.
    AgyTitle { json_file: PathBuf },
}

/// Runtime paths passed to script steps (from CLI flags such as `--plugin-dir` / `--settings`).
#[derive(Debug, Clone, Default)]
pub struct ScriptContext {
    /// `--plugin-dir` argument if passed.
    pub plugin_dir: Option<PathBuf>,
    /// `--settings` file path if passed.
    pub settings_path: Option<PathBuf>,
    /// Base directory for resolving relative fixture paths in scripts.
    pub base_dir: Option<PathBuf>,
}

/// Loads and parses a JSON or YAML script from `path`.
///
/// # Errors
/// Returns [`TestkitError`] if reading the file or parsing the script fails.
pub fn load_script(path: &Path) -> Result<Script, TestkitError> {
    let text = std::fs::read_to_string(path)?;
    parse_script_str(&text)
}

/// Parses a script from JSON or the documented YAML step format.
///
/// # Errors
/// Returns [`TestkitError`] if the script syntax is invalid.
pub fn parse_script_str(input: &str) -> Result<Script, TestkitError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Script::default());
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return parse_json_script(trimmed);
    }

    parse_yaml_script(input)
}

fn parse_json_script(trimmed: &str) -> Result<Script, TestkitError> {
    let val: Value = serde_json::from_str(trimmed)
        .map_err(|e| TestkitError::Parse(format!("invalid JSON script: {e}")))?;
    if let Some(arr) = val.as_array() {
        let steps = arr
            .iter()
            .map(parse_json_step)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Script { steps });
    }
    let steps_val = val
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| TestkitError::Parse("JSON script missing `steps` array".to_string()))?;
    let steps = steps_val
        .iter()
        .map(parse_json_step)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Script { steps })
}

fn parse_json_step(val: &Value) -> Result<ScriptStep, TestkitError> {
    if val.get("type").is_some() {
        return serde_json::from_value(val.clone())
            .map_err(|e| TestkitError::Parse(format!("invalid step object: {e}")));
    }
    if let Some(s) = val.as_str() {
        return parse_yaml_scalar_step(s);
    }
    let obj = val
        .as_object()
        .ok_or_else(|| TestkitError::Parse("step must be string or object".to_string()))?;
    if obj.len() == 1
        && let Some((key, v)) = obj.iter().next()
    {
        return parse_key_value_step(key, v);
    }
    Err(TestkitError::Parse(format!(
        "unrecognized JSON step shape: {val}"
    )))
}

fn parse_yaml_scalar_step(s: &str) -> Result<ScriptStep, TestkitError> {
    if s == "bell" {
        return Ok(ScriptStep::Bell);
    }
    let (head, rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let rest = strip_quotes(rest.trim());
    match head {
        "print" => Ok(ScriptStep::Print { text: rest }),
        "osc9" => Ok(ScriptStep::Osc9 { text: rest }),
        "osc0" => Ok(ScriptStep::Osc0 { title: rest }),
        "bell" => Ok(ScriptStep::Bell),
        "query" => Ok(ScriptStep::Query {
            kind: parse_query_kind(&rest)?,
        }),
        "expect_input" => Ok(ScriptStep::ExpectInput {
            regex: rest,
            timeout_ms: None,
        }),
        "sleep" => Ok(ScriptStep::Sleep {
            ms: rest
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid sleep ms: {rest}")))?,
        }),
        "spawn_children" => Ok(ScriptStep::SpawnChildren {
            count: rest
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid child count: {rest}")))?,
            hold_ms: None,
        }),
        "raw_mode" => Ok(ScriptStep::RawMode {
            on: parse_bool(&rest)?,
        }),
        "exit" => Ok(ScriptStep::Exit {
            code: rest
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid exit code: {rest}")))?,
        }),
        "statusline" => Ok(ScriptStep::Statusline {
            json_file: PathBuf::from(rest),
        }),
        "agy_title" => Ok(ScriptStep::AgyTitle {
            json_file: PathBuf::from(rest),
        }),
        _ => Err(TestkitError::Parse(format!("unknown step command: {s}"))),
    }
}

fn parse_key_value_step(key: &str, v: &Value) -> Result<ScriptStep, TestkitError> {
    match key {
        "print" => Ok(ScriptStep::Print {
            text: value_to_string(v)?,
        }),
        "osc9" => Ok(ScriptStep::Osc9 {
            text: value_to_string(v)?,
        }),
        "osc0" => Ok(ScriptStep::Osc0 {
            title: value_to_string(v)?,
        }),
        "bell" => Ok(ScriptStep::Bell),
        "query" => Ok(ScriptStep::Query {
            kind: parse_query_kind(&value_to_string(v)?)?,
        }),
        "sleep" => Ok(ScriptStep::Sleep {
            ms: v
                .as_u64()
                .ok_or_else(|| TestkitError::Parse("sleep expects integer ms".to_string()))?,
        }),
        "raw_mode" => Ok(ScriptStep::RawMode {
            on: v
                .as_bool()
                .ok_or_else(|| TestkitError::Parse("raw_mode expects boolean".to_string()))?,
        }),
        "exit" => {
            let code_i64 = v
                .as_i64()
                .ok_or_else(|| TestkitError::Parse("exit expects integer code".to_string()))?;
            let code = i32::try_from(code_i64)
                .map_err(|_| TestkitError::Parse("exit code out of range".to_string()))?;
            Ok(ScriptStep::Exit { code })
        }
        "osc7501" => {
            let map = v
                .as_object()
                .ok_or_else(|| TestkitError::Parse("osc7501 expects key-value map".to_string()))?;
            let pairs = map
                .iter()
                .map(|(k, val)| Ok((k.clone(), value_to_string(val)?)))
                .collect::<Result<Vec<_>, TestkitError>>()?;
            Ok(ScriptStep::Osc7501 { pairs })
        }
        "expect_input" => {
            if let Some(s) = v.as_str() {
                return Ok(ScriptStep::ExpectInput {
                    regex: s.to_string(),
                    timeout_ms: None,
                });
            }
            let regex = v
                .get("regex")
                .and_then(Value::as_str)
                .ok_or_else(|| TestkitError::Parse("expect_input missing `regex`".to_string()))?
                .to_string();
            let timeout_ms = v.get("timeout_ms").and_then(Value::as_u64);
            Ok(ScriptStep::ExpectInput { regex, timeout_ms })
        }
        "spawn_children" => parse_spawn_children(v),
        "http_hook" | "gemini_hook" | "statusline" | "agy_title" => parse_hook_or_line_step(key, v),
        _ => Err(TestkitError::Parse(format!("unknown step key: {key}"))),
    }
}

/// JSON `spawn_children`: a count (`3`, `"3"`) or `{count, hold_ms}`.
fn parse_spawn_children(v: &Value) -> Result<ScriptStep, TestkitError> {
    let number = |v: &Value| -> Option<u64> {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
    };
    let (count, hold_ms) = match v {
        Value::Object(map) => (
            map.get("count").and_then(number),
            map.get("hold_ms").and_then(number),
        ),
        other => (number(other), None),
    };
    let count = count
        .and_then(|c| u32::try_from(c).ok())
        .ok_or_else(|| TestkitError::Parse("spawn_children expects a child count".to_string()))?;
    Ok(ScriptStep::SpawnChildren { count, hold_ms })
}

fn parse_hook_or_line_step(key: &str, v: &Value) -> Result<ScriptStep, TestkitError> {
    match key {
        "http_hook" => {
            let event = v
                .get("event")
                .and_then(Value::as_str)
                .ok_or_else(|| TestkitError::Parse("http_hook missing `event`".to_string()))?
                .to_string();
            let json_file =
                PathBuf::from(v.get("json_file").and_then(Value::as_str).ok_or_else(|| {
                    TestkitError::Parse("http_hook missing `json_file`".to_string())
                })?);
            Ok(ScriptStep::HttpHook { event, json_file })
        }
        "gemini_hook" => {
            let event = v
                .get("event")
                .and_then(Value::as_str)
                .ok_or_else(|| TestkitError::Parse("gemini_hook missing `event`".to_string()))?
                .to_string();
            let json_file = v
                .get("json_file")
                .and_then(Value::as_str)
                .map(PathBuf::from);
            Ok(ScriptStep::GeminiHook { event, json_file })
        }
        "statusline" => Ok(ScriptStep::Statusline {
            json_file: PathBuf::from(
                v.as_str()
                    .or_else(|| v.get("json_file").and_then(Value::as_str))
                    .ok_or_else(|| {
                        TestkitError::Parse("statusline missing `json_file`".to_string())
                    })?,
            ),
        }),
        "agy_title" => Ok(ScriptStep::AgyTitle {
            json_file: PathBuf::from(
                v.as_str()
                    .or_else(|| v.get("json_file").and_then(Value::as_str))
                    .ok_or_else(|| {
                        TestkitError::Parse("agy_title missing `json_file`".to_string())
                    })?,
            ),
        }),
        _ => Err(TestkitError::Parse(format!("unknown step key: {key}"))),
    }
}

fn value_to_string(v: &Value) -> Result<String, TestkitError> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Bool(b) => Ok(b.to_string()),
        _ => Err(TestkitError::Parse(format!(
            "expected scalar value, got {v}"
        ))),
    }
}

#[derive(Debug)]
struct YamlBlock {
    inline: String,
    children: BTreeMap<String, String>,
}

fn parse_yaml_script(input: &str) -> Result<Script, TestkitError> {
    let mut blocks: Vec<YamlBlock> = Vec::new();
    let mut list_indent: Option<usize> = None;

    for raw_line in input.lines() {
        let stripped = strip_yaml_comment(raw_line);
        if stripped.trim().is_empty() {
            continue;
        }
        let indent = stripped.len() - stripped.trim_start().len();
        let trimmed = stripped.trim();

        if trimmed == "steps:" && blocks.is_empty() {
            continue;
        }

        if let Some(after_dash) = trimmed.strip_prefix('-') {
            let after_dash = after_dash.trim();
            if list_indent.is_none() {
                list_indent = Some(indent);
            }
            blocks.push(YamlBlock {
                inline: after_dash.to_string(),
                children: BTreeMap::new(),
            });
            continue;
        }

        if let Some(cur) = blocks.last_mut()
            && indent > list_indent.unwrap_or(0)
        {
            let (k, v) = trimmed.split_once(':').ok_or_else(|| {
                TestkitError::Parse(format!("expected `key: value` in YAML block: {trimmed}"))
            })?;
            cur.children
                .insert(k.trim().to_string(), strip_quotes(v.trim()));
        } else {
            return Err(TestkitError::Parse(format!(
                "unexpected YAML line: {raw_line}"
            )));
        }
    }

    blocks
        .into_iter()
        .map(yaml_block_to_step)
        .collect::<Result<Vec<_>, _>>()
        .map(|steps| Script { steps })
}

fn yaml_block_to_step(mut block: YamlBlock) -> Result<ScriptStep, TestkitError> {
    if block.children.is_empty() {
        if let Some((k, v)) = block.inline.split_once(':') {
            let key = k.trim();
            let val_str = strip_quotes(v.trim());
            return parse_yaml_inline_kv(key, &val_str);
        }
        return parse_yaml_scalar_step(&block.inline);
    }

    // Inline key ending with `:` starts a nested map (e.g. `- osc7501:` or `- http_hook:`)
    let inline = block.inline.trim();
    if let Some(key) = inline.strip_suffix(':') {
        let key = key.trim();
        return yaml_nested_step(key, &block.children);
    }

    // `- type: print` + child fields, or `- print: ...` + child fields
    if let Some((k, v)) = inline.split_once(':') {
        let k = k.trim();
        let v = strip_quotes(v.trim());
        if k == "type" {
            return yaml_nested_step(&v, &block.children);
        }
        block.children.insert(k.to_string(), v);
        let kind = block.children.get("type").cloned().unwrap_or_default();
        if !kind.is_empty() {
            return yaml_nested_step(&kind, &block.children);
        }
    }

    Err(TestkitError::Parse(format!(
        "cannot parse YAML block `{}` with children {:?}",
        block.inline, block.children
    )))
}

fn parse_yaml_inline_kv(key: &str, val: &str) -> Result<ScriptStep, TestkitError> {
    match key {
        "print" => Ok(ScriptStep::Print {
            text: val.to_string(),
        }),
        "osc9" => Ok(ScriptStep::Osc9 {
            text: val.to_string(),
        }),
        "osc0" => Ok(ScriptStep::Osc0 {
            title: val.to_string(),
        }),
        "query" => Ok(ScriptStep::Query {
            kind: parse_query_kind(val)?,
        }),
        "expect_input" => Ok(ScriptStep::ExpectInput {
            regex: val.to_string(),
            timeout_ms: None,
        }),
        "sleep" => Ok(ScriptStep::Sleep {
            ms: val
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid sleep ms: {val}")))?,
        }),
        "spawn_children" => Ok(ScriptStep::SpawnChildren {
            count: val
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid child count: {val}")))?,
            hold_ms: None,
        }),
        "raw_mode" => Ok(ScriptStep::RawMode {
            on: parse_bool(val)?,
        }),
        "exit" => Ok(ScriptStep::Exit {
            code: val
                .parse()
                .map_err(|_| TestkitError::Parse(format!("invalid exit code: {val}")))?,
        }),
        "statusline" => Ok(ScriptStep::Statusline {
            json_file: PathBuf::from(val),
        }),
        "agy_title" => Ok(ScriptStep::AgyTitle {
            json_file: PathBuf::from(val),
        }),
        _ => Err(TestkitError::Parse(format!("unknown step key `{key}`"))),
    }
}

fn yaml_nested_step(
    key: &str,
    children: &BTreeMap<String, String>,
) -> Result<ScriptStep, TestkitError> {
    match key {
        "osc7501" => Ok(ScriptStep::Osc7501 {
            pairs: children
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        }),
        "print" => Ok(ScriptStep::Print {
            text: children
                .get("text")
                .cloned()
                .ok_or_else(|| TestkitError::Parse("print missing `text`".to_string()))?,
        }),
        "expect_input" => Ok(ScriptStep::ExpectInput {
            regex: children
                .get("regex")
                .cloned()
                .ok_or_else(|| TestkitError::Parse("expect_input missing `regex`".to_string()))?,
            timeout_ms: children
                .get("timeout_ms")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|_| TestkitError::Parse("invalid timeout_ms".to_string()))?,
        }),
        "spawn_children" => Ok(ScriptStep::SpawnChildren {
            count: children
                .get("count")
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| TestkitError::Parse("invalid count".to_string()))?
                .unwrap_or(1),
            hold_ms: children
                .get("hold_ms")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|_| TestkitError::Parse("invalid hold_ms".to_string()))?,
        }),
        "http_hook" => {
            Ok(ScriptStep::HttpHook {
                event: children
                    .get("event")
                    .cloned()
                    .ok_or_else(|| TestkitError::Parse("http_hook missing `event`".to_string()))?,
                json_file: PathBuf::from(children.get("json_file").ok_or_else(|| {
                    TestkitError::Parse("http_hook missing `json_file`".to_string())
                })?),
            })
        }
        "gemini_hook" => Ok(ScriptStep::GeminiHook {
            event: children
                .get("event")
                .cloned()
                .ok_or_else(|| TestkitError::Parse("gemini_hook missing `event`".to_string()))?,
            json_file: children.get("json_file").map(PathBuf::from),
        }),
        "statusline" => Ok(ScriptStep::Statusline {
            json_file: PathBuf::from(children.get("json_file").ok_or_else(|| {
                TestkitError::Parse("statusline missing `json_file`".to_string())
            })?),
        }),
        "agy_title" => {
            Ok(ScriptStep::AgyTitle {
                json_file: PathBuf::from(children.get("json_file").ok_or_else(|| {
                    TestkitError::Parse("agy_title missing `json_file`".to_string())
                })?),
            })
        }
        _ => Err(TestkitError::Parse(format!("unknown nested step `{key}`"))),
    }
}

fn strip_yaml_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn strip_quotes(s: &str) -> String {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].to_string();
    }
    s.to_string()
}

fn parse_query_kind(s: &str) -> Result<QueryKind, TestkitError> {
    match s.to_ascii_lowercase().as_str() {
        "da1" => Ok(QueryKind::Da1),
        "cpr" => Ok(QueryKind::Cpr),
        "osc7501" => Ok(QueryKind::Osc7501),
        _ => Err(TestkitError::Parse(format!("unknown query kind: {s}"))),
    }
}

fn parse_bool(s: &str) -> Result<bool, TestkitError> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        _ => Err(TestkitError::Parse(format!("invalid boolean: {s}"))),
    }
}

/// Executes `script` using stdio (`std::io::stdin` / `std::io::stdout`).
///
/// # Errors
/// Returns [`TestkitError`] if any script step fails.
pub fn execute_script(script: &Script, ctx: &ScriptContext) -> Result<i32, TestkitError> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut in_lock = stdin.lock();
    let mut out_lock = stdout.lock();
    execute_script_with_io(script, ctx, &mut in_lock, &mut out_lock)
}

/// Executes `script` reading input from `reader` and writing VT output to `writer`.
///
/// # Errors
/// Returns [`TestkitError`] if writing output, matching input, or invoking a hook fails.
pub fn execute_script_with_io<R: Read, W: Write>(
    script: &Script,
    ctx: &ScriptContext,
    reader: &mut R,
    writer: &mut W,
) -> Result<i32, TestkitError> {
    let mut buf_reader = BufReader::new(reader);
    for step in &script.steps {
        match step {
            ScriptStep::Print { text } => {
                writeln!(writer, "{text}")?;
                writer.flush()?;
            }
            ScriptStep::PrintFile { path } => {
                let mut file = std::fs::File::open(resolve_path(ctx, path))?;
                let mut output = std::io::BufWriter::with_capacity(64 * 1024, &mut *writer);
                std::io::copy(&mut file, &mut output)?;
                output.flush()?;
            }
            ScriptStep::Osc7501 { pairs } => {
                let encoded = pairs
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(":");
                write!(writer, "\x1b]7501;{encoded}\x07")?;
                writer.flush()?;
            }
            ScriptStep::Osc9 { text } => {
                write!(writer, "\x1b]9;{text}\x07")?;
                writer.flush()?;
            }
            ScriptStep::Osc0 { title } => {
                write!(writer, "\x1b]0;{title}\x07")?;
                writer.flush()?;
            }
            ScriptStep::Bell => {
                writer.write_all(b"\x07")?;
                writer.flush()?;
            }
            ScriptStep::Query { kind } => {
                let seq = match kind {
                    QueryKind::Da1 => "\x1b[c",
                    QueryKind::Cpr => "\x1b[6n",
                    QueryKind::Osc7501 => "\x1b]7501;?\x07",
                };
                writer.write_all(seq.as_bytes())?;
                writer.flush()?;
            }
            ScriptStep::ExpectInput { regex, timeout_ms } => {
                expect_input_match(&mut buf_reader, regex, *timeout_ms)?;
            }
            ScriptStep::Sleep { ms } => {
                std::thread::sleep(Duration::from_millis(*ms));
            }
            ScriptStep::SpawnChildren { count, hold_ms } => {
                let children = spawn_sleeper_children(*count, hold_ms.unwrap_or(30_000))?;
                write!(writer, "FAKE_CHILD_PIDS")?;
                for pid in children {
                    write!(writer, " {pid}")?;
                }
                writeln!(writer)?;
                writer.flush()?;
            }
            ScriptStep::RawMode { on } => {
                let _ = sb_pty::console_mode::set_stdin_raw_mode(*on);
            }
            ScriptStep::Exit { code } => return Ok(*code),
            ScriptStep::HttpHook { event, json_file } => {
                run_http_hook(ctx, event, &resolve_path(ctx, json_file))?;
            }
            ScriptStep::GeminiHook { event, json_file } => {
                run_gemini_hook(ctx, event, json_file.as_deref())?;
            }
            ScriptStep::Statusline { json_file } => {
                run_statusline_command(ctx, &resolve_path(ctx, json_file))?;
            }
            ScriptStep::AgyTitle { json_file } => {
                run_agy_title_command(ctx, &resolve_path(ctx, json_file))?;
            }
        }
    }
    Ok(0)
}

fn resolve_path(ctx: &ScriptContext, path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    if let Some(base) = &ctx.base_dir {
        return base.join(path);
    }
    path.to_path_buf()
}

fn expect_input_match<R: BufRead>(
    reader: &mut R,
    pattern: &str,
    timeout_ms: Option<u64>,
) -> Result<(), TestkitError> {
    let re = Regex::new(pattern)?;
    let deadline = timeout_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Err(TestkitError::Expect(format!(
                "EOF reached before input matched `{pattern}`"
            )));
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if re.is_match(trimmed) {
            return Ok(());
        }
        if let Some(dl) = deadline
            && Instant::now() >= dl
        {
            return Err(TestkitError::Expect(format!(
                "timeout waiting for input matching `{pattern}`"
            )));
        }
    }
}

fn spawn_sleeper_children(count: u32, hold_ms: u64) -> Result<Vec<u32>, TestkitError> {
    let secs = hold_ms.div_ceil(1000).max(1);
    let mut pids = Vec::new();
    for _ in 0..count {
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("Start-Sleep -Seconds {secs}"),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        pids.push(child.id());
        // Detach handle cleanly so child continues running in its job until killed.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(pids)
}

fn run_http_hook(ctx: &ScriptContext, event: &str, json_file: &Path) -> Result<(), TestkitError> {
    let hooks_root = read_hooks_root(ctx)?;
    let url = find_http_hook_url(&hooks_root, event)
        .ok_or_else(|| TestkitError::Http(format!("no http hook URL found for event `{event}`")))?;
    let body = std::fs::read(json_file)?;
    let timeout = if event == "PermissionRequest" {
        Duration::from_secs(150)
    } else {
        Duration::from_secs(2)
    };
    let (status, _resp) = post_json_sync(&url, &body, false, timeout)?;
    if status >= 400 {
        return Err(TestkitError::Http(format!(
            "http hook `{event}` returned HTTP {status}"
        )));
    }
    Ok(())
}

fn read_hooks_root(ctx: &ScriptContext) -> Result<Value, TestkitError> {
    if let Some(plugin_dir) = &ctx.plugin_dir {
        let p = plugin_dir.join("hooks").join("hooks.json");
        if p.exists() {
            let bytes = std::fs::read(&p)?;
            return serde_json::from_slice(&bytes)
                .map_err(|e| TestkitError::Parse(format!("parse {}: {e}", p.display())));
        }
    }
    if let Some(settings) = &ctx.settings_path {
        let bytes = std::fs::read(settings)?;
        return serde_json::from_slice(&bytes)
            .map_err(|e| TestkitError::Parse(format!("parse {}: {e}", settings.display())));
    }
    Err(TestkitError::Http(
        "http_hook requires --plugin-dir or --settings".to_string(),
    ))
}

fn find_http_hook_url(root: &Value, event: &str) -> Option<String> {
    let entries = root.get("hooks")?.get(event)?.as_array()?;
    for entry in entries {
        if let Some(handlers) = entry.get("hooks").and_then(Value::as_array) {
            for handler in handlers {
                if handler.get("type").and_then(Value::as_str) == Some("http")
                    && let Some(url) = handler.get("url").and_then(Value::as_str)
                {
                    return Some(url.to_string());
                }
            }
        }
    }
    None
}

fn run_gemini_hook(
    ctx: &ScriptContext,
    event: &str,
    json_file: Option<&Path>,
) -> Result<(), TestkitError> {
    let defaults_path = std::env::var_os("GEMINI_CLI_SYSTEM_DEFAULTS_PATH")
        .map(PathBuf::from)
        .ok_or_else(|| {
            TestkitError::Http("GEMINI_CLI_SYSTEM_DEFAULTS_PATH is not set".to_string())
        })?;
    let root: Value = serde_json::from_slice(&std::fs::read(&defaults_path)?)
        .map_err(|e| TestkitError::Parse(format!("parse defaults: {e}")))?;
    let cmd = root
        .get("hooks")
        .and_then(|h| h.get(event))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|entry| entry.get("hooks"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|h| h.get("command"))
        .and_then(Value::as_str)
        .ok_or_else(|| TestkitError::Http(format!("no gemini hook command for `{event}`")))?;

    let payload = match json_file {
        Some(p) => std::fs::read(resolve_path(ctx, p))?,
        None => serde_json::to_vec(&gemini_hook_payload(event, "fake-gemini-ses"))
            .map_err(|e| TestkitError::Parse(e.to_string()))?,
    };
    run_command_with_stdin_powershell(cmd, &payload)
}

fn run_statusline_command(ctx: &ScriptContext, json_file: &Path) -> Result<(), TestkitError> {
    let settings_path = ctx
        .settings_path
        .as_ref()
        .ok_or_else(|| TestkitError::Http("statusline step requires --settings".to_string()))?;
    let root: Value = serde_json::from_slice(&std::fs::read(settings_path)?)
        .map_err(|e| TestkitError::Parse(format!("parse settings: {e}")))?;
    let cmd = root
        .get("statusLine")
        .and_then(|s| s.get("command"))
        .and_then(Value::as_str)
        .ok_or_else(|| TestkitError::Http("statusLine.command missing in settings".to_string()))?;
    let payload = std::fs::read(json_file)?;
    run_command_with_stdin_powershell(cmd, &payload)
}

fn run_agy_title_command(ctx: &ScriptContext, json_file: &Path) -> Result<(), TestkitError> {
    let settings_path = ctx
        .settings_path
        .as_ref()
        .ok_or_else(|| TestkitError::Http("agy_title step requires --settings".to_string()))?;
    let root: Value = serde_json::from_slice(&std::fs::read(settings_path)?)
        .map_err(|e| TestkitError::Parse(format!("parse settings: {e}")))?;
    let cmd = root
        .get("title")
        .and_then(|s| s.get("command"))
        .and_then(Value::as_str)
        .ok_or_else(|| TestkitError::Http("title.command missing in settings".to_string()))?;
    let payload = std::fs::read(json_file)?;
    run_command_with_stdin_cmd(cmd, &payload)
}

fn run_command_with_stdin_powershell(cmd: &str, stdin_bytes: &[u8]) -> Result<(), TestkitError> {
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", cmd])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(stdin_bytes)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(TestkitError::Http(format!(
            "powershell command failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

fn run_command_with_stdin_cmd(cmd: &str, stdin_bytes: &[u8]) -> Result<(), TestkitError> {
    let mut child = Command::new("cmd.exe")
        .args(["/d", "/s", "/c", cmd])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(stdin_bytes)?;
    }
    let _ = child.wait_with_output()?;
    Ok(())
}
