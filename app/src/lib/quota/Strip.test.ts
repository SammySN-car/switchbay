// @vitest-environment jsdom

import { render, screen } from '@testing-library/svelte';
import { readable } from 'svelte/store';
import { expect, it } from 'vitest';
import type { QuotaEntry, SessionSummary } from '../protocol/generated';
import Strip from './Strip.svelte';

it('shows how much of the latest Claude request the prompt cache served', async () => {
  const entry: QuotaEntry = {
    agent: 'claude', profileId: 'prf_default', status: 'ok', windows: [], source: 'claude_statusline',
    tokens: [{ sessionId: 'ses_1', input: 1_000, cached: 9_000, output: 250 }],
  };
  render(Strip, {
    props: {
      quota: readable({ 'claude:prf_default': entry }),
      sessions: readable<Record<string, SessionSummary>>({}),
    },
  });
  const line = await screen.findByText(/output tokens/);
  expect(line.textContent).toContain('1,000 input');
  expect(line.textContent).toContain('9,000 cached');
  expect(line.textContent).toContain('(latest request)');
  expect(line.textContent).toContain('90% from cache');
});
