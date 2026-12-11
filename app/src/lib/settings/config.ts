import { writable } from 'svelte/store';
import { keyboard } from '../commands/preferences';

export const configState = writable<Record<string, unknown>>({});

export function setConfig(config: Record<string, unknown>) {
  configState.set(config);
  const terminal = config.terminal as { passthrough_chords?: string[] } | undefined;
  keyboard.update((state) => ({ ...state, passthrough: terminal?.passthrough_chords ?? [] }));
}
