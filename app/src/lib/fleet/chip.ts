// State chip text, timers and provenance (FR-202..204, 09 §4 and §10; task U-05).
import type {
  ErrorKind,
  Source,
  StateClaimRecord,
  StateInfo,
  StateName,
} from '../protocol/generated';
import { NEEDS_YOU_LABEL, STATE_GLYPH, STATE_LABEL } from '../layout/states';

/** FR-204: the tooltip shows the last 5 claims. */
export const PROVENANCE_LIMIT = 5;
/** 06 §6 `stale_badge_after_s` default; the daemon sets `stale`, this is only for the label. */
export const STALE_LABEL = 'stale';

/** Source names as shown on chips (the wire names, which users also see in logs). */
export const SOURCE_LABEL: Record<Source, string> = {
  hook: 'hook',
  app_server: 'app-server',
  status_cmd: 'status_cmd',
  agents_json: 'agents.json',
  title: 'title',
  osc7501: 'osc7501',
  osc9: 'osc9',
  osc777: 'osc777',
  bell: 'bell',
  heuristic: 'heuristic',
  process: 'process',
  user: 'user',
  daemon: 'daemon',
};

export function errorLabel(kind: ErrorKind): string {
  return kind.replace(/_/g, ' ');
}

/** The state's qualifier: NeedsYou kind or Error kind. */
export function stateKind(s: Pick<StateInfo, 'state' | 'needsYouKind' | 'errorKind'>): string | null {
  if (s.state === 'needsYou' && s.needsYouKind) return NEEDS_YOU_LABEL[s.needsYouKind];
  if (s.state === 'error' && s.errorKind) return errorLabel(s.errorKind);
  return null;
}

/** Visible chip text: `Needs you · permission · hook` (FR-204: the source is always shown). */
export function chipText(s: StateInfo): string {
  const parts = [STATE_LABEL[s.state]];
  const kind = stateKind(s);
  if (kind) parts.push(kind);
  parts.push(SOURCE_LABEL[s.source]);
  return parts.join(' · ');
}

/** Elapsed time on the chip: `0:42`, `2:10`, `59:59`, then `1h 05m`, then `2d 3h`. */
export function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${String(minutes).padStart(2, '0')}m`;
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

function plural(n: number, unit: string): string {
  return `${n} ${unit}${n === 1 ? '' : 's'}`;
}

/** Spoken elapsed time for `aria-label`: `42 seconds`, `2 minutes 10 seconds`, `1 hour 5 minutes`. */
export function spokenElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (days > 0) return [plural(days, 'day'), hours ? plural(hours, 'hour') : ''].filter(Boolean).join(' ');
  if (hours > 0) return [plural(hours, 'hour'), minutes ? plural(minutes, 'minute') : ''].filter(Boolean).join(' ');
  if (minutes > 0) return [plural(minutes, 'minute'), seconds ? plural(seconds, 'second') : ''].filter(Boolean).join(' ');
  return plural(seconds, 'second');
}

/** 09 §10: `Needs you: permission, from hook, 42 seconds` (plus `, stale` / `, unseen`). */
export function chipAriaLabel(s: StateInfo, now: number): string {
  const kind = stateKind(s);
  let label = `${STATE_LABEL[s.state]}${kind ? `: ${kind}` : ''}, from ${SOURCE_LABEL[s.source]}, ${spokenElapsed(now - s.since)}`;
  if (s.stale) label += `, ${STALE_LABEL}`;
  if (s.state === 'done' && !s.seen) label += ', unseen';
  return label;
}

/** `HH:MM:SS` in local time. */
export function clockSeconds(atMs: number): string {
  const d = new Date(atMs);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, '0')).join(':');
}

function claimTarget(c: StateClaimRecord): string {
  const kind =
    c.state === 'needsYou' && c.needsYouKind ? ` (${NEEDS_YOU_LABEL[c.needsYouKind]})` : '';
  return `${STATE_LABEL[c.state as StateName]}${kind}`;
}

/**
 * FR-204 / 09 §4 provenance lines, newest first, at most 5:
 * `14:02:11 hook PermissionRequest → Needs you (permission)`; claims that did not win are
 * marked `(not applied)`.
 */
export function provenanceLines(history: StateClaimRecord[], limit = PROVENANCE_LIMIT): string[] {
  return [...history]
    .sort((a, b) => b.at - a.at)
    .slice(0, limit)
    .map((c) => {
      const detail = c.detail ? ` ${c.detail}` : '';
      const ignored = c.accepted ? '' : ' (not applied)';
      return `${clockSeconds(c.at)} ${SOURCE_LABEL[c.source]}${detail} → ${claimTarget(c)}${ignored}`;
    });
}

export { STATE_GLYPH };
