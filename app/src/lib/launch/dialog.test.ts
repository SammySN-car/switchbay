// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { writable } from 'svelte/store';
import { expect, it, vi } from 'vitest';
import Dialog from './Dialog.svelte';
import { validateExtra } from './validation';
import type { AgentId, AgentInfo } from '../protocol/generated';
import type { rpc } from '../rpc';

function agent(id: AgentId, displayName: string): AgentInfo {
  return { agent: id, displayName, supported: 'yes', version: '1.2.3',
    minVersion: '1.0', capabilities: {}, capabilityText: {},
    launch: id === 'gemini' ? 'cmd' : 'direct' };
}

function setup() {
  const agents = [
    agent('gemini', 'Gemini CLI'), agent('agy', 'Antigravity CLI'),
    agent('codex', 'Codex'), agent('claude', 'Claude Code'),
  ];
  const call = vi.fn(async (method: string) => {
    if (method === 'agents.list') return { agents };
    if (method === 'profile.list') return { profiles: [
      { profileId: 'prf_default', name: 'Default', isDefault: true },
      { profileId: 'prf_other', name: 'Work', isDefault: false },
    ] };
    if (method === 'worktree.list') return { worktrees: [
      { path: 'C:\\fixture-linked', branch: 'topic', head: 'abc', isMain: false },
    ] };
    return { session: { sessionId: 'ses_new' } };
  });
  const complete = vi.fn();
  const browse = vi.fn(async () => 'C:\\fixture');
  render(Dialog, { props: {
    agents: writable(agents), recentFolders: ['C:\\recent'], call: call as typeof rpc,
    onclose: vi.fn(), onlaunch: complete, chooseFolder: browse,
  } });
  return { call, complete, browse };
}

it('orders Antigravity before Gemini and applies their launch rules', async () => {
  setup();
  const picker = await screen.findByLabelText('Agent');
  const choices = within(picker).getAllByRole('option');
  expect(choices.map((option) => (option as HTMLOptionElement).value))
    .toEqual(['claude', 'codex', 'agy', 'gemini']);
  await fireEvent.change(picker, { target: { value: 'agy' } });
  expect((screen.getByLabelText('Profile') as HTMLSelectElement).disabled).toBe(true);
  expect((screen.getByRole('option', { name: 'New worktree' }) as HTMLOptionElement).disabled).toBe(true);
  await fireEvent.change(picker, { target: { value: 'gemini' } });
  expect(screen.getByText(/personal Google accounts/)).toBeTruthy();
  expect((screen.getByLabelText('Profile') as HTMLSelectElement).disabled).toBe(false);
});

it('uses the folder picker, worktree and profile, and validates before launching', async () => {
  const { call, complete, browse } = setup();
  await fireEvent.change(await screen.findByLabelText('Agent'), { target: { value: 'gemini' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Browse…' }));
  expect(browse).toHaveBeenCalled();
  await fireEvent.change(screen.getByLabelText('Worktree'), { target: { value: 'existing' } });
  await screen.findByRole('option', { name: /topic/ });
  await fireEvent.change(screen.getByLabelText('Existing worktree'), { target: { value: 'C:\\fixture-linked' } });
  await fireEvent.change(screen.getByLabelText('Profile'), { target: { value: 'prf_other' } });
  const prompt = screen.getByLabelText('Initial prompt');
  await fireEvent.input(prompt, { target: { value: 'Read "this"' } });
  const launch = screen.getByRole('button', { name: 'Launch session' }) as HTMLButtonElement;
  expect(launch.disabled).toBe(true);
  await fireEvent.input(prompt, { target: { value: 'Run the unit tests.' } });
  const args = screen.getByLabelText('Extra arguments');
  await fireEvent.input(args, { target: { value: '--approval-mode=yolo' } });
  expect(launch.disabled).toBe(true);
  await fireEvent.input(args, { target: { value: '--approval-mode\nplan' } });
  await fireEvent.click(launch);
  await waitFor(() => expect(complete).toHaveBeenCalledWith({ sessionId: 'ses_new' }));
  expect(call).toHaveBeenCalledWith('session.launch', expect.objectContaining({
    agent: 'gemini', profileId: 'prf_other', initialPrompt: 'Run the unit tests.',
    cwd: 'C:\\fixture', extraArgs: ['--approval-mode', 'plan'],
    worktree: { mode: 'existing', path: 'C:\\fixture-linked' },
  }));
});

it('mirrors adapter rules for switch, list and value arguments', () => {
  expect(validateExtra('claude', ['--permission-mode', 'plan', '--debug', 'hooks'])).toBeNull();
  expect(validateExtra('claude', ['--permission-mode=auto'])).toBe('--permission-mode');
  expect(validateExtra('codex', ['-c', 'model_reasoning_effort=high'])).toBeNull();
  expect(validateExtra('codex', ['--ask-for-approval=never'])).toBe('--ask-for-approval');
  expect(validateExtra('codex', ['-c', "projects.'repo'.trust_level='trusted'"])).toBe('-c');
  expect(validateExtra('agy', ['--mode', 'accept-edits'])).toBeNull();
  expect(validateExtra('agy', ['--settings', 'other.json'])).toBe('--settings');
  expect(validateExtra('gemini', ['--extensions', 'one', 'two', '-s'])).toBeNull();
  expect(validateExtra('generic', ['--foo', 'positional'])).toBeNull();
  expect(validateExtra('generic', ['--yolo'])).toBe('--yolo');
});

it('starts from another session: same agent and folder, ready to pick a different profile', async () => {
  const agents = [agent('claude', 'Claude Code'), agent('codex', 'Codex')];
  const call = vi.fn(async (method: string) => method === 'agents.list' ? { agents }
    : { profiles: [{ profileId: 'prf_default', name: 'Default', isDefault: true }, { profileId: 'prf_other', name: 'Work', isDefault: false }] });
  render(Dialog, { props: {
    agents: writable(agents), recentFolders: [], call: call as typeof rpc, onclose: vi.fn(), onlaunch: vi.fn(),
    preset: { agent: 'codex', folder: 'C:\\src\\shop' },
  } });
  expect(((await screen.findByLabelText('Agent')) as HTMLSelectElement).value).toBe('codex');
  expect((screen.getByLabelText(/Folder/) as HTMLInputElement).value).toBe('C:\\src\\shop');
  expect(await screen.findByRole('option', { name: 'Work' })).toBeTruthy();
});

it('lets Antigravity run under a profile that has a credentials file, and only that', async () => {
  const agents = [agent('claude', 'Claude Code'), agent('agy', 'Antigravity CLI')];
  const call = vi.fn(async (method: string) => {
    if (method === 'agents.list') return { agents };
    if (method === 'profile.list') return { profiles: [
      { profileId: 'prf_default', name: 'Default', isDefault: true },
      { profileId: 'prf_cloud', name: 'Cloud', isDefault: false, agyAdcFile: 'C:\\keys\\adc.json' },
      { profileId: 'prf_plain', name: 'Plain', isDefault: false },
    ] };
    return { session: { sessionId: 'ses_new' } };
  });
  render(Dialog, { props: { agents: writable(agents), recentFolders: ['C:\\recent'], call: call as typeof rpc, onclose: vi.fn(), onlaunch: vi.fn(), preset: { agent: 'agy', folder: 'C:\\recent' } } });
  const select = (await screen.findByLabelText('Profile')) as HTMLSelectElement;
  await screen.findByRole('option', { name: 'Cloud' });
  expect(select.disabled).toBe(false);
  expect(screen.queryByRole('option', { name: 'Plain' })).toBeNull();
  await fireEvent.change(select, { target: { value: 'prf_cloud' } });
  await fireEvent.click(screen.getByRole('button', { name: /Launch|Start/ }));
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('session.launch', expect.objectContaining({ agent: 'agy', profileId: 'prf_cloud' })));
});
