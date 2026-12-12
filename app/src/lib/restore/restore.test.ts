// @vitest-environment jsdom
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { writable } from 'svelte/store';
import type { rpc } from '../rpc';
import { session } from '../layout/fixtures';
import Banner from './Banner.svelte';

const userClick = vi.hoisted(() => ({ trusted: false }));
vi.mock('../inbox/gesture', () => ({
  gestureAt: (event: MouseEvent) => userClick.trusted && event.type === 'click' ? event.timeStamp : undefined,
}));

function setup() {
  userClick.trusted = false;
  const lost = {
    live: false, resumable: true, currentRunId: 'run_before',
    exit: { at: 1, reason: 'daemon_lost' as const, code: null },
  };
  const sessionList = writable({
    a: session('a', { state: 'exited' }, { ...lost, name: 'Checkout work' }),
    b: session('b', { state: 'exited' }, { ...lost, name: 'Review work', resumable: false }),
    c: session('c', { state: 'exited' }, { ...lost, name: 'Stopped normally', exit: { ...lost.exit, reason: 'exited' } }),
  });
  const resumed = session('a', { state: 'starting' }, { currentRunId: 'run_after' });
  const call = vi.fn(async () => ({ session: resumed }));
  const onresume = vi.fn();
  render(Banner, { props: { sessions: sessionList, call: call as typeof rpc, onresume } });
  return { call, onresume, resumed };
}

it('lists daemon-lost sessions, disables unavailable resumes and dismisses without a request', async () => {
  const { call } = setup();
  expect(screen.getByText('Checkout work')).toBeTruthy();
  expect(screen.getByText('Review work')).toBeTruthy();
  expect(screen.queryByText('Stopped normally')).toBeNull();
  expect(screen.getAllByRole('button', { name: /Resume/ })).toHaveLength(1);
  expect(call).not.toHaveBeenCalled();
  await fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  expect(screen.queryByRole('region', { name: 'Restore sessions' })).toBeNull();
  expect(call).not.toHaveBeenCalled();
});

it('resumes only the selected session after a trusted click', async () => {
  const { call, onresume, resumed } = setup();
  const button = screen.getByRole('button', { name: 'Resume Checkout work' });
  await fireEvent.click(button);
  expect(call).not.toHaveBeenCalled();
  userClick.trusted = true;
  await fireEvent.click(button);
  await waitFor(() => expect(onresume).toHaveBeenCalledWith(resumed));
  expect(call).toHaveBeenCalledExactlyOnceWith('session.resume', { sessionId: 'a', size: { cols: 120, rows: 30 } });
  expect(screen.queryByText('Checkout work')).toBeNull();
  expect(screen.getByText('Review work')).toBeTruthy();
});
