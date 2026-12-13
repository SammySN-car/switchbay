import type { SessionSummary } from '../protocol/generated';
import { chordOf } from './preferences';

export interface Command {
  id: string;
  label: string;
  run: () => void;
}

const waitingPriority = ['needsYou', 'error', 'done'];
export function nextWaiting(sessions: SessionSummary[], current: string | null): string | undefined {
  const ordered = sessions.filter((s) => waitingPriority.includes(s.state.state)).sort((a, b) =>
    waitingPriority.indexOf(a.state.state) - waitingPriority.indexOf(b.state.state)
      || a.state.since - b.state.since || a.sessionId.localeCompare(b.sessionId));
  return ordered[(ordered.findIndex((s) => s.sessionId === current) + 1) % ordered.length]?.sessionId;
}

const appKeys: Record<string, string> = {
  'Ctrl+Shift+J': 'waiting', 'Ctrl+Shift+H': 'handoff', 'Ctrl+Shift+N': 'new',
  'Ctrl+Shift+I': 'inbox', 'Ctrl+K': 'palette', 'Ctrl+Shift+F': 'fleet',
  'Ctrl+Tab': 'next', 'Ctrl+Shift+Tab': 'previous', 'Ctrl+Shift+W': 'stop',
  'Ctrl+Shift+M': 'seen', 'Ctrl+Shift+E': 'timeline', F11: 'fullscreen',
};
export const defaultBindings = {
  ...Object.fromEntries(Object.entries(appKeys).map(([chord, action]) => [action, chord])),
  ...Object.fromEntries(Array.from({ length: 9 }, (_, index) => [`session-${index + 1}`, `Ctrl+Shift+${index + 1}`])),
};
const terminalKeys: Record<string, string> = {
  'Ctrl+C': 'copy-or-interrupt', 'Ctrl+Shift+C': 'copy',
  'Ctrl+V': 'paste', 'Ctrl+Shift+V': 'paste', 'Ctrl+F': 'find',
  'Ctrl+=': 'font-increase', 'Ctrl++': 'font-increase', 'Ctrl+-': 'font-decrease', 'Ctrl+0': 'font-reset',
};

/** True for actions the terminal pane handles itself (copy, paste, find, font size). */
export function isTerminalAction(action: string) {
  return Object.values(terminalKeys).includes(action);
}

export function shortcut(event: KeyboardEvent, target: EventTarget | null, passthrough: string[] = [], bindings: Record<string, string> = {}) {
  if (event.defaultPrevented || event.repeat || event.isComposing || event.altKey || event.metaKey) return;
  const terminal = target instanceof Element && target.closest('[data-terminal-pane]');
  const key = event.key.length === 1 ? event.key.toUpperCase() : event.key;
  const chord = chordOf(event);
  if (terminal && passthrough.some((item) => item.toLowerCase() === chord.toLowerCase())) return;
  // In a terminal its own chords win; app chords still work (09 §8: Ctrl+Shift chords are
  // reserved for the app), so focus can always leave the pane by keyboard (NFR-017).
  if (terminal && terminalKeys[chord]) return terminalKeys[chord];
  if (!terminal && target instanceof Element && target.closest('dialog')) return;
  const mapped = Object.entries(bindings).find(([, value]) => value === chord)?.[0];
  if (mapped && (Object.values(appKeys).includes(mapped) || /^session-[1-9]$/.test(mapped))) return mapped;
  if (/^Ctrl\+Shift\+[1-9]$/.test(chord) || (event.ctrlKey && event.shiftKey && /^Digit[1-9]$/.test(event.code))) {
    const id = `session-${event.code.startsWith('Digit') ? event.code.at(-1) : key}`;
    return Object.hasOwn(bindings, id) ? undefined : id;
  }
  const action = appKeys[chord] ?? terminalKeys[chord];
  if (action && !Object.hasOwn(bindings, action) && (appKeys[chord] || action.startsWith('font-'))) return action;
}

export function matchesCommand(label: string, query: string) {
  const text = label.toLowerCase();
  let index = 0;
  for (const ch of query.toLowerCase().replace(/\s/g, '')) {
    index = text.indexOf(ch, index);
    if (index < 0) return false;
    index += 1;
  }
  return true;
}
