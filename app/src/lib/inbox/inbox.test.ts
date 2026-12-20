// @vitest-environment jsdom
import { createEvent, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { createStores } from '../stores';
import { session } from '../layout/fixtures';
import type { Approval } from '../protocol/generated';
import type { rpc } from '../rpc';
import Inbox from './Inbox.svelte';

// jsdom dispatches untrusted events. The production trust check is tested independently below.
vi.mock('./gesture', () => ({
  gestureAt: vi.fn((event: Event) => Math.floor(event.timeStamp)),
}));

let request: Approval;

beforeEach(() => {
  vi.useFakeTimers();
  request = {
    approvalId: 'apr_01', sessionId: 'ses_01', agent: 'claude', channel: 'claude_hook',
    kind: 'command', toolName: 'Bash', status: 'pending', createdAt: Date.now(),
    expiresAt: Date.now() + 20_000,
    options: ['allow_once', 'allow_session', 'deny', 'deny_with_message', 'cancel_turn', 'answer_in_pane'],
    input: { command: 'pnpm test <img src=x onerror=alert(1)>' },
  };
});

afterEach(() => vi.useRealTimers());

function setup(card: Approval = request) {
  const stores = createStores();
  stores.approvals.set({ [card.approvalId]: card });
  const jump = vi.fn();
  const call = vi.fn(async (method: string) => {
    if (method === 'approval.respond') return { approval: { ...card, status: 'allowed' } };
    if (method === 'approval.history') return { approvals: [{ ...card, status: 'denied', resolvedAt: Date.now() }] };
    return { approvals: [] };
  });
  render(Inbox, { props: { stores, onjump: jump, call: call as typeof rpc } });
  const captured = () => call.mock.calls.filter(([method]) => method === 'approval.respond');
  return { stores, jump, call, captured };
}

async function arm() {
  await vi.advanceTimersByTimeAsync(401);
  await tick();
}

it('ignores a stray key during arming, then uses the focused key event timestamp', async () => {
  const { captured } = setup();
  const heading = screen.getByRole('button', { name: /Claude.*Bash/ });
  heading.focus();
  await fireEvent.keyDown(heading, { key: 'a' });
  expect(captured()).toEqual([]);
  await arm();
  await fireEvent.keyDown(heading, { key: 'a', repeat: true });
  await fireEvent.keyDown(document.body, { key: 'a' });
  expect(captured()).toEqual([]);
  const key = createEvent.keyDown(heading, { key: 'a' });
  await fireEvent(heading, key);
  expect(captured()).toEqual([['approval.respond', {
    approvalId: request.approvalId, option: 'allow_once', gestureAt: Math.floor(key.timeStamp),
  }]]);
});

it('clicks before arming are ignored and a later click carries that event’s timestamp', async () => {
  const { captured } = setup();
  expect(document.querySelector('article img')).toBeNull();
  const button = screen.getByRole('button', { name: 'Deny' });
  await fireEvent.click(button);
  expect(captured()).toEqual([]);
  await arm();
  const click = createEvent.click(button);
  await fireEvent(button, click);
  expect(captured()).toEqual([['approval.respond', {
    approvalId: request.approvalId, option: 'deny', gestureAt: Math.floor(click.timeStamp),
  }]]);
});

it('timers and streamed card updates never call approval.respond', async () => {
  const { captured, stores } = setup();
  await arm();
  stores.approvals.set({ [request.approvalId]: { ...request, reason: 'updated hook' } });
  await vi.advanceTimersByTimeAsync(21_000);
  await tick();
  expect(screen.getByText('Switchbay timed out; answer in the pane')).toBeTruthy();
  expect(captured()).toEqual([]);
});

it('answer-in-pane is the only action for an alert-only request', async () => {
  const { jump, captured } = setup({ ...request, channel: 'alert_only', agent: 'agy' });
  await arm();
  expect(screen.queryByRole('button', { name: /Allow/ })).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Answer in pane' }));
  expect(jump).toHaveBeenCalledWith(request.sessionId);
  expect(captured()).toEqual([]);
});

it('closes a resolved-elsewhere card and shows history filters', async () => {
  const { stores, call, captured } = setup();
  stores.approvals.set({ [request.approvalId]: { ...request, status: 'answered_in_pane' } });
  await tick();
  expect(screen.queryByRole('button', { name: 'Allow once' })).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'History' }));
  await tick();
  expect(call).toHaveBeenCalledWith('approval.history', { limit: 100 });
  expect(screen.getByLabelText('Filter by agent')).toBeTruthy();
  expect(screen.getByRole('cell', { name: 'Denied' })).toBeTruthy();
  expect(captured()).toEqual([]);
});

it('reviews a wildcard session rule before enabling the explicit decision', async () => {
  const { captured } = setup({ ...request, suggestions: [{
    type: 'addRules', behavior: 'allow', rules: [{ toolName: 'Bash', ruleContent: 'pnpm test:*' }],
  }] });
  await arm();
  const button = screen.getByRole('button', { name: 'Allow for session' }) as HTMLButtonElement;
  expect(button.disabled).toBe(true);
  expect(screen.getByText('Bash(pnpm test:*)').tagName).toBe('STRONG');
  await fireEvent.click(screen.getByRole('button', { name: 'Review session rule' }));
  expect(captured()).toEqual([]);
  await fireEvent.click(button);
  expect(captured()).toHaveLength(1);
});

it('production gesture validation rejects synthetic and non-decision events', async () => {
  const { gestureAt } = await vi.importActual<typeof import('./gesture')>('./gesture');
  expect(gestureAt(new MouseEvent('click'))).toBeUndefined();
  expect(gestureAt({ type: 'pointermove', isTrusted: true, timeStamp: 21 } as MouseEvent)).toBeUndefined();
  const webViewTime = 123.45;
  expect(gestureAt({ type: 'click', isTrusted: true, timeStamp: webViewTime } as MouseEvent))
    .toBe(Math.floor(performance.timeOrigin + webViewTime));
  const epoch = 1_797_000_005_432;
  expect(gestureAt({ type: 'keydown', isTrusted: true, timeStamp: epoch, repeat: false } as KeyboardEvent))
    .toBe(epoch);
});

it('filters pending approvals by the profile of their session', async () => {
  const stores = createStores();
  const other = { ...request, approvalId: 'apr_02', sessionId: 'ses_02', toolName: 'Edit' };
  stores.approvals.set({ [request.approvalId]: request, [other.approvalId]: other });
  stores.sessions.set({
    ses_01: session('ses_01', { state: 'needsYou' }, { profileId: 'prf_default' }),
    ses_02: session('ses_02', { state: 'needsYou' }, { profileId: 'prf_work' }),
  });
  const call = vi.fn(async (method: string) => method === 'profile.list'
    ? { profiles: [{ profileId: 'prf_default', name: 'Default' }, { profileId: 'prf_work', name: 'Work' }] }
    : { approvals: [] });
  render(Inbox, { props: { stores, onjump: vi.fn(), call: call as typeof rpc } });
  await vi.advanceTimersByTimeAsync(1);
  expect(screen.getAllByRole('button', { name: /Claude/ }).length).toBeGreaterThanOrEqual(2);
  await fireEvent.change(screen.getByLabelText('Filter by profile'), { target: { value: 'prf_work' } });
  expect(screen.queryByRole('button', { name: /Claude.*Bash/ })).toBeNull();
  expect(screen.getByRole('button', { name: /Claude.*Edit/ })).toBeTruthy();
});
