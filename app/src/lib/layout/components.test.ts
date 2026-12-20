// @vitest-environment jsdom
// U-04: main window layout components (09 §2–3) with @testing-library/svelte.
import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { get, writable } from 'svelte/store';
import Main from '../../routes/Main.svelte';
import { createStores } from '../stores';
import { createLayoutStore } from './layout';
import type { DaemonStatus } from './status';
import { session } from './fixtures';

function setup() {
  const stores = createStores();
  stores.sessions.set({
    checkout: session(
      'checkout',
      { state: 'needsYou', needsYouKind: 'permission' },
      { name: 'checkout-fix', agentVersion: '2.1.340' },
    ),
    tests: session('tests', { state: 'working' }, { name: 'api-tests', agent: 'codex' }),
    tf: session('tf', { state: 'idle' }, { name: 'terraform', repoRoot: 'C:\\src\\infra' }),
  });
  const persist = vi.fn();
  const layout = createLayoutStore(persist);
  const daemon = writable<DaemonStatus>('ok');
  const view = render(Main, { props: { stores, layout, daemon, version: '0.1.0' } });
  return { stores, layout, persist, daemon, view };
}

describe('main window (09 §2)', () => {
  it('shows and dismisses the Gemini consumer account notice', async () => {
    const { stores } = setup();
    const message = 'Google stopped serving Gemini CLI for personal Google accounts on 18 June 2026.';
    stores.notices.set([
      { seq: 1, code: 'unrelated', message: 'Background notice', level: 'info' },
      { seq: 2, code: 'gemini_consumer_login', sessionId: 'tests', message, level: 'info' },
    ]);
    await Promise.resolve();
    const banner = screen.getByRole('complementary', { name: 'Gemini CLI account notice' });
    expect(within(banner).getByText(message)).toBeTruthy();
    await fireEvent.click(within(banner).getByRole('button', { name: 'Dismiss' }));
    expect(screen.queryByText(message)).toBeNull();
    expect(get(stores.notices).map((notice) => notice.code)).toEqual(['unrelated']);
  });

  it('renders title bar, vendor quota, sidebar groups and status bar', () => {
    const { stores } = setup();
    const nav = screen.getByRole('navigation', { name: 'Screens' });
    expect(within(nav).getAllByRole('button').map((b) => b.textContent?.trim())).toEqual([
      'Fleet',
      'Inbox',
      'Handoffs',
      'Inventory',
      'Profiles',
    ]);
    expect(screen.getByRole('status', { name: 'Quota' }).textContent).toContain('Waiting for a Claude statusline sample');

    const sidebar = screen.getByRole('complementary', { name: 'Sessions' });
    const groups = within(sidebar).getAllByRole('button', { expanded: true });
    expect(groups.map((g) => g.textContent?.replace(/[▾▸]/g, '').trim())).toEqual([
      'shop',
      'infra',
    ]);
    // Glyph is hidden from screen readers; the label carries the state in text.
    const item = within(sidebar).getByRole('button', {
      name: 'checkout-fix, Needs you: permission',
    });
    expect(item.querySelector('[aria-hidden="true"]')?.textContent).toBe('●');

    const status = screen.getAllByRole('status').find((s) => s.tagName === 'FOOTER');
    expect(status?.textContent).toContain('daemon ok · 3 sessions · 1 needs you');
    expect(status?.textContent).toContain('v0.1.0');

    stores.quota.set({
      'claude:work': {
        agent: 'claude',
        profileId: 'work',
        status: 'warn',
        windows: [{ id: 'five_hour', usedPercent: 83 }],
        source: 'claude_statusline',
        observedAt: Date.now() - 125_000,
      },
    });
    return Promise.resolve().then(() => {
      const quota = screen.getByRole('status', { name: 'Quota' });
      expect(quota.textContent).toContain('Claude (work)');
      expect(quota.textContent).toContain('Near limit');
      expect(quota.textContent).toContain('5 h 83%');
      expect(quota.textContent).toContain('Claude statusline · 2 min ago');
    });
  });

  it('shows the pending approval count on the Inbox tab and switches screens', async () => {
    const { stores, layout } = setup();
    stores.approvals.set({
      a1: { approvalId: 'a1', sessionId: 'checkout', status: 'pending', createdAt: 1 } as never,
    });
    await Promise.resolve();
    // The visible digit is hidden from assistive tech; the accessible name carries the count.
    const inbox = screen.getByRole('button', { name: /^Inbox\s*, 1 pending$/ });
    expect(inbox.querySelector('.count[aria-hidden="true"]')?.textContent).toBe('1');
    await fireEvent.click(inbox);
    expect(get(layout).screen).toBe('inbox');
    expect(inbox.getAttribute('aria-current')).toBe('page');
    expect(screen.getByRole('heading', { name: 'Approval inbox' })).toBeTruthy();
  });

  it('collapses a sidebar group and updates the status bar when the daemon is lost', async () => {
    const { layout, daemon } = setup();
    const infra = screen.getByRole('button', { name: /infra/ });
    await fireEvent.click(infra);
    expect(get(layout).collapsed).toHaveLength(1);
    expect(infra.getAttribute('aria-expanded')).toBe('false');
    const sidebar = screen.getByRole('complementary', { name: 'Sessions' });
    expect(within(sidebar).queryByRole('button', { name: /terraform/ })).toBeNull();
    daemon.set('lost');
    await Promise.resolve();
    expect(document.querySelector('footer')?.textContent).toContain('daemon not running');
  });
});

describe('layouts (09 §3)', () => {
  it('grid is the default; cards are in fleet order', () => {
    setup();
    const grid = screen.getByRole('list', { name: 'Fleet' });
    const cards = within(grid).getAllByRole('button', { pressed: false });
    expect(cards.map((c) => c.getAttribute('aria-label'))).toEqual([
      'checkout-fix, Needs you: permission',
      'api-tests, Working',
      'terraform, Idle',
    ]);
  });

  it('double-click or Enter opens focus; sidebar click focuses too', async () => {
    const { layout, persist } = setup();
    const card = screen.getByRole('button', { name: 'api-tests, Working', pressed: false });
    await fireEvent.dblClick(card);
    expect(get(layout)).toMatchObject({ mode: 'focus', focused: 'tests' });
    expect(persist).toHaveBeenCalledWith('layout', expect.objectContaining({ mode: 'focus' }));
    const pane = screen.getByRole('region', { name: 'api-tests · Codex' });
    expect(pane.querySelector('[data-session-id="tests"]')).toBeTruthy();

    layout.setMode('grid');
    await Promise.resolve();
    await fireEvent.keyDown(screen.getByRole('button', { name: 'terraform, Idle', pressed: false }), {
      key: 'Enter',
    });
    expect(get(layout).focused).toBe('tf');

    const sidebar = screen.getByRole('complementary', { name: 'Sessions' });
    await fireEvent.click(within(sidebar).getByRole('button', { name: /checkout-fix/ }));
    expect(get(layout).focused).toBe('checkout');
    // The pane header carries the U-05 state chip with its source.
    expect(
      screen.getByRole('region', { name: 'checkout-fix · Claude 2.1.340' }).textContent,
    ).toContain('Needs you · permission · hook');
    expect(
      within(sidebar).getByRole('button', { name: /checkout-fix/ }).getAttribute('aria-current'),
    ).toBe('true');
  });

  it('Space selects up to four cards for split view', async () => {
    const { layout } = setup();
    const grid = screen.getByRole('list', { name: 'Fleet' });
    for (const name of ['checkout-fix, Needs you: permission', 'api-tests, Working']) {
      await fireEvent.keyDown(within(grid).getByRole('button', { name }), { key: ' ' });
    }
    expect(get(layout).split).toEqual(['checkout', 'tests']);
    expect(
      within(grid).getByRole('button', { name: 'api-tests, Working' }).getAttribute('aria-pressed'),
    ).toBe('true');

    await fireEvent.click(screen.getByRole('button', { name: 'Split' }));
    expect(screen.getByRole('button', { name: 'Split' }).getAttribute('aria-pressed')).toBe('true');
    const panes = screen.getAllByRole('region');
    expect(panes.map((p) => p.getAttribute('aria-label'))).toEqual([
      'checkout-fix · Claude 2.1.340',
      'api-tests · Codex',
    ]);
    expect(document.querySelector('.split-2')).toBeTruthy();
  });

  it('focus without a selection and split without panes show hints', async () => {
    const { layout } = setup();
    await fireEvent.click(screen.getByRole('button', { name: 'Focus' }));
    expect(screen.getByText('Select a session in the sidebar.')).toBeTruthy();
    layout.setMode('split');
    await Promise.resolve();
    expect(screen.getByText(/Select up to 4 sessions/)).toBeTruthy();
  });

  it('offers New in another profile for Claude, Codex and Gemini panes but not Antigravity', async () => {
    const { stores, layout } = setup();
    stores.sessions.update((all) => ({ ...all, ag: session('ag', { state: 'idle' }, { name: 'agy-one', agent: 'agy' }) }));
    layout.focusSession('checkout');
    await Promise.resolve();
    expect(screen.getAllByRole('button', { name: 'New in another profile' })).toHaveLength(1);
    layout.focusSession('ag');
    await Promise.resolve();
    expect(screen.queryByRole('button', { name: 'New in another profile' })).toBeNull();
  });
});
