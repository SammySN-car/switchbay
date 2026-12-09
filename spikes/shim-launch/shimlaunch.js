// Reference implementation of the Switchbay shim launch algorithm (to be ported 1:1 to sb-pty/src/shim.rs).
'use strict';
const fs = require('fs');
const path = require('path');

const CMD_EXE = path.join(process.env.SystemRoot || 'C:\\Windows', 'System32', 'cmd.exe');

// MSVCRT / CommandLineToArgvW quoting (same as Rust std::process and portable-pty CommandBuilder).
function quoteMsvcrt(a) {
  if (a.length > 0 && !/[ \t\n\v"]/.test(a)) return a;
  let out = '"';
  for (let i = 0; i < a.length; i++) {
    let bs = 0;
    while (i < a.length && a[i] === '\\') { bs++; i++; }
    if (i === a.length) { out += '\\'.repeat(bs * 2); break; }
    if (a[i] === '"') out += '\\'.repeat(bs * 2 + 1) + '"';
    else out += '\\'.repeat(bs) + a[i];
  }
  return out + '"';
}

// Arguments passed through cmd.exe: these characters cannot be made safe inside "..." (BatBadBut class).
function validateShimArg(a) {
  const bad = [['"', 'U+0022 double quote'], ['%', 'U+0025 percent'], ['\r', 'CR'], ['\n', 'LF'], ['\0', 'NUL']];
  for (const [ch, name] of bad) if (a.includes(ch)) return 'UnsafeArgumentForShim: ' + name;
  return null;
}

// cmd.exe /d /v:off /s /c ""<shim>" "a1" "a2""  -- each arg in quotes; trailing backslashes doubled so the
// program's MSVCRT parser does not read \" as an escaped quote (cmd.exe itself leaves backslashes alone).
function cmdShimCommandLine(shim, args, opts) {
  opts = opts || {};
  if (!opts.skipValidation) {
    for (const a of [shim, ...args]) { const e = validateShimArg(a); if (e) throw new Error(e + ' in ' + JSON.stringify(a)); }
  }
  const q = (a) => '"' + a.replace(/(\\+)$/, '$1$1') + '"';
  const line = '"' + CMD_EXE + '" /d /v:off /s /c "' + [q(shim), ...args.map(q)].join(' ') + '"';
  if (!opts.skipValidation && line.length > 8191) throw new Error('cmdline_too_long');
  return line;
}

function findOnPath(name, env) {
  const exts = (env.PATHEXT || '.COM;.EXE;.BAT;.CMD').split(';').filter((e) => e && e.toUpperCase() !== '.JS');
  for (const dir of (env.PATH || env.Path || '').split(';').filter(Boolean)) {
    for (const e of ['.exe']) { // node-direct only accepts a real executable
      const p = path.join(dir.replace(/^"|"$/g, ''), name + e);
      if (fs.existsSync(p)) return p;
    }
  }
  void exts;
  return null;
}

// Recognise the npm cmd-shim templates (npm 7+ "endLocal & goto #_undefined_#" and the older npm 6 form).
// Returns {kind:'node', program, script} | {kind:'exe', program} | {kind:'unknown'}.
function parseNpmShim(text, shimPath, env) {
  const dir = path.dirname(shimPath);
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const hasDp0 = lines.some((l) => /^SET dp0=%~dp0$/i.test(l)) && lines.some((l) => /^:find_dp0$/i.test(l));
  if (!hasDp0) return { kind: 'unknown', reason: 'no :find_dp0 / SET dp0=%~dp0' };
  const nodeRe = /^(?:endLocal & goto #_undefined_# 2>NUL \|\| title %COMSPEC% & )?"%_prog%"\s+"%dp0%\\([^"%*?<>|]+\.(?:js|cjs|mjs))"\s+%\*$/i;
  const exeRe = /^"%dp0%\\([^"%*?<>|]+\.exe)"\s+%\*$/i;
  const runLines = lines.filter((l) => /%\*$/.test(l));
  if (runLines.length !== 1) return { kind: 'unknown', reason: 'expected exactly one line ending in %*, got ' + runLines.length };
  let m;
  if ((m = nodeRe.exec(runLines[0]))) {
    if (!lines.some((l) => /^IF EXIST "%dp0%\\node\.exe" \($/i.test(l) || /^IF EXIST "%dp0%\\node\.exe"/i.test(l))) return { kind: 'unknown', reason: 'interpreter is not node' };
    const script = path.resolve(dir, m[1]);
    if (!fs.existsSync(script)) return { kind: 'unknown', reason: 'script missing ' + script };
    const local = path.join(dir, 'node.exe');
    const program = fs.existsSync(local) ? local : findOnPath('node', env);
    if (!program) return { kind: 'unknown', reason: 'node.exe not found' };
    return { kind: 'node', program, script };
  }
  if ((m = exeRe.exec(runLines[0]))) {
    const program = path.resolve(dir, m[1]);
    return fs.existsSync(program) ? { kind: 'exe', program } : { kind: 'unknown', reason: 'exe missing' };
  }
  return { kind: 'unknown', reason: 'run line not recognised: ' + runLines[0] };
}

module.exports = { CMD_EXE, quoteMsvcrt, validateShimArg, cmdShimCommandLine, parseNpmShim, findOnPath };
