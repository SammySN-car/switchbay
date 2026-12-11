// @vitest-environment jsdom
import { render, screen, within } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import Main from '../routes/Main.svelte';
import { createLayoutStore } from '../lib/layout/layout';
import { createStores } from '../lib/stores';
import rawTokens from './tokens.css?raw';
import { contrast, resolveTheme } from './theme';

it('re-evaluates system dark and high contrast preferences', () => {
  expect(resolveTheme('system', false, false)).toBe('light');
  expect(resolveTheme('system', true, false)).toBe('dark');
  expect(resolveTheme('system', false, true)).toBe('contrast');
  expect(resolveTheme('light', true, false)).toBe('light');
  expect(resolveTheme('dark', false, true)).toBe('contrast');
});

it('keeps text and state colors above the contrast floor in each palette', () => {
  for (const palette of ['light', 'dark', 'contrast']) {
    const rule = rawTokens.split(`[data-theme="${palette}"]`)[1].split('}')[0];
    const tokens = Object.fromEntries([...rule.matchAll(/(--sb-[\w-]+):\s*(#[\da-f]{6})/gi)].map((m) => [m[1], m[2]]));
    for (const token of ['fg', 'muted', 'accent', 'focus', 'state-needs', 'state-working', 'state-error', 'state-done']) {
      expect(contrast(tokens[`--sb-${token}`], tokens['--sb-bg']), `${palette}: ${token}`).toBeGreaterThanOrEqual(4.5);
    }
  }
});

it('keeps names exposed and navigation ahead of the workspace in focus order', () => {
  const { container } = render(Main, { props: { stores: createStores(), layout: createLayoutStore() } });
  const banner = screen.getByRole('banner');
  expect(within(banner).getByRole('button', { name: 'Commands' })).toBeTruthy();
  expect(screen.getByRole('complementary', { name: 'Sessions' })).toBeTruthy();
  expect(screen.getByRole('main')).toBeTruthy();
  const buttons = [...container.querySelectorAll('button')];
  expect(buttons.indexOf(within(banner).getByRole('button', { name: 'Fleet' }) as HTMLButtonElement))
    .toBeLessThan(buttons.indexOf(screen.getByRole('button', { name: 'Grid' }) as HTMLButtonElement));
});
