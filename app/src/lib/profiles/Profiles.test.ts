// @vitest-environment jsdom

import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import Profiles from './Profiles.svelte';
import type { rpc } from '../rpc';

it('edits profile labels and confirms deletion without removing CLI files', async () => {
  const profile = { profileId: 'prf_work', name: 'Work', color: '#227799', isDefault: false, createdAt: 1 };
  const call = vi.fn(async (method: string) => {
    if (method === 'profile.list') return { profiles: [profile] };
    if (method === 'profile.update') return { profile: { ...profile, name: 'Studio' } };
    return {};
  });
  render(Profiles, { props: { call: call as unknown as typeof rpc, onlaunch: vi.fn() } });
  await fireEvent.click(await screen.findByRole('button', { name: 'Edit Work' }));
  const form = screen.getByRole('form', { name: 'Edit profile' });
  await fireEvent.input(within(form).getByLabelText('Profile name'), { target: { value: 'Studio' } });
  await fireEvent.click(within(form).getByRole('button', { name: 'Save profile' }));
  expect(await screen.findByRole('heading', { name: 'Studio' })).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Delete Studio' }));
  expect(call).not.toHaveBeenCalledWith('profile.delete', expect.anything());
  await fireEvent.click(screen.getByRole('button', { name: 'Confirm delete' }));
  expect(call).toHaveBeenCalledWith('profile.delete', { profileId: 'prf_work', deleteDirs: false });
});

it('does not open a sign-in pane from an untrusted event', async () => {
  const call = vi.fn(async () => ({ profiles: [{ profileId: 'prf_default', name: 'Default', color: '#888888', isDefault: true, createdAt: 0 }] }));
  render(Profiles, { props: { call: call as unknown as typeof rpc, onlaunch: vi.fn() } });
  await fireEvent.input(screen.getByLabelText('Working folder for sign-in panes'), { target: { value: 'C:\\work' } });
  await fireEvent.click(await screen.findByRole('button', { name: 'Open Claude Code to sign in' }));
  expect(call).toHaveBeenCalledTimes(1);
});

it('shows each agent\'s sign-in state from the CLI status check, never an email', async () => {
  const profile = { profileId: 'prf_work', name: 'Work', color: '#227799', isDefault: false, createdAt: 1 };
  const call = vi.fn(async (method: string) => {
    if (method === 'profile.authStatus') {
      return { profileId: 'prf_work', statuses: [
        { agent: 'claude', state: 'signed_in', method: 'claude.ai' },
        { agent: 'codex', state: 'signed_out' },
        { agent: 'gemini', state: 'unknown', note: 'Gemini CLI has no sign-in status command; open it to check.' },
        { agent: 'agy', state: 'unknown', note: 'n/a' },
      ] };
    }
    return { profiles: [profile] };
  });
  render(Profiles, { props: { call: call as unknown as typeof rpc, onlaunch: vi.fn() } });
  await fireEvent.click(await screen.findByRole('button', { name: 'Check sign-in status' }));
  const list = await screen.findByRole('list', { name: 'Sign-in status for Work' });
  expect(call).toHaveBeenCalledWith('profile.authStatus', { profileId: 'prf_work' });
  expect(within(list).getByText('Signed in').textContent).toBe('Signed in');
  expect(within(list).getByText('Not signed in')).toBeTruthy();
  expect(within(list).getAllByRole('listitem')).toHaveLength(3);
});

it('saves and clears an Antigravity credentials file path, and shows that profile as its own account', async () => {
  const profile = { profileId: 'prf_cloud', name: 'Cloud', color: '#227799', isDefault: false, createdAt: 1, agyAdcFile: 'C:\\keys\\adc.json' };
  const call = vi.fn(async (method: string) => method === 'profile.list' ? { profiles: [profile] } : { profile: { ...profile, agyAdcFile: undefined } });
  render(Profiles, { props: { call: call as unknown as typeof rpc, onlaunch: vi.fn() } });
  expect(await screen.findByText(/runs as its own account through this profile/)).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Edit Cloud' }));
  const form = screen.getByRole('form', { name: 'Edit profile' });
  const field = within(form).getByLabelText(/Antigravity CLI credentials file/) as HTMLInputElement;
  expect(field.value).toBe('C:\\keys\\adc.json');
  await fireEvent.input(field, { target: { value: '' } });
  await fireEvent.click(within(form).getByRole('button', { name: 'Save profile' }));
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('profile.update', expect.objectContaining({ profileId: 'prf_cloud', agyAdcFile: '' })));
});
