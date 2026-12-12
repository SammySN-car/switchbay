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
