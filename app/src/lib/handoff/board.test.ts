// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import { get, writable } from 'svelte/store';
import { profilesById } from '../profiles/state';
import type { rpc } from '../rpc';
import type { Handoff, HandoffChainResult } from '../protocol/generated';
import { session } from '../layout/fixtures';
import Board from './Board.svelte';
import Chain from './Chain.svelte';

const userClick = vi.hoisted(() => ({ trusted: false }));
vi.mock('../inbox/gesture', () => ({
  gestureAt: (event: MouseEvent) => userClick.trusted && event.type === 'click' ? event.timeStamp : undefined,
}));

function handoff(id: string, extra: Partial<Handoff> = {}): Handoff {
  return {
    handoffId: id, sourceSessionId: 'a', sourceAgent: 'claude', targetAgent: 'codex', targetProfileId: 'prf_default',
    targetSessionId: 'b', reason: 'limit_hit', status: 'launched', worktreePath: 'C:\\src\\shop', dirtyCount: 0,
    packageDir: `C:\\src\\shop\\.switchbay\\handoffs\\${id}`, launchPrompt: '', summaryRequested: false,
    summaryCaptured: false, createdAt: 1_700_000_000_000, launchedAt: 1_700_000_000_100, ...extra,
  };
}

const chain: HandoffChainResult = {
  nodes: [
    { sessionId: 'a', agent: 'claude', profileId: 'prf_default', name: 'checkout', state: { state: 'idle', source: 'hook', since: 1, seen: true } },
    { sessionId: 'b', agent: 'codex', profileId: 'prf_default', name: 'review', state: { state: 'done', source: 'app_server', since: 1, seen: true } },
    { sessionId: 'a', agent: 'claude', profileId: 'prf_default', name: 'checkout', state: { state: 'working', source: 'hook', since: 2, seen: true } },
  ],
  edges: [
    { handoffId: 'hof_1', from: 'a', to: 'b', reason: 'limit_hit', at: 1 },
    { handoffId: 'hof_2', from: 'b', to: 'a', reason: 'resume_back', at: 2 },
  ],
};

function setup(list: Handoff[], sourceLive = false) {
  const handoffs = writable<Record<string, Handoff>>({});
  const sessions = writable({
    a: session('a', { state: 'exited' }, { name: 'checkout', live: sourceLive, resumable: true }),
    b: session('b', { state: 'done' }, { name: 'review', agent: 'codex' }),
  });
  const resumed = session('a', { state: 'starting' }, { name: 'checkout' });
  const call = vi.fn(async (method: string): Promise<unknown> => {
    if (method === 'handoff.list') return { handoffs: list };
    if (method === 'handoff.chain') return chain;
    if (method === 'handoff.get') return { handoff: list[0], packageMarkdown: '# Handoff hof_1' };
    if (method === 'handoff.resumeSource') return { session: resumed, handoff: handoff('hof_2', { reason: 'resume_back', sourceSessionId: 'b', sourceAgent: 'codex', targetAgent: 'claude', targetSessionId: 'a' }) };
    return { handoff: list[0] };
  });
  const onjump = vi.fn();
  const onresume = vi.fn();
  render(Board, { props: { handoffs, sessions, call: call as unknown as typeof rpc, onjump, onresume } });
  return { call, onjump, onresume, handoffs, resumed };
}

beforeEach(() => { userClick.trusted = false; });

it('lists handoffs with source, target, reason and status, and filters by status', async () => {
  setup([handoff('hof_1'), handoff('hof_0', { status: 'cancelled', reason: 'manual', createdAt: 1, launchedAt: undefined })]);
  const table = await screen.findByRole('table');
  const rows = within(table).getAllByRole('row').slice(1);
  expect(rows).toHaveLength(2);
  expect(rows[0].textContent).toContain('Claude · checkout → Codex · review');
  expect(rows[0].textContent).toContain('Limit hit');
  expect(rows[0].textContent).toContain('Launched');
  // A cancelled draft never handed the source off and never wrote a package.
  expect(within(rows[1]).queryByRole('button', { name: 'Resume source' })).toBeNull();
  expect(within(rows[1]).queryByRole('button', { name: 'Open package' })).toBeNull();
  expect(within(rows[1]).queryByRole('button', { name: 'Delete package' })).toBeNull();
  await fireEvent.change(screen.getByLabelText('Status'), { target: { value: 'cancelled' } });
  expect(within(screen.getByRole('table')).getAllByRole('row')).toHaveLength(2);
  expect(screen.getByRole('table').textContent).toContain('Cancelled');
});

it('resumes the source only on a trusted click, with a return package by default', async () => {
  const { call, onresume, handoffs, resumed } = setup([handoff('hof_1')]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Resume source' }));
  const panel = screen.getByRole('region', { name: 'Resume source' });
  expect((within(panel).getByRole('checkbox') as HTMLInputElement).checked).toBe(true);
  const go = within(panel).getByRole('button', { name: /^Resume / });
  await fireEvent.click(go);
  expect(call).not.toHaveBeenCalledWith('handoff.resumeSource', expect.anything());
  userClick.trusted = true;
  await fireEvent.click(go);
  expect(call).toHaveBeenCalledWith('handoff.resumeSource', {
    handoffId: 'hof_1', createReturnPackage: true, size: { cols: 120, rows: 30 },
  });
  await waitFor(() => expect(onresume).toHaveBeenCalledWith(resumed));
  let current: Record<string, Handoff> = {};
  handoffs.subscribe((value) => { current = value; })();
  expect(current.hof_2?.reason).toBe('resume_back');
});

it('asks for the dirty-tree confirmation and only then retries with confirmDirty', async () => {
  const { call } = setup([handoff('hof_1')]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Resume source' }));
  call.mockImplementationOnce(async () => { throw 'RPC error -32032: confirm the current uncommitted changes before resuming'; });
  userClick.trusted = true;
  const panel = screen.getByRole('region', { name: 'Resume source' });
  await fireEvent.click(within(panel).getByRole('button', { name: /^Resume / }));
  const confirm = await within(panel).findByRole('checkbox', { name: /uncommitted changes/ });
  const go = within(panel).getByRole('button', { name: /^Resume / }) as HTMLButtonElement;
  expect(go.disabled).toBe(true);
  await fireEvent.click(confirm);
  expect(go.disabled).toBe(false);
  await fireEvent.click(go);
  expect(call).toHaveBeenLastCalledWith('handoff.resumeSource', {
    handoffId: 'hof_1', createReturnPackage: true, size: { cols: 120, rows: 30 }, confirmDirty: true,
  });
});

it('does not offer resume while the source session is still running', async () => {
  setup([handoff('hof_1')], true);
  await screen.findByRole('table');
  expect(screen.queryByRole('button', { name: 'Resume source' })).toBeNull();
  expect(screen.getByRole('button', { name: 'Jump to target' })).toBeTruthy();
});

it('deletes package files only after a trusted confirm click and explains kept user files', async () => {
  const { call } = setup([handoff('hof_1')]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Delete package' }));
  const confirm = screen.getByRole('button', { name: 'Delete package files' });
  await fireEvent.click(confirm);
  expect(call).not.toHaveBeenCalledWith('handoff.deletePackage', expect.anything());
  userClick.trusted = true;
  call.mockImplementationOnce(async () => { throw 'RPC error -32031: Switchbay removed its files; the folder still holds files it did not write'; });
  await fireEvent.click(confirm);
  expect(call).toHaveBeenCalledWith('handoff.deletePackage', { handoffId: 'hof_1' });
  expect((await screen.findByRole('alert')).textContent).toContain('Files you added are still in the package folder');
});

it('opens the package read-only and cancels open drafts', async () => {
  const { call } = setup([handoff('hof_1'), handoff('hof_d', { status: 'draft', createdAt: 2, launchedAt: undefined })]);
  await fireEvent.click(await screen.findByRole('button', { name: 'Open package' }));
  expect((await screen.findByText('# Handoff hof_1')).tagName).toBe('PRE');
  await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(call).toHaveBeenCalledWith('handoff.cancel', { handoffId: 'hof_d' });
});

it('renders the chain in order with reasons between sessions', async () => {
  const call = vi.fn(async () => chain);
  const onjump = vi.fn();
  render(Chain, { props: { sessionId: 'b', call: call as unknown as typeof rpc, onjump } });
  const region = await screen.findByRole('region', { name: 'Handoff chain' });
  await waitFor(() => expect(within(region).getAllByRole('button')).toHaveLength(3));
  expect(call).toHaveBeenCalledWith('handoff.chain', { sessionId: 'b' });
  const text = region.textContent?.replace(/\s+/g, ' ') ?? '';
  expect(text).toMatch(/Claude \(checkout\).*limit hit.*Codex \(review\).*resume back.*Claude \(checkout\)/);
  await fireEvent.click(within(region).getAllByRole('button')[1]);
  expect(onjump).toHaveBeenCalledWith('b');
});

it('filters handoffs by the profile of the source session or the target', async () => {
  const { handoffs } = setup([
    handoff('hof_a'),
    handoff('hof_b', { sourceSessionId: 'b', targetProfileId: 'prf_work' }),
  ]);
  profilesById.set({
    prf_default: { profileId: 'prf_default', name: 'Default', color: '#888888', isDefault: true, createdAt: 0 },
    prf_work: { profileId: 'prf_work', name: 'Work', color: '#227799', isDefault: false, createdAt: 1 },
  });
  await waitFor(() => expect(Object.keys(get(handoffs))).toHaveLength(2));
  await waitFor(() => expect(document.querySelectorAll('[data-handoff-id]')).toHaveLength(2));
  await fireEvent.change(await screen.findByLabelText('Profile'), { target: { value: 'prf_work' } });
  await waitFor(() => expect(document.querySelectorAll('[data-handoff-id]')).toHaveLength(1));
  expect(document.querySelector('[data-handoff-id="hof_b"]')).toBeTruthy();
});
