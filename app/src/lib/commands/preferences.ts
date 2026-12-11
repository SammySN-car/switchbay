import { writable } from 'svelte/store';

export const keyboard = writable({
  globalJump: false,
  passthrough: [] as string[],
  bindings: {} as Record<string, string>,
});

const key = 'switchbay.keyboard';
export function loadKeyboard() {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? '{}') as { globalJump?: unknown; bindings?: unknown };
    const bindings = value.bindings && typeof value.bindings === 'object'
      ? Object.fromEntries(Object.entries(value.bindings).filter(([, chord]) => typeof chord === 'string'))
      : {};
    keyboard.update((current) => ({ ...current, globalJump: value.globalJump === true, bindings }));
  } catch { /* The defaults work when webview storage is unavailable. */ }
}

export function saveKeyboard(globalJump: boolean, bindings: Record<string, string>) {
  keyboard.update((current) => ({ ...current, globalJump, bindings }));
  try { localStorage.setItem(key, JSON.stringify({ globalJump, bindings })); } catch { /* Keep the current values in memory. */ }
}

export function chordOf(event: KeyboardEvent) {
  const key = event.key.length === 1 ? event.key.toUpperCase() : event.key;
  return `${event.ctrlKey ? 'Ctrl+' : ''}${event.shiftKey && key !== '+' ? 'Shift+' : ''}${key}`;
}
