import { writable } from 'svelte/store';

export const keyboard = writable({
  globalJump: false,
  passthrough: [] as string[],
  bindings: {} as Record<string, string>,
});

export function chordOf(event: KeyboardEvent) {
  const key = event.key.length === 1 ? event.key.toUpperCase() : event.key;
  return `${event.ctrlKey ? 'Ctrl+' : ''}${event.shiftKey && key !== '+' ? 'Shift+' : ''}${key}`;
}
