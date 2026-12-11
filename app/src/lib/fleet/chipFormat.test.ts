// U-05: chip text, timers, ticker and provenance formatting (node environment).
import { afterEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import type { StateClaimRecord, StateInfo, StateName } from '../protocol/generated';
import {
  chipAriaLabel,
  chipText,
  formatElapsed,
  provenanceLines,
  spokenElapsed,
  stateKind,
} from './chip';
import { createTicker } from './ticker';

const at = (h: number, m: number, s: number) => new Date(2026, 11, 11, h, m, s).getTime();

describe('chip text (FR-202, FR-204)', () => {
  const cases: [StateInfo, string][] = [
    [{ state: 'starting', source: 'process', since: 0, seen: true }, 'Starting · process'],
    [{ state: 'working', source: 'osc7501', since: 0, seen: true }, 'Working · osc7501'],
    [
      { state: 'needsYou', needsYouKind: 'permission', source: 'hook', since: 0, seen: false },
      'Needs you · permission · hook',
    ],
    [
      { state: 'needsYou', needsYouKind: 'question', source: 'bell', since: 0, seen: false },
      'Needs you · question · bell',
    ],
    [
      { state: 'needsYou', needsYouKind: 'auth', source: 'osc7501', since: 0, seen: false },
      'Needs you · sign-in · osc7501',
    ],
    [{ state: 'idle', source: 'user', since: 0, seen: true }, 'Idle · user'],
    [{ state: 'done', source: 'status_cmd', since: 0, seen: false }, 'Done · status_cmd'],
    [
      { state: 'error', errorKind: 'rate_limit', source: 'hook', since: 0, seen: false },
      'Error · rate limit · hook',
    ],
    [{ state: 'unknown', source: 'heuristic', since: 0, seen: true }, 'Unknown · heuristic'],
    [{ state: 'exited', source: 'process', since: 0, seen: true }, 'Exited · process'],
    [{ state: 'working', source: 'app_server', since: 0, seen: true }, 'Working · app-server'],
  ];
  it.each(cases)('%o → %s', (state, text) => {
    expect(chipText(state)).toBe(text);
  });

  it('covers every 06 state', () => {
    const all: StateName[] = [
      'starting',
      'working',
      'needsYou',
      'idle',
      'done',
      'error',
      'unknown',
      'exited',
    ];
    expect([...new Set(cases.map(([s]) => s.state))].sort()).toEqual([...all].sort());
    expect(stateKind({ state: 'idle', needsYouKind: 'question' })).toBeNull();
  });

  it('builds the 09 §10 aria-label', () => {
    const s: StateInfo = {
      state: 'needsYou',
      needsYouKind: 'permission',
      source: 'hook',
      since: 1000,
      seen: false,
    };
    expect(chipAriaLabel(s, 43_000)).toBe('Needs you: permission, from hook, 42 seconds');
    expect(
      chipAriaLabel({ state: 'done', source: 'hook', since: 0, seen: false, stale: true }, 61_000),
    ).toBe('Done, from hook, 1 minute 1 second, stale, unseen');
  });
});

describe('timers', () => {
  it.each([
    [0, '0:00', '0 seconds'],
    [999, '0:00', '0 seconds'],
    [42_000, '0:42', '42 seconds'],
    [130_000, '2:10', '2 minutes 10 seconds'],
    [3_599_000, '59:59', '59 minutes 59 seconds'],
    [3_600_000, '1h 00m', '1 hour'],
    [3_900_000, '1h 05m', '1 hour 5 minutes'],
    [90_000_000, '1d 1h', '1 day 1 hour'],
    [-5_000, '0:00', '0 seconds'],
  ])('%i ms → %s / %s', (ms, short, spoken) => {
    expect(formatElapsed(ms)).toBe(short);
    expect(spokenElapsed(ms)).toBe(spoken);
  });
});

describe('shared ticker (09 §12)', () => {
  afterEach(() => vi.useRealTimers());

  it('ticks once per second only while subscribed', () => {
    vi.useFakeTimers();
    vi.setSystemTime(10_000);
    const ticker = createTicker();
    const seen: number[] = [];
    const stop = ticker.subscribe((v) => seen.push(v));
    vi.advanceTimersByTime(3000);
    expect(seen).toEqual([10_000, 11_000, 12_000, 13_000]);
    stop();
    expect(vi.getTimerCount()).toBe(0);
    vi.advanceTimersByTime(5000);
    expect(seen).toHaveLength(4);
    expect(get(ticker)).toBe(18_000);
  });
});

describe('provenance (FR-204)', () => {
  const claim = (
    t: number,
    source: StateClaimRecord['source'],
    state: StateClaimRecord['state'],
    extra: Partial<StateClaimRecord> = {},
  ): StateClaimRecord => ({ at: t, source, state, accepted: true, ...extra });

  it('shows the last 5 claims newest first with source, time and detail', () => {
    const history = [
      claim(at(14, 0, 1), 'process', 'starting'),
      claim(at(14, 0, 5), 'osc7501', 'working'),
      claim(at(14, 2, 11), 'hook', 'needsYou', {
        needsYouKind: 'permission',
        detail: 'PermissionRequest',
      }),
      claim(at(14, 1, 0), 'heuristic', 'working', { accepted: false }),
      claim(at(14, 0, 30), 'bell', 'needsYou', { needsYouKind: 'question' }),
      claim(at(14, 0, 3), 'title', 'working'),
    ];
    expect(provenanceLines(history)).toEqual([
      '14:02:11 hook PermissionRequest → Needs you (permission)',
      '14:01:00 heuristic → Working (not applied)',
      '14:00:30 bell → Needs you (question)',
      '14:00:05 osc7501 → Working',
      '14:00:03 title → Working',
    ]);
    expect(provenanceLines([])).toEqual([]);
  });
});
