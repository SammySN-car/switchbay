// Status bar text (09 §2): "daemon ok · 5 sessions · 1 needs you · footprint ok (14:01)"; U-04.
import { writable } from 'svelte/store';
import type { FootprintResult, SessionSummary } from '../protocol/generated';

export type DaemonStatus = 'connecting' | 'ok' | 'lost';

/** Daemon connection state, set by the shell bridge. */
export const daemonStatus = writable<DaemonStatus>('connecting');

const DAEMON_TEXT: Record<DaemonStatus, string> = {
  connecting: 'daemon connecting',
  ok: 'daemon ok',
  lost: 'daemon not running',
};

/** `HH:MM` in local time. */
export function clockTime(atMs: number): string {
  const d = new Date(atMs);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function footprintText(results: FootprintResult[]): string | null {
  const latest = results.reduce<FootprintResult | null>(
    (best, r) => (best === null || r.at > best.at ? r : best),
    null,
  );
  if (!latest) return null;
  if (latest.verdict === 'fail') {
    // 11 §6.2: red "Switchbay changed settings.json line 12".
    const change = latest.changes.find((c) => c.attribution === 'switchbay');
    const file = change?.path.split(/[\\/]/).at(-1);
    const line = change?.fingerprints?.[0]?.line;
    if (file) return `Switchbay changed ${file}${line ? ` line ${line}` : ''}`;
  }
  const word =
    latest.verdict === 'pass' ? 'ok' : latest.verdict === 'fail' ? 'changed' : 'no baseline';
  return `footprint ${word} (${clockTime(latest.at)})`;
}

export function statusParts(
  daemon: DaemonStatus,
  sessions: SessionSummary[],
  footprint: FootprintResult[],
): string[] {
  const live = sessions.filter((s) => s.live).length;
  const needs = sessions.filter((s) => s.state.state === 'needsYou').length;
  const parts = [DAEMON_TEXT[daemon], `${live} ${live === 1 ? 'session' : 'sessions'}`];
  if (needs > 0) parts.push(`${needs} needs you`);
  const fp = footprintText(footprint);
  if (fp) parts.push(fp);
  return parts;
}
