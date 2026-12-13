// V-01 UI-side timings (docs/01-product-spec.md §5): NFR-003, NFR-006, NFR-012. Runs only
// through `tests/perf/run.ps1 -Ui` (SB_E2E_PERF=1), against the isolated E2E fixture.
// Each result is printed as `PERF <id> <value> <unit> target <target>`.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { setTimeout as delay } from 'node:timers/promises';
import { appExe, startDaemon, stopDaemon, workDir } from './fixture.mjs';

const exec = promisify(execFile);
const SESSIONS = 8;
const names = Array.from({ length: SESSIONS }, (_, i) => `Perf ${i + 1}`);
const ids = [];

function report(id, value, unit, target) {
  console.log(`PERF ${id} ${value.toFixed(2)} ${unit} target ${target}`);
}

function p95(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1)];
}

const rpc = (method, params) =>
  browser.execute((m, p) => window.__TAURI_INTERNALS__.invoke('rpc', { method: m, params: p }), method, params);

// The staged app's process: start time (epoch ms) and the private working set of it plus
// every descendant (the WebView2 browser, renderer and GPU processes).
async function appProcess() {
  const { stdout } = await exec('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `
    $app = Get-Process Switchbay | Where-Object Path -EQ $env:SB_PERF_APP | Select-Object -First 1
    if (!$app) { throw 'app not running' }
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $tree = [System.Collections.Generic.List[int]]::new(); $tree.Add($app.Id)
    for ($i = 0; $i -lt $tree.Count; $i++) {
      $all | Where-Object ParentProcessId -EQ $tree[$i] | ForEach-Object { $tree.Add([int]$_.ProcessId) }
    }
    $bytes = 0
    foreach ($id in $tree) {
      $p = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess = $id"
      if ($p) { $bytes += [int64]$p.WorkingSetPrivate }
    }
    @{ start = ([DateTimeOffset]$app.StartTime).ToUnixTimeMilliseconds(); bytes = $bytes; count = $tree.Count } |
      ConvertTo-Json -Compress`], { env: { ...process.env, SB_PERF_APP: appExe }, windowsHide: true });
  return JSON.parse(stdout);
}

async function mark(name, detail, after = 0) {
  return browser.execute((n, d, a) => performance.getEntriesByName(n, 'mark')
    .filter((m) => (d === null || m.detail === d) && m.startTime >= a)
    .map((m) => m.startTime), name, detail ?? null, after);
}

describe('Switchbay performance (V-01)', () => {
  before(async () => {
    await startDaemon();
    await $('.titlebar').waitForDisplayed();
    for (const name of names) {
      const { session } = await rpc('session.launch', {
        agent: 'generic', presetId: 'scroll', cwd: workDir, name, size: { cols: 120, rows: 30 },
      });
      ids.push(session.sessionId);
    }
    for (const sessionId of ids) {
      await browser.waitUntil(async () =>
        (await rpc('term.snapshotText', { sessionId })).text.includes('SCROLL_DONE'),
      { timeout: 30_000, timeoutMsg: 'scrollback fixture never finished' });
    }
  });
  after(async () => {
    for (const sessionId of ids) await rpc('session.kill', { sessionId }).catch(() => {});
    await stopDaemon();
  });

  it('NFR-006 cold start to an interactive fleet grid with the daemon running', async () => {
    const samples = [];
    for (let run = 0; run < 6; run++) {
      await browser.reloadSession();
      await $('.fleet-grid').waitForDisplayed({ timeout: 20_000 });
      let ready = [];
      await browser.waitUntil(async () => (ready = await mark('switchbay:fleet-ready')).length > 0);
      const origin = await browser.execute(() => performance.timeOrigin);
      const { start } = await appProcess();
      // The first start loads WebView2 from disk; it is reported but not counted.
      if (run > 0) samples.push(origin + ready[0] - start);
    }
    const value = p95(samples);
    report('NFR-006', value, 'ms p95', '<=1500');
    assert.ok(value <= 1500, `NFR-006 p95 ${value} ms`);
  });

  it('NFR-012 reattach to 10k lines until the pane is fully drawn', async () => {
    const samples = [];
    for (let run = 0; run < 12; run++) {
      const sessionId = ids[run % SESSIONS];
      const name = names[run % SESSIONS];
      const since = await browser.execute(() => performance.now());
      await $(`.sidebar button[title="${name}"]`).click();
      let attach = [];
      await browser.waitUntil(async () => (attach = await mark('switchbay:attach', sessionId, since)).length > 0);
      // Fully drawn: no new snapshot batch for 300 ms after the last one.
      let drawn = [];
      let stable = 0;
      while (stable < 3) {
        await delay(100);
        const next = await mark('switchbay:snapshot-drawn', sessionId, attach[0]);
        stable = next.length > 0 && next.length === drawn.length ? stable + 1 : 0;
        drawn = next;
      }
      samples.push(drawn.at(-1) - attach[0]);
    }
    const value = p95(samples);
    report('NFR-012', value, 'ms p95', '<=400');
    assert.ok(value <= 400, `NFR-012 p95 ${value} ms`);
  });

  it('NFR-003 UI memory with the most terminals the layout shows, and with 8 cards', async () => {
    // 09 §3 caps split view at 4 panes, so 4 terminals is the most the UI can show at once.
    await rpc('ui.state.set', {
      key: 'layout',
      value: { mode: 'split', screen: 'fleet', focused: ids[0], split: ids.slice(0, 4), collapsed: [] },
    });
    await browser.reloadSession();
    await browser.waitUntil(async () => (await $$('.xterm-screen').length) >= 4, { timeout: 20_000 });
    await delay(3_000);
    const split = await appProcess();
    await rpc('ui.state.set', {
      key: 'layout',
      value: { mode: 'grid', screen: 'fleet', focused: null, split: [], collapsed: [] },
    });
    await browser.reloadSession();
    await $('.fleet-grid').waitForDisplayed({ timeout: 20_000 });
    await delay(3_000);
    const grid = await appProcess();
    const mib = (bytes) => bytes / 1024 / 1024;
    report('NFR-003-split4', mib(split.bytes), 'MiB', '<=300');
    report('NFR-003-grid8', mib(grid.bytes), 'MiB', '<=300');
    assert.ok(mib(split.bytes) <= 300 && mib(grid.bytes) <= 300,
      `NFR-003 split ${mib(split.bytes)} MiB, grid ${mib(grid.bytes)} MiB`);
  });
});
