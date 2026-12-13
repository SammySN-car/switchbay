import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFile } from 'node:fs/promises';
import { join } from 'node:path';
import { appExe, fixtureEnv, prepareFixture, root, waitFor } from './fixture.mjs';

const port = 4444;
const nativePort = 4445;
let driver;

export const config = {
  runner: 'local',
  framework: 'mocha',
  mochaOpts: { timeout: 65_000 },
  // tests/perf/run.ps1 -Ui sets SB_E2E_PERF and runs only the V-01 timings.
  specs: [process.env.SB_E2E_PERF ? './perf.spec.mjs' : './desktop.spec.mjs'],
  maxInstances: 1,
  hostname: '127.0.0.1',
  port,
  path: '/',
  logLevel: 'error',
  waitforTimeout: 12_000,
  connectionRetryCount: 0,
  connectionRetryTimeout: 75_000,
  capabilities: [{
    browserName: 'wry',
    'wdio:enforceWebDriverClassic': true,
    'tauri:options': { application: appExe },
  }],
  async onPrepare() {
    await prepareFixture();
    const profile = process.env.USERPROFILE;
    const nativeDriver = process.env.SB_WDIO_EDGE_DRIVER ??
      join(profile, '.switchbay-dev', 'drivers', '158.0.4370.61', 'msedgedriver.exe');
    const sourceDriver = process.env.SB_WDIO_TAURI_DRIVER ??
      join(process.env.CARGO_HOME ?? join(profile, '.cargo'), 'bin', 'tauri-driver.exe');
    const native = join(root, 'msedgedriver.exe');
    const tauri = join(root, 'tauri-driver.exe');
    await copyFile(nativeDriver, native);
    await copyFile(sourceDriver, tauri);
    driver = spawn(tauri, ['--port', String(port), '--native-port', String(nativePort), '--native-driver', native], {
      env: { ...fixtureEnv(), USERPROFILE: profile, TEMP: root, TMP: root },
      stdio: ['ignore', 'inherit', 'inherit'], windowsHide: true,
    });
    await once(driver, 'spawn');
    await waitFor(async () => {
      if (driver.exitCode !== null) throw new Error(`tauri-driver exited with ${driver.exitCode}`);
      try {
        return (await fetch(`http://127.0.0.1:${port}/status`)).ok;
      } catch {
        return false;
      }
    }, 'tauri-driver did not become ready');
  },
  async onComplete() {
    if (driver?.exitCode === null) {
      const exited = once(driver, 'exit');
      driver.kill();
      await exited;
    }
  },
  afterTest(test, _context, { passed }) {
    console.log(`${passed ? 'PASS' : 'FAIL'} ${test.title}`);
  },
};
