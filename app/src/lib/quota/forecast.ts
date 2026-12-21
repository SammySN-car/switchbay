const WINDOW_MINUTES: Record<string, number> = { five_hour: 300, seven_day: 10_080, daily: 1_440 };

export interface Forecast {
  /** Epoch ms at which the window reaches 100% if usage continues at its pace so far. */
  limitAt: number;
}

/**
 * Burn-rate forecast for one quota window. Returns a forecast only when the window is on pace to
 * reach 100% before it resets; otherwise `undefined` (nothing to warn about, or not enough data).
 * Linear pace since the window started, so it ignores bursts and idle gaps. It is an estimate.
 */
export function forecast(
  id: string,
  usedPercent: number,
  resetsAt: number | undefined,
  windowMinutes: number | undefined,
  now: number,
): Forecast | undefined {
  const minutes = windowMinutes ?? WINDOW_MINUTES[id];
  if (minutes === undefined || resetsAt === undefined) return undefined;
  if (!Number.isFinite(usedPercent) || !Number.isFinite(resetsAt) || !Number.isFinite(now)) return undefined;
  if (usedPercent < 1 || usedPercent >= 100) return undefined;
  const length = minutes * 60_000;
  const start = resetsAt - length;
  const elapsed = now - start;
  // Too early in the window for a pace to mean anything, or the window has already ended.
  if (elapsed < length * 0.1 || now >= resetsAt) return undefined;
  const limitAt = start + (100 * elapsed) / usedPercent;
  return limitAt < resetsAt ? { limitAt } : undefined;
}
