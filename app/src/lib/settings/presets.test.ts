// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { rpc } from '../rpc';
import type { AgentInfo } from '../protocol/generated';
import Presets from './Presets.svelte';
import { type Preset } from './presets';

const opencode: Preset = {
  id: 'opencode', display_name: 'OpenCode', command: 'opencode', args: [], resume_args: ['--continue'],
  initial_prompt_args: [], env: {}, prompt_patterns: ['\\[y/N\\]\\s*$'], enabled: true,
};
const tool: Preset = { ...opencode, id: 'tool', display_name: 'My tool', command: 'C:\\tools\\tool.exe',
  resume_args: [], prompt_patterns: [], enabled: false };

function info(extra: Partial<AgentInfo>): AgentInfo {
  return { agent: 'generic', presetId: 'opencode', displayName: 'OpenCode', minVersion: '',
    supported: 'yes', capabilities: {}, capabilityText: {}, ...extra };
}

function setup(presets: Preset[], agents: AgentInfo[], reject?: string) {
  const call = vi.fn(async (method: string, params?: unknown): Promise<unknown> => {
    if (method === 'config.get') return { config: { generic: { presets } }, path: 'config.toml' };
    if (method === 'agents.list') return { agents };
    if (method === 'agents.refresh') {
      return { agents: agents.map((a) => ({ ...a, version: '2.4.1', capabilityText: { detection: 'OpenCode: 2.4.1' } })) };
    }
    if (method === 'config.set') {
      if (reject) throw reject;
      return { config: { generic: (params as { patch: { generic: unknown } }).patch.generic } };
    }
    throw new Error(method);
  });
  render(Presets, { props: { call: call as unknown as typeof rpc } });
  return call;
}

const saved = (call: ReturnType<typeof setup>) =>
  (call.mock.calls.find(([method]) => method === 'config.set')?.[1] as { patch: { generic: { presets: Preset[] } } })
    .patch.generic.presets;

it('lists presets with detection, broken versions and the status sources (FR-112)', async () => {
  setup([opencode, tool], [info({
    supported: 'degraded', path: 'C:\\bin\\opencode.exe',
    capabilityText: { detection: 'OpenCode: installed but --version fails', versionError: 'boom' },
  })]);
  const row = (await screen.findByRole('rowheader', { name: 'OpenCode' })).closest('tr')!;
  expect(row.textContent).toContain('installed but --version fails');
  expect(row.textContent).toContain('boom');
  expect(row.textContent).toContain('Resume');
  const other = screen.getByRole('rowheader', { name: 'My tool' }).closest('tr')!;
  expect(other.textContent).toContain('Disabled');
  expect(screen.getByText(/OSC 7501, OSC 9\/777 and labelled heuristics only/)).toBeTruthy();
  expect(screen.getByText(/after the daemon restarts/)).toBeTruthy();
});

it('adds a built-in preset by name only and saves the whole list', async () => {
  const call = setup([opencode], [info({ capabilityText: {} })]);
  const template = await screen.findByLabelText('Start from');
  const offered = within(template).getAllByRole('option').map((o) => o.textContent);
  expect(offered).not.toContain('OpenCode');
  expect(offered).toContain('Aider');
  await fireEvent.change(template, { target: { value: 'aider' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Add preset' }));
  const form = screen.getByRole('form', { name: 'New preset' });
  expect((within(form).getByLabelText('Command') as HTMLInputElement).value).toBe('aider');
  expect((within(form).getByLabelText('Arguments (one per line)') as HTMLTextAreaElement).value).toBe('');
  await fireEvent.click(within(form).getByRole('button', { name: 'Save preset' }));
  await waitFor(() => expect(call).toHaveBeenCalledWith('config.set', expect.anything()));
  expect(saved(call)).toEqual([opencode, {
    id: 'aider', display_name: 'Aider', command: 'aider', args: [], resume_args: [], initial_prompt_args: [],
    env: {}, prompt_patterns: [], enabled: true,
  }]);
  expect((await screen.findByRole('status')).textContent).toMatch(/after the daemon restarts/);
});

it('parses list fields and refuses bypass flags, duplicate ids and prompt args without {prompt}', async () => {
  const call = setup([opencode], []);
  await fireEvent.click(await screen.findByRole('button', { name: 'Add preset' }));
  const form = screen.getByRole('form', { name: 'New preset' });
  const set = (label: string, value: string) => fireEvent.input(within(form).getByLabelText(label), { target: { value } });
  const save = () => fireEvent.click(within(form).getByRole('button', { name: 'Save preset' }));
  await set('ID', 'OpenCode');
  await set('Command', 'oc');
  await save();
  expect((await screen.findByRole('alert')).textContent).toContain('already');
  await set('ID', 'oc');
  await set('Arguments (one per line)', '--model\nx\n--yolo');
  await save();
  expect(screen.getByRole('alert').textContent).toContain('--yolo');
  await set('Arguments (one per line)', '--model\n  x  \n');
  await set('Initial prompt arguments (one per line)', '--prompt');
  await save();
  expect(screen.getByRole('alert').textContent).toContain('{prompt}');
  await set('Initial prompt arguments (one per line)', '--prompt\n{prompt}');
  await set('Environment (NAME=value per line)', 'NOEQUALS');
  await save();
  expect(screen.getByRole('alert').textContent).toContain('NOEQUALS');
  await set('Environment (NAME=value per line)', 'OC_THEME=dark=ish');
  await set('Prompt patterns (one regex per line)', '(?i)^allow .*\\?$');
  expect(call.mock.calls.some(([method]) => method === 'config.set')).toBe(false);
  await save();
  await waitFor(() => expect(call).toHaveBeenCalledWith('config.set', expect.anything()));
  expect(saved(call)[1]).toEqual({
    id: 'oc', display_name: 'oc', command: 'oc', args: ['--model', 'x'], resume_args: [],
    initial_prompt_args: ['--prompt', '{prompt}'], env: { OC_THEME: 'dark=ish' },
    prompt_patterns: ['(?i)^allow .*\\?$'], enabled: true,
  });
});

it('shows the daemon rejection, refreshes detection and deletes only after confirming', async () => {
  const call = setup([opencode, tool], [info({})], '-32060: generic.presets[0].prompt_patterns contains an invalid regex pattern');
  const row = (await screen.findByRole('rowheader', { name: 'OpenCode' })).closest('tr')!;
  await fireEvent.click(screen.getByRole('button', { name: 'Check executables' }));
  await waitFor(() => expect(row.textContent).toContain('OpenCode: 2.4.1'));
  expect(call).toHaveBeenCalledWith('agents.refresh');

  await fireEvent.click(within(row).getByRole('checkbox', { name: 'Enable OpenCode' }));
  expect((await screen.findByRole('alert')).textContent).toContain('invalid regex');
  expect(saved(call)[0].enabled).toBe(false);

  call.mockClear();
  const other = screen.getByRole('rowheader', { name: 'My tool' }).closest('tr')!;
  await fireEvent.click(within(other).getByRole('button', { name: 'Delete My tool' }));
  expect(call.mock.calls.some(([method]) => method === 'config.set')).toBe(false);
  await fireEvent.click(screen.getByRole('button', { name: 'Keep' }));
  expect(call.mock.calls.some(([method]) => method === 'config.set')).toBe(false);
  await fireEvent.click(within(other).getByRole('button', { name: 'Delete My tool' }));
  await fireEvent.click(screen.getByRole('button', { name: 'Delete preset' }));
  await waitFor(() => expect(call).toHaveBeenCalledWith('config.set', expect.anything()));
  expect(saved(call).map((p) => p.id)).toEqual(['opencode']);
});

it('edits a preset in place', async () => {
  const call = setup([opencode], []);
  await fireEvent.click(await screen.findByRole('button', { name: 'Edit OpenCode' }));
  const form = screen.getByRole('form', { name: 'Edit preset' });
  expect((within(form).getByLabelText('Resume arguments (one per line)') as HTMLTextAreaElement).value).toBe('--continue');
  await fireEvent.input(within(form).getByLabelText('Display name'), { target: { value: 'OpenCode CLI' } });
  await fireEvent.click(within(form).getByRole('button', { name: 'Save preset' }));
  await waitFor(() => expect(call).toHaveBeenCalledWith('config.set', expect.anything()));
  expect(saved(call)).toEqual([{ ...opencode, display_name: 'OpenCode CLI' }]);
});
