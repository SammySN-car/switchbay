// @vitest-environment jsdom
import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { session } from '../layout/fixtures';
import { nextWaiting, shortcut } from './commands';
import Palette from './Palette.svelte';

it('cycles by waiting severity and oldest entry', () => {
  const fleet = [
    session('done', { state: 'done', since: 0 }),
    session('new', { state: 'needsYou', since: 30 }),
    session('error', { state: 'error', since: 1 }),
    session('old', { state: 'needsYou', since: 20 }),
  ];
  expect([null, 'old', 'new', 'error', 'done'].map((id) => nextWaiting(fleet, id)))
    .toEqual(['old', 'new', 'error', 'done', 'old']);
});

it('routes terminal chords locally and never routes inbox decision keys', () => {
  const terminal = document.createElement('textarea');
  terminal.dataset.terminalPane = 'true';
  const key = (value: string, options: KeyboardEventInit = {}) => new KeyboardEvent('keydown', { key: value, ...options });
  // App chords still work from a terminal (no keyboard trap), unless passed through.
  expect(shortcut(key('J', { ctrlKey: true, shiftKey: true }), terminal)).toBe('waiting');
  expect(shortcut(key('K', { ctrlKey: true }), terminal)).toBe('palette');
  expect(shortcut(key('J', { ctrlKey: true, shiftKey: true }), terminal, ['Ctrl+Shift+J'])).toBeUndefined();
  expect(shortcut(key('C', { ctrlKey: true }), terminal)).toBe('copy-or-interrupt');
  expect(shortcut(key('F', { ctrlKey: true }), terminal)).toBe('find');
  expect(shortcut(key('V', { ctrlKey: true, shiftKey: true }), terminal, ['Ctrl+Shift+V'])).toBeUndefined();
  expect(shortcut(key('J', { ctrlKey: true, shiftKey: true }), null)).toBe('waiting');
  expect(shortcut(key('4', { ctrlKey: true, shiftKey: true }), null)).toBe('session-4');
  for (const decision of ['a', 's', 'd', 'm', 'x']) {
    expect(shortcut(key(decision), null)).toBeUndefined();
  }
});

it('filters actions and session names without offering approval decisions', async () => {
  const focus = vi.fn();
  const jump = vi.fn();
  render(Palette, { props: { items: [
    { id: 'focus', label: 'checkout tests', run: focus },
    { id: 'waiting', label: 'Jump to next waiting', run: jump },
  ], onclose: vi.fn() } });
  expect(screen.queryByRole('button', { name: /approve|allow once/i })).toBeNull();
  await fireEvent.input(screen.getByLabelText('Search commands and sessions'), { target: { value: 'chk tst' } });
  expect(screen.queryByText('Jump to next waiting')).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'checkout tests' }));
  expect(focus).toHaveBeenCalledOnce();
  expect(jump).not.toHaveBeenCalled();
});
