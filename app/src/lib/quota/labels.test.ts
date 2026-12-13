import { describe, expect, it } from 'vitest';
import { windowLabel } from './labels';

describe('windowLabel', () => {
  it('names known windows, Codex durations and the Codex monthly limit', () => {
    expect(windowLabel('five_hour', 300)).toBe('5 h');
    expect(windowLabel('daily', 1440)).toBe('Daily');
    expect(windowLabel('codex:primary', 300)).toBe('5 h');
    expect(windowLabel('review:secondary', 10080)).toBe('review 7 d');
    expect(windowLabel('codex:individual', undefined)).toBe('Monthly limit');
    expect(windowLabel('workspace:individual', undefined)).toBe('workspace monthly limit');
    expect(windowLabel('odd', undefined)).toBe('odd');
  });
});
