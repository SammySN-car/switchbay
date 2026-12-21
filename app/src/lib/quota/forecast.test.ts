import { describe, expect, it } from 'vitest';
import { forecast } from './forecast';

const HOUR = 3_600_000;
const reset = 10 * HOUR;

describe('forecast', () => {
  it('predicts when a fast-burning 5 hour window hits 100%', () => {
    // 2.5 h into the window at 50% used: 100% at 5 h, exactly at reset, so not before it.
    expect(forecast('five_hour', 50, reset, undefined, reset - 2.5 * HOUR)).toBeUndefined();
    // 1.5 h in at 60% used: 100% at 2.5 h, well before the 5 h reset.
    const f = forecast('five_hour', 60, reset, undefined, reset - 3.5 * HOUR);
    expect(f?.limitAt).toBeCloseTo(reset - 5 * HOUR + 2.5 * HOUR, -3);
  });

  it('says nothing for a slow burn, too little data, or a finished window', () => {
    expect(forecast('five_hour', 10, reset, undefined, reset - 2.5 * HOUR)).toBeUndefined();
    expect(forecast('five_hour', 60, reset, undefined, reset - 4.9 * HOUR)).toBeUndefined();
    expect(forecast('five_hour', 60, reset, undefined, reset + HOUR)).toBeUndefined();
    expect(forecast('five_hour', 0.5, reset, undefined, reset - 2 * HOUR)).toBeUndefined();
  });

  it('ignores windows already at the limit or of unknown length', () => {
    expect(forecast('five_hour', 100, reset, undefined, reset - 2 * HOUR)).toBeUndefined();
    expect(forecast('mystery', 60, reset, undefined, reset - 2 * HOUR)).toBeUndefined();
    expect(forecast('mystery', 90, reset, 300, reset - 2 * HOUR)).toBeDefined();
    expect(forecast('five_hour', Number.NaN, reset, undefined, reset - 2 * HOUR)).toBeUndefined();
  });
});
