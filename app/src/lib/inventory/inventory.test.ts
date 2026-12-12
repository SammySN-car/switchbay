// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import { writable } from 'svelte/store';
import type { rpc } from '../rpc';
import type { InventorySnapshot, SessionSummary } from '../protocol/generated';
import type { InventoryEntry } from '../stores';
import { session } from '../layout/fixtures';
import Inventory from './Inventory.svelte';
import { MCP_NOTICE } from './notice';

const userClick = vi.hoisted(() => ({ trusted: false }));
vi.mock('../inbox/gesture', () => ({
  gestureAt: (event: MouseEvent) => userClick.trusted && event.type === 'click' ? event.timeStamp : undefined,
}));
beforeEach(() => { userClick.trusted = false; });

const repo = 'C:\\src\\shop';
const skill = 'C:\\src\\shop\\.agents\\skills\\shared\\SKILL.md';

function snap(agent: InventorySnapshot['agent'], extra: Partial<InventorySnapshot> = {}): InventorySnapshot {
  return {
    snapshotId: `inv_${agent}`, agent, profileId: 'prf_default', repoPath: repo, takenAt: 1_700_000_000_000,
    items: [{
      kind: 'skill', name: 'shared', scope: 'project', path: skill, origin: skill,
      details: { visibleTo: { claude: 'no', codex: 'yes', gemini: 'yes', agy: 'yes' }, description: 'Shared skill' },
    }],
    errors: [], ...extra,
  };
}

function setup(results: InventorySnapshot[]) {
  const inventory = writable<Record<string, InventoryEntry>>({});
  const sessions = writable<Record<string, SessionSummary>>({ a: session('a', { state: 'idle' }, { repoRoot: repo, cwd: repo }) });
  const call = vi.fn(async (method: string): Promise<unknown> =>
    method === 'inventory.get' ? { snapshots: results } : { operationId: 'op_9' });
  render(Inventory, { props: { inventory, sessions, call: call as unknown as typeof rpc } });
  return { inventory, call };
}

it('shows stored snapshots read-only with sources and the visible-to matrix', async () => {
  const { call } = setup([
    snap('codex', { items: [...snap('codex').items, {
      kind: 'mcp_server', name: 'demo', scope: 'user', enabled: true, origin: 'codex mcp list --json',
      details: { command: 'cmd', envNames: ['LOG'] },
    }] }),
    snap('gemini', { errors: [{ origin: 'gemini skills list --all', message: 'timed out after 20 s' }] }),
  ]);
  const codex = await screen.findByRole('region', { name: 'Codex' });
  const demo = within(codex).getByRole('rowheader', { name: 'demo' }).closest('tr') as HTMLElement;
  expect(demo.textContent).toContain('codex mcp list --json');
  expect(demo.textContent).toContain('env: LOG');
  expect(demo.textContent).toContain('Enabled');
  expect(call).toHaveBeenCalledWith('inventory.get', { profileId: 'prf_default', repoPath: repo });
  const matrix = screen.getByRole('table', { name: 'Visible to' });
  const row = within(matrix).getByRole('rowheader', { name: /shared/ }).closest('tr') as HTMLElement;
  expect([...row.querySelectorAll('td')].map((td) => td.textContent)).toEqual(['No', 'Yes', 'Yes', 'Yes']);
  expect(within(screen.getByRole('list', { name: 'Gemini CLI scan problems' })).getByText(/timed out/)).toBeTruthy();
  // FR-904: nothing to install, enable, disable or sync.
  for (const button of screen.getAllByRole('button')) {
    expect(button.textContent).not.toMatch(/install|enable|disable|sync|remove/i);
  }
});

it('scans and merges the snapshots of its own operation', async () => {
  const { inventory, call } = setup([]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Scan' }));
  expect(call).toHaveBeenCalledWith('inventory.scan', { profileId: 'prf_default', repoPath: repo });
  expect(screen.getByRole('status').textContent).toContain('Scanning');
  inventory.set({ 'claude:prf_default': { operationId: 'op_other', snapshot: snap('claude') } });
  inventory.set({
    'claude:prf_default': { operationId: 'op_9', snapshot: snap('claude') },
    'codex:prf_default': { operationId: 'op_9', snapshot: snap('codex') },
    'gemini:prf_default': { operationId: 'op_9', snapshot: snap('gemini') },
    'agy:prf_default': { operationId: 'op_9', snapshot: snap('agy') },
  });
  expect(await screen.findByRole('region', { name: 'Antigravity CLI' })).toBeTruthy();
  await waitFor(() => expect(screen.queryByRole('status')).toBeNull());
});

it('runs MCP health checks only after the notice and a real click (FR-902)', async () => {
  const { call } = setup([]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Check MCP servers…' }));
  expect(screen.getByText(MCP_NOTICE)).toBeTruthy();
  const start = screen.getByRole('button', { name: 'Start servers and check' });
  await fireEvent.click(start);
  expect(call).not.toHaveBeenCalledWith('inventory.scan', expect.anything());
  userClick.trusted = true;
  await fireEvent.click(start);
  expect(call).toHaveBeenCalledWith('inventory.scan', { profileId: 'prf_default', repoPath: repo, includeHealthChecks: true });
});
