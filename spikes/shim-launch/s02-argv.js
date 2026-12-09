// S-02 / U-09: does argv survive an npm .cmd shim launched inside ConPTY?
// Compares three launch algorithms against a matrix of nasty arguments:
//   A  cmd-quoted : cmd.exe /d /v:off /s /c ""<shim>" "a1" "a2""      (docs 04 §3.3, after validation)
//   A! cmd-quoted with validation DISABLED (shows why '"' and '%' are banned)
//   E  cmd + env indirection: each arg passed as "%SB_ARG_n%" with SB_ARG_n=<value> in the env block
//   D  node-direct: parse the npm shim, spawn "<node.exe>" "<script.js>" <MSVCRT-quoted args>
// Usage: node s02-argv.js   (needs ../conpty-probe/conpty-probe.exe built)
'use strict';
const fs = require('fs');
const path = require('path');
const os = require('os');
const cp = require('child_process');
const { quoteMsvcrt, cmdShimCommandLine, validateShimArg, parseNpmShim, findOnPath } = require('./shimlaunch');

const root = path.resolve(__dirname, '..');
const probe = path.join(root, 'conpty-probe', 'conpty-probe.exe');
const shim = path.join(root, 'fake-agent', 'npm-prefix', 'fakeagent.cmd');
const outDir = path.join(root, 'results', 's02');
fs.mkdirSync(outDir, { recursive: true });

const cases = [
  ['plain', ['hello', 'world']],
  ['spaces', ['a b', '  lead and trail  ', 'C:\\Program Files\\x y']],
  ['empty', ['', 'x', '']],
  ['amp-pipe-redir', ['a&b', 'a|b', 'a<b>c', 'x && echo PWNED', '(paren)', 'semi;colon,comma=eq']],
  ['caret', ['^', 'a^b', '^^', 'a^&b']],
  ['bang', ['!', 'hi!', '!PATH!', 'a!b!c']],
  ['unicode', ['caf\u00e9', '\u65e5\u672c\u8a9e', '\ud83d\ude80 rocket', '\u0130stanbul \u00df']],
  ['backslash', ['C:\\dir\\', 'a\\\\b', '\\\\server\\share\\', 'trail\\\\']],
  ['tab', ['a\tb']],
  ['percent', ['100%', '%PATH%', '%NOPE_SB%', '%%', '%~dp0', '50% off %USERNAME%']],
  ['dquote', ['say "hi"', '"', 'a\\"b', '""']],
  ['newline', ['a\nb']],
];

function run(name, cmdline, env) {
  const log = path.join(outDir, name + '.log');
  const cmdFile = path.join(outDir, name + '.cmdline.txt');
  try { fs.unlinkSync(log); } catch {}
  fs.writeFileSync(cmdFile, cmdline.replace('@@LOG@@', log), 'utf8');
  const r = cp.spawnSync(probe, ['capture', '--cmd-file', cmdFile, '--out', path.join(outDir, name + '.bin'), '--timeout', '8000'], { encoding: 'utf8', env: Object.assign({}, process.env, env || {}) });
  let argv = null;
  try { argv = JSON.parse(fs.readFileSync(log, 'utf8').trim().split('\n').pop()).argv; } catch {}
  return { argv, exit: r.status, tail: (r.stdout || '').split('\n').filter((l) => /exited|TIMEOUT|FAILED/.test(l)).join(' | ').trim() };
}

const nodeInfo = parseNpmShim(fs.readFileSync(shim, 'utf8'), shim, process.env);
const results = [];
for (const [cname, args] of cases) {
  // The log path is the first fake-agent arg; it contains no special chars.
  const full = ['argv', '@@LOG@@', ...args];
  // A: validated cmd-quoted
  const bad = args.map(validateShimArg).filter(Boolean);
  let A = bad.length ? { rejected: bad.join('; ') } : run(cname + '.A', cmdShimCommandLine(shim, full));
  // A!: unvalidated (raw attack surface)
  const Araw = run(cname + '.Araw', cmdShimCommandLine(shim, full, { skipValidation: true }));
  // E: env indirection
  const env = {}; const envArgs = full.map((a, i) => { if (i < 2) return a; env['SB_ARG_' + i] = a; return '%SB_ARG_' + i + '%'; });
  const badE = args.filter((a) => /["\r\n\0]/.test(a) || a === '' );
  const E = badE.length ? { rejected: 'contains " CR LF NUL or empty (env indirection cannot carry these)' } : run(cname + '.E', cmdShimCommandLine(shim, envArgs, { skipValidation: true }), env);
  // D: node-direct
  const D = run(cname + '.D', [nodeInfo.program, nodeInfo.script, ...full].map(quoteMsvcrt).join(' '));
  const verdict = (x) => x.rejected ? 'REJECTED(' + x.rejected + ')' : JSON.stringify(x.argv) === JSON.stringify(args) ? 'EXACT' : 'MISMATCH got=' + JSON.stringify(x.argv) + ' ' + x.tail;
  const row = { case: cname, expected: args, A: verdict(A), Araw: verdict(Araw), E: verdict(E), D: verdict(D) };
  results.push(row);
  console.log(JSON.stringify(row));
}
fs.writeFileSync(path.join(outDir, 'summary.json'), JSON.stringify({ shim, nodeInfo, results }, null, 2));
