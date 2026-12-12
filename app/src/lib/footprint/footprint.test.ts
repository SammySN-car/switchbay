// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { writable } from 'svelte/store';
import type { rpc } from '../rpc';
import type { FootprintResult } from '../protocol/generated';
import type { FootprintOperation } from '../stores';
import { statusParts } from '../layout/status';
import Panel from './Panel.svelte';

const pass: FootprintResult = {
  checkId: 'fpc_1', profileId: 'prf_default', at: 1_700_000_000_000, baselineAt: 1, verdict: 'pass',
  filesChecked: 14, changes: [{ path: 'C:\\Users\\u\\.gemini\\trustedFolders.json', change: 'modified', attribution: 'agent_or_user' }],
};
const fail: FootprintResult = {
  checkId: 'fpc_2', profileId: 'prf_default', at: 1_700_000_100_000, baselineAt: 1, verdict: 'fail', filesChecked: 14,
  changes: [{
    path: 'C:\\Users\\u\\.claude\\settings.json', change: 'modified', attribution: 'switchbay',
    fingerprints: [{ line: 12, text: '"command": "switchbay-hook.exe statusline"' }],
  }],
};

it('lists earlier checks, starts a check and shows Switchbay changes with file and line', async () => {
  const footprint = writable<Record<string, FootprintOperation>>({});
  const call = vi.fn(async (method: string): Promise<unknown> =>
    method === 'footprint.list' ? { results: [pass] } : { operationId: 'op_1' });
  render(Panel, { props: { footprint, call: call as unknown as typeof rpc } });
  expect(await screen.findByText('Footprint ok')).toBeTruthy();
  expect(screen.getByText('1 file changed by the agents or you')).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Check now' }));
  expect(call).toHaveBeenCalledWith('footprint.check', { profileId: 'prf_default' });
  expect((screen.getByRole('button', { name: 'Check now' }) as HTMLButtonElement).disabled).toBe(true);
  footprint.set({ op_1: { operationId: 'op_1', kind: 'check', result: fail } });
  const failed = await screen.findByText('Switchbay changed agent settings');
  const item = failed.closest('li') as HTMLElement;
  expect(within(item).getByText('settings.json').getAttribute('title')).toBe(fail.changes[0].path);
  expect(item.textContent).toContain('line 12');
  await waitFor(() => expect((screen.getByRole('button', { name: 'Check now' }) as HTMLButtonElement).disabled).toBe(false));
});

it('explains a busy profile', async () => {
  const call = vi.fn(async (method: string): Promise<unknown> => {
    if (method === 'footprint.list') return { results: [] };
    throw 'RPC error -32050: a footprint operation is already running for this profile';
  });
  render(Panel, { props: { footprint: writable({}), call: call as unknown as typeof rpc } });
  await fireEvent.click(await screen.findByRole('button', { name: 'Take baseline' }));
  expect((await screen.findByRole('alert')).textContent).toContain('already running');
});

it('status bar names the file and line Switchbay changed', () => {
  const parts = statusParts('ok', [], [pass, fail]);
  expect(parts.at(-1)).toBe('Switchbay changed settings.json line 12');
});
