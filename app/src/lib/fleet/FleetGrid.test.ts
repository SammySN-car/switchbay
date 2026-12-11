// @vitest-environment jsdom
import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { createLayoutStore } from '../layout/layout';
import { session } from '../layout/fixtures';
import { agentProfileKey, createStores } from '../stores';
import FleetGrid from './FleetGrid.svelte';

vi.mock('../term/transport', () => ({
  attachTerminal: vi.fn(async (_params, receive) => {
    receive({ kind: 'snapshot', seq: 7, bytes: new TextEncoder().encode('terminal preview') });
    return { close: vi.fn(async () => {}) };
  }),
}));

function setup() {
  const stores = createStores();
  const layout = createLayoutStore();
  const shop = 'C:\\src\\shop';
  const docs = 'D:\\src\\docs';
  stores.sessions.set({
    b: session('b', { state: 'working' }, {
      name: 'Bravo', agent: 'codex', repoRoot: shop, agentVersion: '0.174.0',
      branch: 'main', dirtyCount: 2, lastActivityAt: 20,
    }),
    a: session('a', { state: 'needsYou', needsYouKind: 'permission' }, {
      name: 'Alpha', repoRoot: docs, profileId: 'prf_work', lastActivityAt: 10,
    }),
  });
  stores.quota.set({
    [agentProfileKey('codex', 'prf_default')]: {
      agent: 'codex', profileId: 'prf_default', source: 'codex_app_server', status: 'ok',
      windows: [{ id: '5h', usedPercent: 22 }],
    },
  });
  stores.timelines.set({
    b: [{
      eventId: 1, sessionId: 'b', at: 20, kind: 'session_start', source: 'process',
      summary: 'Started the build',
    }],
  });
  render(FleetGrid, {
    sessions: stores.sessions, quotas: stores.quota, timelines: stores.timelines, layout,
    native: true,
  });
  return { layout, stores };
}

function cards() {
  return within(screen.getByRole('list', { name: 'Fleet' }))
    .getAllByRole('button', { pressed: false })
    .map((button) => button.getAttribute('aria-label'));
}

describe('Fleet grid', () => {
  it('shows metadata, quota and the last timeline event on the card', async () => {
    setup();
    expect(cards()).toEqual(['Alpha, Needs you: permission', 'Bravo, Working']);
    expect(screen.getByText('Codex 0.174.0')).toBeTruthy();
    expect(screen.getByText('main · 2 changed')).toBeTruthy();
    expect(screen.getByText('Started the build')).toBeTruthy();
    expect(screen.getByRole('meter', { name: '5h quota used' }).getAttribute('value')).toBe('22');
    expect((await screen.findAllByText('terminal preview')).length).toBe(2);
  });

  it('sorts by last activity and name, filters all four fields, and groups by repository', async () => {
    setup();
    await fireEvent.change(screen.getByLabelText('Sort'), { target: { value: 'activity' } });
    expect(cards()[0]).toBe('Bravo, Working');
    await fireEvent.change(screen.getByLabelText('Sort'), { target: { value: 'name' } });
    expect(cards()[0]).toBe('Alpha, Needs you: permission');
    for (const [label, value] of [
      ['Agent', 'codex'], ['Profile', 'prf_default'],
      ['Repository', 'C:\\src\\shop'], ['State', 'working'],
    ]) {
      const filter = screen.getByLabelText(label);
      await fireEvent.change(filter, { target: { value } });
      expect(cards()).toEqual(['Bravo, Working']);
      await fireEvent.change(filter, { target: { value: '' } });
    }
    await fireEvent.change(screen.getByLabelText('Group'), { target: { value: 'repo' } });
    expect(screen.getByRole('heading', { name: 'shop' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'docs' })).toBeTruthy();
  });

  it('exposes a named card and supports keyboard split selection and open', async () => {
    const { layout } = setup();
    const alpha = within(screen.getByRole('article', { name: 'Alpha' })).getByRole('button', { name: /Alpha, Needs you/ });
    await fireEvent.keyDown(alpha, { key: ' ' });
    expect(get(layout).split).toEqual(['a']);
    expect(alpha.getAttribute('aria-pressed')).toBe('true');
    await fireEvent.keyDown(alpha, { key: 'Enter' });
    expect(get(layout)).toMatchObject({ mode: 'focus', focused: 'a' });
  });
});
