import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync } from 'node:fs';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

const exec = promisify(execFile);
const repoDir = fileURLToPath(new URL('../../../', import.meta.url));
const target = join(repoDir, 'target', 'debug');
const version = JSON.parse(await readFile(new URL('../../package.json', import.meta.url))).version;
export const root = process.env.SB_WDIO_ROOT;
export const dataDir = join(root, 'local', 'Switchbay');
export const workDir = join(root, 'work');
export const appExe = join(root, 'Switchbay.exe');
const bin = join(dataDir, 'bin', version);
const daemonExe = join(bin, 'switchbayd.exe');
const metadata = join(dataDir, 'run', 'daemon.json');
let daemon;

export async function waitFor(check, message) {
  const deadline = Date.now() + 12_000;
  do {
    if (await check()) return;
    await delay(100);
  } while (Date.now() < deadline);
  throw new Error(message);
}

async function script(label, steps) {
  const path = join(root, `${label}.json`);
  await writeFile(path, JSON.stringify(steps));
  return path;
}

export async function prepareFixture() {
  for (const dir of [bin, workDir, 'home', 'roaming', 'claude-home', 'codex-home', 'gemini-home'].map(
    (dir) => dir === bin || dir === workDir ? dir : join(root, dir),
  )) await mkdir(dir, { recursive: true });

  await copyFile(join(target, 'Switchbay.exe'), appExe);
  for (const file of ['switchbayd.exe', 'switchbay-ctrl.exe', 'switchbay-hook.exe', 'fake-agent.exe', 'fake-claude.exe', 'fake-gemini.exe']) {
    await copyFile(join(target, file), join(bin, file));
  }
  const payload = join(repoDir, '.cache', 'conpty', '1.25.261109001', 'x64');
  for (const file of ['conpty.dll', 'OpenConsole.exe', 'payload-manifest.json']) {
    await copyFile(join(payload, file), join(bin, file));
  }

  const gitEnv = { ...process.env, HOME: join(root, 'home'), GIT_CONFIG_NOSYSTEM: '1',
    GIT_CONFIG_GLOBAL: 'NUL', GIT_OPTIONAL_LOCKS: '0' };
  await exec('git.exe', ['init', '--quiet', workDir], { env: gitEnv });
  await exec('git.exe', ['-C', workDir, '-c', 'user.name=Switchbay E2E', '-c',
    'user.email=fixture@example.invalid', 'commit', '--allow-empty', '-qm', 'Fixture'], { env: gitEnv });

  const tail = { sleep: 240_000 };
  const terminal = await script('terminal', [
    { print: 'switchbay scrollback fixture' },
    { osc7501: { state: 'working' } }, { sleep: 6_000 }, { osc7501: { state: 'done' } }, tail,
  ]);
  const resumed = await script('resumed', [{ print: 'switchbay resumed fixture' }, tail]);
  const waiting = await script('waiting', [
    { sleep: 2_000 }, { osc7501: { state: 'blocked', kind: 'permission' } }, tail,
  ]);
  const claude = await script('claude', [{ print: 'Fake Claude ready' }, tail]);
  const gemini = await script('gemini', [{ print: 'Fake Gemini ready' }, tail]);
  const geminiSettings = join(root, 'gemini-home', '.gemini');
  await mkdir(geminiSettings, { recursive: true });
  // I-03 / E2E-10: the inventory reads only the program of an MCP command, never its arguments.
  await writeFile(join(geminiSettings, 'settings.json'), JSON.stringify({
    experimental: { worktrees: false },
    mcpServers: { 'e2e-docs': { command: 'e2e-docs.exe --token E2E-SECRET' } },
  }));
  const skill = join(root, 'claude-home', 'skills', 'e2e-skill');
  await mkdir(skill, { recursive: true });
  await writeFile(join(skill, 'SKILL.md'), '---\nname: e2e-skill\ndescription: E2E fixture skill\n---\nFixture.\n');
  const command = JSON.stringify(join(bin, 'fake-agent.exe'));
  const perf = [];
  if (process.env.SB_E2E_PERF) {
    // V-01: 10,000 lines of scrollback per session, then idle (NFR-003, NFR-012).
    const lines = Array.from({ length: 10_000 }, (_, i) =>
      `scrollback ${String(i).padStart(5, '0')} the quick brown fox jumps over the lazy dog`);
    const file = join(root, 'scroll.txt');
    await writeFile(file, `${lines.join('\r\n')}\r\nSCROLL_DONE\r\n`);
    perf.push({ id: 'scroll', args: ['--script', await script('scroll', [
      { type: 'print_file', path: file }, { type: 'sleep', ms: 600_000 },
    ])], resume: [] });
  }
  const presets = [
    { id: 'terminal', args: ['--script', terminal], resume: ['--script', resumed] },
    { id: 'waiting', args: ['--script', waiting], resume: ['--script', waiting] },
    { id: 'handoff', args: ['--script', terminal], resume: ['--script', resumed] },
    ...perf,
  ].map(({ id, args, resume }) => `
[[generic.presets]]
id = "${id}"
display_name = "Fake ${id}"
command = ${command}
args = ${JSON.stringify(args)}
resume_args = ${JSON.stringify(resume)}
initial_prompt_args = ["{prompt}"]
enabled = true
`);
  await writeFile(join(dataDir, 'config.toml'), `schema = 1
${presets.join('')}
[agents.claude]
path = ${JSON.stringify(join(bin, 'fake-claude.exe'))}
[agents.claude.env]
SB_TESTKIT_CLAUDE_SCRIPT = ${JSON.stringify(claude)}
SB_TESTKIT_CLAUDE_AGENTS_JSON = ${JSON.stringify(join(root, 'no-agents.json'))}
[agents.gemini]
path = ${JSON.stringify(join(bin, 'fake-gemini.exe'))}
[agents.gemini.env]
SB_TESTKIT_GEMINI_SCRIPT = ${JSON.stringify(gemini)}
${['agy', 'codex'].map((agent) =>
  `[agents.${agent}]\npath = ${JSON.stringify(join(root, `no-${agent}.exe`))}\n`).join('')}
`);
}

export function fixtureEnv() {
  return {
    ...process.env,
    LOCALAPPDATA: join(root, 'local'),
    APPDATA: join(root, 'roaming'),
    USERPROFILE: join(root, 'home'),
    HOME: join(root, 'home'),
    CLAUDE_CONFIG_DIR: join(root, 'claude-home'),
    CODEX_HOME: join(root, 'codex-home'),
    GEMINI_CLI_HOME: join(root, 'gemini-home'),
    WEBVIEW2_USER_DATA_FOLDER: join(root, 'webview'),
    SWITCHBAY_DATA_DIR: dataDir,
    SWITCHBAY_E2E: '1',
  };
}

export async function startDaemon() {
  assert.ok(!daemon);
  await rm(metadata, { force: true });
  daemon = spawn(daemonExe, ['--started-by', 'manual'], {
    env: fixtureEnv(), windowsHide: true, stdio: 'ignore',
  });
  await once(daemon, 'spawn');
  await waitFor(async () => {
    if (daemon.exitCode !== null) throw new Error(`Daemon exited with ${daemon.exitCode}`);
    if (!existsSync(metadata)) return false;
    try {
      return JSON.parse(await readFile(metadata, 'utf8')).pid === daemon.pid;
    } catch (error) {
      if (error instanceof SyntaxError) return false;
      throw error;
    }
  }, 'Isolated daemon did not publish its pipe');
}

export async function stopDaemon() {
  if (daemon?.exitCode === null) {
    const exited = once(daemon, 'exit');
    daemon.kill();
    await exited;
  }
  daemon = undefined;
}

// Scope process cleanup to staged binaries, including when a WDIO worker crashes.
async function stopStaged(filter) {
  await exec('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command',
    `$ErrorActionPreference = 'Stop'; ${filter}; exit 0`], {
    env: { ...process.env, SB_WDIO_BIN: root, SB_WDIO_APP: appExe }, windowsHide: true,
  });
}

export function killApp() {
  return stopStaged(`Get-Process Switchbay -ErrorAction SilentlyContinue |
    Where-Object Path -EQ $env:SB_WDIO_APP |
    ForEach-Object { Stop-Process -InputObject $_ -Force; $_.WaitForExit() }`);
}

export function foregroundApp() {
  return stopStaged(`$app = Get-Process Switchbay | Where-Object Path -EQ $env:SB_WDIO_APP
    if (!$app) { throw 'The test app is not running' }
    $shell = New-Object -ComObject WScript.Shell
    if (!$shell.AppActivate($app.Id)) { throw 'The test app did not take focus' }`);
}

export function cleanupStaged() {
  return stopStaged(String.raw`$prefix = $env:SB_WDIO_BIN + '\'
    Get-Process Switchbay,switchbayd,tauri-driver,msedgedriver,fake-agent,fake-claude,fake-gemini -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) } |
    ForEach-Object { if (!$_.HasExited) { Stop-Process -InputObject $_ -Force; $_.WaitForExit() } }`);
}
