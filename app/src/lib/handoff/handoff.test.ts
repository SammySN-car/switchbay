// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { session } from '../layout/fixtures';
import type { rpc } from '../rpc';
import Dialog from './Dialog.svelte';

function setup() {
  const handoff = { handoffId: 'hof_test', launchPrompt: 'Read the handoff.', dirtyCount: 2, status: 'draft' };
  const call = vi.fn(async (method: string) => {
    if (method === 'agents.list') return { agents: [{ agent: 'codex', displayName: 'Codex', supported: 'yes' }] };
    if (method === 'profile.list') return { profiles: [] };
    if (method === 'handoff.launch') return { handoff, targetSession: { sessionId: 'target' } };
    return { handoff, preview: '# Handoff preview' };
  });
  render(Dialog, { props: { source: session('source', { state: 'done' }), call: call as typeof rpc,
    onclose: vi.fn(), onlaunch: vi.fn() } });
  return call;
}

it('previews the package, validates edits and requires dirty confirmation and a trusted launch click', async () => {
  const call = setup();
  await screen.findByDisplayValue('# Handoff preview');
  const launch = screen.getByRole('button', { name: 'Launch handoff' }) as HTMLButtonElement;
  expect(launch.disabled).toBe(true);
  await fireEvent.click(screen.getByLabelText(/2 uncommitted/));
  const prompt = screen.getByLabelText('Launch prompt');
  await fireEvent.input(prompt, { target: { value: 'Run & exit' } });
  expect(launch.disabled).toBe(true);
  await fireEvent.input(prompt, { target: { value: 'Read the handoff.' } });
  expect(launch.disabled).toBe(false);
  await fireEvent.click(launch);
  expect(call.mock.calls.some(([method]) => method === 'handoff.launch')).toBe(false);
});

it('cancels the draft through the handoff API', async () => {
  const call = setup();
  await screen.findByDisplayValue('# Handoff preview');
  await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  expect(call).toHaveBeenCalledWith('handoff.cancel', { handoffId: 'hof_test' });
});
