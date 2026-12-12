import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'win32') throw new Error('The Switchbay WebView2 harness requires Windows');
process.env.SB_WDIO_ROOT = await mkdtemp(join(tmpdir(), 'switchbay-e2e-'));
process.env.WDIO_TELEMETRY_DISABLED = '1';
const { cleanupStaged } = await import('./fixture.mjs');
const cli = fileURLToPath(new URL('../../node_modules/@wdio/cli/bin/wdio.js', import.meta.url));
try {
  const worker = spawn(process.execPath, [cli, 'run', './tests/e2e/wdio.conf.mjs', ...process.argv.slice(2)], {
    stdio: 'inherit', windowsHide: true,
  });
  const stop = () => worker.kill();
  process.once('SIGINT', stop);
  process.once('SIGTERM', stop);
  const [status] = await once(worker, 'exit');
  process.exitCode = status ?? 1;
} finally {
  await cleanupStaged();
  await rm(process.env.SB_WDIO_ROOT, { recursive: true, force: true, maxRetries: 20, retryDelay: 150 });
}
