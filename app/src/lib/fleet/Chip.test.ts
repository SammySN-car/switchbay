// @vitest-environment jsdom
// U-05: Chip.svelte for every state, provenance tooltip and live timer (fake timers).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import type { StateClaimRecord, StateInfo, StateName } from '../protocol/generated';
import Chip from './Chip.svelte';
import { createTicker } from './ticker';

const T0 = new Date(2026, 11, 11, 14, 2, 11).getTime();

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(T0);
});
afterEach(() => vi.useRealTimers());

function renderChip(state: StateInfo, history: StateClaimRecord[] = []) {
  const now = createTicker();
  return render(Chip, { props: { info: state, history, now, id: "c1" } });
}

const glyphs: [StateName, string, Partial<StateInfo>, string][] = [
  ['starting', '·', { source: 'process' }, 'Starting · process'],
  ['working', '◐', { source: 'osc7501' }, 'Working · osc7501'],
  ['needsYou', '●', { needsYouKind: 'permission', source: 'hook' }, 'Needs you · permission · hook'],
  ['idle', '○', { source: 'user' }, 'Idle · user'],
  ['done', '✓', { source: 'status_cmd', seen: false }, 'Done · status_cmd'],
  ['error', '!', { errorKind: 'api', source: 'hook' }, 'Error · api · hook'],
  ['unknown', '?', { source: 'heuristic' }, 'Unknown · heuristic'],
  ['exited', '×', { source: 'process' }, 'Exited · process'],
];

describe('Chip (FR-202..204)', () => {
  it.each(glyphs)('%s shows glyph %s, source and timer', (state, glyph, extra, text) => {
    const { container } = renderChip({
      state,
      since: T0 - 42_000,
      seen: true,
      source: 'hook',
      ...extra,
    } as StateInfo);
    const chip = container.querySelector('.chip') as HTMLElement;
    expect(chip.classList.contains(`state-${state}`)).toBe(true);
    expect(chip.querySelector('.glyph')?.textContent).toBe(glyph);
    expect(chip.querySelector('.glyph')?.getAttribute('aria-hidden')).toBe('true');
    expect(chip.querySelector('.text')?.textContent).toBe(text);
    expect(chip.querySelector('.timer')?.textContent).toBe('0:42');
    expect(screen.getByRole('button', { name: `${text} 0:42` })).toBe(chip);
    expect(container.querySelector('#c1-spoken')?.textContent).toMatch(/, 42 seconds/);
  });

  it('marks unseen Done bold and seen Done normal (FR-203)', () => {
    const unseen = renderChip({ state: 'done', source: 'hook', since: T0, seen: false });
    expect(unseen.container.querySelector('.chip')?.classList.contains('unseen')).toBe(true);
    unseen.unmount();
    const seen = renderChip({ state: 'done', source: 'hook', since: T0, seen: true });
    expect(seen.container.querySelector('.chip')?.classList.contains('unseen')).toBe(false);
  });

  it('shows the stale badge (06 §6)', () => {
    const { container } = renderChip({
      state: 'working',
      source: 'hook',
      since: T0 - 200_000,
      seen: true,
      stale: true,
    });
    expect(container.querySelector('.badge')?.textContent).toBe('stale');
    expect(container.querySelector('#c1-spoken')?.textContent).toBe(
      'Working, from hook, 3 minutes 20 seconds, stale',
    );
  });

  it('advances the timer once per second from the shared ticker', async () => {
    const { container } = renderChip({
      state: 'needsYou',
      needsYouKind: 'question',
      source: 'bell',
      since: T0 - 58_000,
      seen: false,
    });
    const timer = () => container.querySelector('.timer')?.textContent;
    expect(timer()).toBe('0:58');
    await vi.advanceTimersByTimeAsync(1000);
    expect(timer()).toBe('0:59');
    await vi.advanceTimersByTimeAsync(1000);
    expect(timer()).toBe('1:00');
    await vi.advanceTimersByTimeAsync(3_540_000);
    expect(timer()).toBe('1h 00m');
    expect(container.querySelector('#c1-spoken')?.textContent).toBe(
      'Needs you: question, from bell, 1 hour',
    );
  });

  it('shows the last 5 claims as provenance on hover and focus (FR-204)', async () => {
    const claims: StateClaimRecord[] = Array.from({ length: 7 }, (_, i) => ({
      state: i % 2 ? 'working' : 'needsYou',
      needsYouKind: i % 2 ? undefined : 'permission',
      source: i % 2 ? 'osc7501' : 'hook',
      at: T0 - (6 - i) * 1000,
      accepted: i !== 5,
      detail: i === 6 ? 'PermissionRequest' : undefined,
    }));
    const { container } = renderChip(
      { state: 'needsYou', needsYouKind: 'permission', source: 'hook', since: T0, seen: false },
      claims,
    );
    const chip = container.querySelector('.chip') as HTMLElement;
    expect(screen.queryByRole('tooltip')).toBeNull();

    await fireEvent.mouseEnter(chip);
    const tip = screen.getByRole('tooltip');
    expect(chip.getAttribute('aria-describedby')).toBe(`c1-spoken ${tip.id}`);
    const items = [...tip.querySelectorAll('li')].map((li) => li.textContent);
    expect(items).toEqual([
      '14:02:11 hook PermissionRequest → Needs you (permission)',
      '14:02:10 osc7501 → Working (not applied)',
      '14:02:09 hook → Needs you (permission)',
      '14:02:08 osc7501 → Working',
      '14:02:07 hook → Needs you (permission)',
    ]);
    await fireEvent.mouseLeave(chip);
    expect(screen.queryByRole('tooltip')).toBeNull();

    await fireEvent.focus(chip);
    expect(screen.getByRole('tooltip')).toBeTruthy();
    await fireEvent.blur(chip);
    expect(screen.queryByRole('tooltip')).toBeNull();
  });

  it('says when no claims are recorded', async () => {
    const { container } = renderChip({ state: 'idle', source: 'user', since: T0, seen: true });
    await fireEvent.mouseEnter(container.querySelector('.chip') as HTMLElement);
    expect(screen.getByRole('tooltip').textContent).toContain('No state claims recorded yet.');
  });
});
