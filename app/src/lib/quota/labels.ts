const WINDOWS: Record<string, string> = { five_hour: '5 h', seven_day: '7 d', spend_limit: 'Spend limit', daily: 'Daily' };

/** Label for a quota window: a known id, a Codex monthly (`<bucket>:individual`) limit, or its duration. */
export function windowLabel(id: string, minutes: number | undefined): string {
  if (WINDOWS[id]) return WINDOWS[id];
  const entry = id.split(':')[0];
  if (id.endsWith(':individual')) return entry === 'codex' ? 'Monthly limit' : `${entry} monthly limit`;
  if (minutes === undefined) return id;
  const duration = minutes % 1440 === 0 ? `${minutes / 1440} d`
    : minutes % 60 === 0 ? `${minutes / 60} h` : `${minutes} min`;
  return entry === 'codex' ? duration : `${entry} ${duration}`;
}
