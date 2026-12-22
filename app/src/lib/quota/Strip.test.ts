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

it('names the session on each usage line when one account has several', async () => {
  const entry: QuotaEntry = {
    agent: 'claude', profileId: 'prf_default', status: 'ok', windows: [], source: 'claude_statusline',
    sessionCostUsd: [{ sessionId: 'ses_1', usd: 1.5 }, { sessionId: 'ses_2', usd: 0.25 }],
    tokens: [
      { sessionId: 'ses_1', input: 10, cached: 90, output: 5 },
      { sessionId: 'ses_2', input: 20, cached: 80, output: 6 },
    ],
  };
  const named = (name: string) => ({ name }) as SessionSummary;
  render(Strip, {
    props: {
      quota: readable({ 'claude:prf_default': entry }),
      sessions: readable<Record<string, SessionSummary>>({ ses_1: named('api fix'), ses_2: named('docs') }),
    },
  });
  expect((await screen.findByText(/api fix: 10 input/)).textContent).toContain('90% from cache');
  expect(await screen.findByText(/docs: 20 input/)).toBeTruthy();
  expect(await screen.findByText(/api fix: \$1\.50/)).toBeTruthy();
});

it('keeps a single session line unlabelled', async () => {
  const entry: QuotaEntry = {
    agent: 'claude', profileId: 'prf_default', status: 'ok', windows: [], source: 'claude_statusline',
    tokens: [{ sessionId: 'ses_1', input: 10, cached: 90, output: 5 }],
  };
  render(Strip, { props: { quota: readable({ 'claude:prf_default': entry }), sessions: readable<Record<string, SessionSummary>>({}) } });
  expect((await screen.findByText(/output tokens/)).textContent?.startsWith('10 input')).toBe(true);
});
