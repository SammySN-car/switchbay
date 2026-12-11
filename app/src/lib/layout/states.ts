// State glyphs, labels and fleet ordering (09 §2 legend, 09 §3 default sort; U-04).
import type { NeedsYouKind, SessionSummary, StateName } from '../protocol/generated';

/** 09 §2 glyph legend. Glyphs are decorative (`aria-hidden`); the label carries the meaning. */
export const STATE_GLYPH: Record<StateName, string> = {
  needsYou: '●',
  working: '◐',
  done: '✓',
  idle: '○',
  unknown: '?',
  error: '!',
  starting: '·',
  exited: '×',
};

export const STATE_LABEL: Record<StateName, string> = {
  needsYou: 'Needs you',
  working: 'Working',
  done: 'Done',
  idle: 'Idle',
  unknown: 'Unknown',
  error: 'Error',
  starting: 'Starting',
  exited: 'Exited',
};

export const NEEDS_YOU_LABEL: Record<NeedsYouKind, string> = {
  permission: 'permission',
  question: 'question',
  auth: 'sign-in',
};

/** 09 §3: `NeedsYou` > `Error` > `Done` > `Working` > `Unknown` > `Idle` > `Starting` > `Exited`. */
export const STATE_PRIORITY: StateName[] = [
  'needsYou',
  'error',
  'done',
  'working',
  'unknown',
  'idle',
  'starting',
  'exited',
];

/** Default fleet order: state priority, then time in state descending (oldest `since` first). */
export function compareSessions(a: SessionSummary, b: SessionSummary): number {
  const byState = STATE_PRIORITY.indexOf(a.state.state) - STATE_PRIORITY.indexOf(b.state.state);
  if (byState !== 0) return byState;
  if (a.state.since !== b.state.since) return a.state.since - b.state.since;
  return a.sessionId < b.sessionId ? -1 : a.sessionId > b.sessionId ? 1 : 0;
}

export function sortSessions(sessions: Iterable<SessionSummary>): SessionSummary[] {
  return [...sessions].sort(compareSessions);
}
