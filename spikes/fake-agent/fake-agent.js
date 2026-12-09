#!/usr/bin/env node
// Switchbay spike fake agent. Modes (first arg):
//   seq   <log> [raw|cooked]   write OSC/title/query test sequences, log stdin bytes (hex) received
//   argv  <log> [args...]      log process.argv.slice(4) as JSON (exact argv received) and exit 0
//   sig   <log> [raw|cooked]   print READY, log SIGINT / SIGBREAK / stdin bytes for 8 s, then exit 0
//   tree  <log> <n>            spawn n long-lived grandchildren (node -e setTimeout), log their pids, idle 30 s
// Every log line is JSON: {t: ms since start, ev, ...}. The log is appended synchronously so it survives kills.
'use strict';
const fs = require('fs');
const cp = require('child_process');
const t0 = Date.now();
const [mode, logPath, ...rest] = process.argv.slice(2);
function log(ev, extra) {
  if (!logPath) return;
  fs.appendFileSync(logPath, JSON.stringify(Object.assign({ t: Date.now() - t0, pid: process.pid, ev }, extra || {})) + '\n');
}
const hex = (b) => Buffer.from(b).toString('hex');
const ESC = '\x1b', BEL = '\x07', ST = '\x1b\\';

function setRaw(r) {
  if (process.stdin.isTTY && typeof process.stdin.setRawMode === 'function') {
    process.stdin.setRawMode(r === 'raw');
    log('rawmode', { raw: r === 'raw', isTTY: true });
  } else log('rawmode', { isTTY: false });
}

function w(s) { process.stdout.write(s); }

if (mode === 'argv') {
  log('argv', { argv: process.argv.slice(4), execArgv: process.execArgv, cwd: process.cwd() });
  w('ARGV ' + JSON.stringify(process.argv.slice(4)) + '\r\n');
  setTimeout(() => process.exit(0), 50);
} else if (mode === 'seq') {
  setRaw(rest[0] || 'raw');
  let got = Buffer.alloc(0);
  process.stdin.on('data', (d) => { got = Buffer.concat([got, d]); log('stdin', { hex: hex(d) }); });
  log('env', { TERM: process.env.TERM || null, isTTYout: !!process.stdout.isTTY, cols: process.stdout.columns, rows: process.stdout.rows });
  // Each test is bracketed by plain-text markers so ordering can be checked on the host side.
  const steps = [
    ['A-osc7501-bel', ESC + ']7501;state=working;kind=x' + BEL],
    ['B-osc7501-st', ESC + ']7501;state=blocked;kind=permission;msg=Allow%20Bash?' + ST],
    ['C-osc7501-query', ESC + ']7501;?' + ST],
    ['D-osc9', ESC + ']9;Build finished' + BEL],
    ['E-osc9-st', ESC + ']9;Needs approval' + ST],
    ['F-osc777', ESC + ']777;notify;Claude Code;Permission needed' + BEL],
    ['G-osc0', ESC + ']0;title-zero' + BEL],
    ['H-osc2', ESC + ']2;title-two' + ST],
    ['I-osc7-cwd', ESC + ']7;file://host/C:/x' + ST],
    ['J-osc133', ESC + ']133;A' + ST],
    ['K-osc-utf8', ESC + ']9;caf\u00e9 \u2713 \ud83d\ude80' + BEL],
    ['L-da1', ESC + '[c'],
    ['M-da2', ESC + '[>c'],
    ['N-dsr5', ESC + '[5n'],
    ['O-cpr', ESC + '[6n'],
    ['P-osc10q', ESC + ']10;?' + ST],
    ['Q-osc11q-bel', ESC + ']11;?' + BEL],
    ['R-decrqm2026', ESC + '[?2026$p'],
    ['S-xtversion', ESC + '[>q'],
    ['T-c1-osc', '\u009d9;c1-osc\u009c'],
  ];
  let i = 0;
  function next() {
    if (i >= steps.length) {
      w('<<END>>\r\n');
      setTimeout(() => { log('done', { stdinHex: hex(got) }); process.exit(0); }, 1500);
      return;
    }
    const [name, s] = steps[i++];
    w('<<' + name + '>>' + s + '<</' + name + '>>\r\n');
    log('wrote', { name, hex: hex(Buffer.from(s, 'utf8')) });
    setTimeout(next, 60);
  }
  setTimeout(next, 300);
} else if (mode === 'q2') {
  // second batch of queries: which ones does conhost answer, swallow, or forward?
  setRaw('raw');
  process.stdin.on('data', (d) => log('stdin', { hex: hex(d) }));
  const qs = [
    ['a-osc4', ESC + ']4;1;?' + ST], ['b-osc12', ESC + ']12;?' + ST], ['c-decxcpr', ESC + '[?6n'],
    ['d-csi14t', ESC + '[14t'], ['e-csi18t', ESC + '[18t'], ['f-kitty', ESC + '[?u'], ['g-xtgettcap', ESC + 'P+q544e' + ST],
    ['h-da3', ESC + '[=c'], ['i-decrqm1', ESC + '[?1$p'], ['j-decrqm2004', ESC + '[?2004$p'], ['k-osc52q', ESC + ']52;c;?' + ST],
    ['l-osc7501q-bel', ESC + ']7501;?' + BEL], ['m-osc1337', ESC + ']1337;SetUserVar=a=Yg==' + BEL],
    ['n-osc8', ESC + ']8;;https://x.test' + ST + 'link' + ESC + ']8;;' + ST], ['o-bel', BEL], ['p-osc9-4', ESC + ']9;4;1;50' + BEL],
  ];
  let i = 0;
  (function next() {
    if (i >= qs.length) { setTimeout(() => { log('done'); process.exit(0); }, 1200); return; }
    const [name, s] = qs[i++];
    log('wrote', { name, hex: hex(Buffer.from(s, 'utf8')) });
    w('<' + name + '>'); setTimeout(() => { w(s); setTimeout(() => { w('</' + name + '>\r\n'); setTimeout(next, 80); }, 40); }, 40);
  })();
} else if (mode === 'order') {
  // text / OSC / text written as separate write() calls with delay d between them
  const ds = [0, 0, 1, 2, 5, 10, 16, 20, 33, 50];
  let k = 0;
  (function next() {
    if (k >= ds.length) { setTimeout(() => process.exit(0), 500); return; }
    const d = ds[k], id = k++;
    w('[T1-' + id + ']');
    setTimeout(() => { w(ESC + ']7501;state=working;n=' + id + ST); setTimeout(() => { w('[T2-' + id + ']\r\n'); setTimeout(next, 100); }, d); }, d);
  })();
} else if (mode === 'same') {
  // text + OSC + text inside ONE write() call (one WriteFile on the console)
  const v = [
    ['s1', 'S1a' + ESC + ']7501;state=working;n=1' + ST + 'S1b\r\n'],
    ['s2', 'S2a' + ESC + ']9;n2' + BEL + 'S2b\r\n'],
    ['s3', 'S3a\r\nS3c' + ESC + ']777;notify;t;n3' + BEL + 'S3b\r\n'],
    ['s4', 'S4a' + ESC + ']133;A' + ST + 'S4b\r\n'],
    ['s5', ESC + '[31mS5a' + ESC + '[0m' + ESC + ']7501;state=idle;n=5' + ST + 'S5b\r\n'],
    ['s6', 'S6a' + ESC + ']0;t6' + BEL + 'S6b' + ESC + ']7501;n=6' + BEL + 'S6c\r\n'],
  ];
  let k = 0;
  (function next() { if (k >= v.length) { setTimeout(() => process.exit(0), 500); return; } w(v[k++][1]); setTimeout(next, 150); })();
} else if (mode === 'fd') {
  // OSC 7501 rev 0.4 feature detection: "ESC]7501;?ST" immediately followed by DA1; the agent decides by which reply comes first.
  setRaw('raw');
  let got = '';
  process.stdin.on('data', (d) => { got += d.toString('latin1'); log('stdin', { hex: hex(d) }); });
  const variant = rest[0] || 'one-write';
  if (variant === 'one-write') w(ESC + ']7501;?' + ST + ESC + '[c');
  else { w(ESC + ']7501;?' + ST); setTimeout(() => w(ESC + '[c'), Number(rest[1] || 1)); }
  setTimeout(() => {
    const i7501 = got.indexOf('\x1b]7501'), ida = got.search(/\x1b\[\?[\d;]*c/);
    log('result', { first: i7501 < 0 ? 'DA1 only (7501 reply missing)' : ida < 0 ? '7501 only' : i7501 < ida ? '7501 before DA1' : 'DA1 before 7501' });
    process.exit(0);
  }, 1500);
} else if (mode === 'sig') {
  setRaw(rest[0] || 'cooked');
  process.on('SIGINT', () => { log('SIGINT'); w('GOT SIGINT\r\n'); });
  process.on('SIGBREAK', () => { log('SIGBREAK'); w('GOT SIGBREAK\r\n'); });
  process.stdin.on('data', (d) => { log('stdin', { hex: hex(d) }); w('GOT DATA ' + hex(d) + '\r\n'); });
  log('ready', { ppid: process.ppid });
  w('READY pid=' + process.pid + '\r\n');
  const secs = Number(rest[1] || 8);
  setTimeout(() => { log('exit'); process.exit(0); }, secs * 1000);
} else if (mode === 'tree') {
  const n = Number(rest[0] || 3);
  const kids = [];
  for (let k = 0; k < n; k++) {
    const c = cp.spawn(process.execPath, ['-e', 'setTimeout(()=>{},60000)'], { stdio: 'ignore', detached: k === n - 1 });
    kids.push(c.pid);
  }
  log('tree', { kids });
  w('TREE ' + JSON.stringify(kids) + '\r\n');
  setTimeout(() => process.exit(0), 30000);
} else {
  console.error('usage: fake-agent.js seq|argv|sig|tree <log> ...');
  process.exit(2);
}
