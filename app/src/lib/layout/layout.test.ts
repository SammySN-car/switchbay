// U-04: layout state, sidebar grouping, fleet order and status bar text (node environment).
import { describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { createLayoutStore, DEFAULT_LAYOUT, MAX_SPLIT } from './layout';
import { groupSessions, leafName, sidebarOrder } from './sidebar';
import { sortSessions, STATE_GLYPH, STATE_PRIORITY } from './states';
import { clockTime, statusParts } from './status';
import { quotaLabel } from './quota';
import { session } from './fixtures';

describe('layout store (09 §3)', () => {
  it('opens focus, builds a split of at most 4 and persists ui.state "layout"', () => {
    const persist = vi.fn();
    const layout = createLayoutStore(persist);
    expect(get(layout)).toEqual(DEFAULT_LAYOUT);

    layout.focusSession('a');
    expect(get(layout)).toMatchObject({ mode: 'focus', focused: 'a', screen: 'fleet' });
    expect(persist).toHaveBeenLastCalledWith('layout', get(layout));

    for (const id of ['a', 'b', 'c', 'd', 'e']) layout.toggleSplit(id);
    expect(get(layout).split).toEqual(['a', 'b', 'c', 'd']);
    expect(get(layout).split).toHaveLength(MAX_SPLIT);
    layout.toggleSplit('b');
    expect(get(layout).split).toEqual(['a', 'c', 'd']);

    layout.setMode('split');
    expect(get(layout).mode).toBe('split');
    layout.setScreen('inbox');
    layout.setMode('grid');
    expect(get(layout)).toMatchObject({ mode: 'grid', screen: 'fleet' });
  });

  it('switching to split seeds it with the focused session', () => {
    const layout = createLayoutStore();
    layout.focusSession('x');
    layout.setMode('split');
    expect(get(layout).split).toEqual(['x']);
  });

  it('forgets removed sessions and falls back to grid', () => {
    const layout = createLayoutStore();
    layout.toggleSplit('a');
    layout.toggleSplit('b');
    layout.focusSession('a');
    layout.forgetSession('a');
    expect(get(layout)).toMatchObject({ mode: 'grid', focused: null, split: ['b'] });
  });

  it('restores a saved value and rejects invalid parts', () => {
    const layout = createLayoutStore();
    layout.restore({
      mode: 'split',
      screen: 'nope',
      focused: 7,
      split: ['a', 'a', 'b', 3, 'c', 'd', 'e'],
      collapsed: ['k'],
    });
    expect(get(layout)).toEqual({
      mode: 'split',
      screen: 'fleet',
      focused: null,
      split: ['a', 'b', 'c', 'd'],
      collapsed: ['k'],
    });
    layout.restore(null);
    expect(get(layout)).toEqual(DEFAULT_LAYOUT);
  });
});

describe('fleet order and sidebar groups', () => {
  it('sorts by state priority, then longest in state', () => {
    const sorted = sortSessions([
      session('idle', { state: 'idle' }),
      session('w-new', { state: 'working', since: 5000 }),
      session('needs', { state: 'needsYou', needsYouKind: 'permission' }),
      session('w-old', { state: 'working', since: 1000 }),
      session('exited', { state: 'exited' }),
      session('err', { state: 'error' }),
    ]);
    expect(sorted.map((s) => s.sessionId)).toEqual([
      'needs',
      'err',
      'w-old',
      'w-new',
      'idle',
      'exited',
    ]);
    expect(STATE_PRIORITY).toHaveLength(Object.keys(STATE_GLYPH).length);
  });

  it('groups by repo root (or cwd), case-insensitively, most urgent group first', () => {
    const groups = groupSessions([
      session('docs', { state: 'done' }, { repoRoot: 'C:\\src\\shop' }),
      session('tf', { state: 'idle' }, { repoRoot: 'C:\\src\\infra' }),
      session('loose', { state: 'working' }, { repoRoot: undefined, cwd: 'D:\\scratch\\' }),
      session('checkout', { state: 'needsYou' }, { repoRoot: 'c:\\SRC\\shop' }),
    ]);
    expect(groups.map((g) => [g.label, g.sessions.map((s) => s.sessionId)])).toEqual([
      ['shop', ['checkout', 'docs']],
      ['scratch', ['loose']],
      ['infra', ['tf']],
    ]);
    expect(sidebarOrder(groups, new Set([groups[1].key]))).toEqual(['checkout', 'docs', 'tf']);
    expect(leafName('C:\\src\\shop\\')).toBe('shop');
    expect(leafName('/home/u/repo')).toBe('repo');
  });
});

describe('status bar and quota placeholder (09 §2)', () => {
  it('formats the status bar parts', () => {
    const at = new Date(2026, 11, 11, 14, 1).getTime();
    const parts = statusParts(
      'ok',
      [
        session('a', { state: 'needsYou' }),
        session('b', { state: 'working' }),
        session('c', { state: 'exited' }, { live: false }),
      ],
      [
        {
          checkId: 'f1',
          profileId: 'prf_default',
          at: at - 60_000,
          baselineAt: 0,
          verdict: 'fail',
          filesChecked: 1,
          changes: [],
        },
        {
          checkId: 'f2',
          profileId: 'prf_default',
          at,
          baselineAt: 0,
          verdict: 'pass',
          filesChecked: 1,
          changes: [],
        },
      ],
    );
    expect(parts).toEqual(['daemon ok', '2 sessions', '1 needs you', 'footprint ok (14:01)']);
    expect(statusParts('lost', [session('a', { state: 'idle' })], [])).toEqual([
      'daemon not running',
      '1 session',
    ]);
    expect(clockTime(new Date(2026, 0, 1, 9, 5).getTime())).toBe('09:05');
  });

  it('labels quota entries', () => {
    expect(
      quotaLabel({
        agent: 'claude',
        profileId: 'work',
        status: 'ok',
        windows: [{ id: '5h', usedPercent: 77.6 }],
        source: 'statusline',
      } as never),
    ).toBe('Claude(work) 5h 78%');
    expect(
      quotaLabel({
        agent: 'agy',
        profileId: 'prf_default',
        status: 'unknown',
        windows: [],
        source: 'statusline',
      } as never),
    ).toBe('Antigravity quota unknown');
  });
});
