// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import Settings from './Settings.svelte';
import Diagnostics from './Diagnostics.svelte';
import type { rpc } from '../rpc';

it('generates controls from config and reports the rejected key', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'config.set') throw new Error('invalid config key terminal.font_size');
    return { config: { terminal: { font_size: 13, persist_scrollback: false } }, path: 'config.toml' };
  });
  render(Settings, { props: { call: call as typeof rpc } });
  const size = await screen.findByLabelText('terminal.font_size');
  expect(screen.getByLabelText('terminal.persist_scrollback')).toBeTruthy();
  await fireEvent.input(size, { target: { value: '500' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Save settings' }));
  expect(call).toHaveBeenCalledWith('config.set', { patch: { terminal: { font_size: 500 } } });
  expect((await screen.findByRole('alert')).textContent).toContain('terminal.font_size');
});

it('shows the documented check and calls diagnostics only from the collection button', async () => {
  const call = vi.fn(async (method: string) => {
    if (method === 'daemon.info') return { daemonVersion: '1.0', consoleHost: 'inbox', checks: { 'SC-H01': 'fallback' } };
    if (method === 'diag.collect') return { text: 'Redacted fixture' };
    return { agents: [] };
  });
  const copy = vi.fn(async () => {});
  render(Diagnostics, { props: { call: call as typeof rpc, copy } });
  await screen.findByText(/structured OSC 7501 replies unavailable/);
  expect(call.mock.calls.some(([method]) => method === 'diag.collect')).toBe(false);
  await fireEvent.click(screen.getByRole('button', { name: 'Collect diagnostics' }));
  expect(call).toHaveBeenCalledWith('diag.collect', { includeConfig: false, includeLogs: false });
  expect(copy).toHaveBeenCalledWith('Redacted fixture');
  expect((await screen.findByRole('status')).textContent).toContain('clipboard');
});
