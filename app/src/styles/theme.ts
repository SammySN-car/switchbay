import { writable } from 'svelte/store';

export type Theme = 'system' | 'light' | 'dark' | 'contrast';
export const preference = writable<Theme>('system');
export const activeTheme = writable<Exclude<Theme, 'system'>>('light');
export const screenReaderMode = writable(false);

export function resolveTheme(choice: Theme, dark: boolean, forced: boolean) {
  if (forced || choice === 'contrast') return 'contrast';
  return choice === 'system' ? (dark ? 'dark' : 'light') : choice;
}

export function installTheme() {
  const dark = window.matchMedia?.('(prefers-color-scheme: dark)');
  const contrast = window.matchMedia?.('(prefers-contrast: more)');
  const forced = window.matchMedia?.('(forced-colors: active)');
  try {
    const saved = localStorage.getItem('switchbay.theme');
    if (saved === 'light' || saved === 'dark' || saved === 'system' || saved === 'contrast') preference.set(saved);
    screenReaderMode.set(localStorage.getItem('switchbay.screenReaderMode') === 'true');
  } catch { /* The system theme is available without webview storage. */ }
  let choice: Theme = 'system';
  function apply() {
    const result = resolveTheme(choice, dark?.matches ?? false,
      (forced?.matches ?? false) || (choice === 'system' && (contrast?.matches ?? false)));
    document.documentElement.dataset.theme = result;
    activeTheme.set(result);
  }
  const unsub = preference.subscribe((value) => { choice = value; apply(); });
  const media = [dark, contrast, forced];
  for (const query of media) query?.addEventListener('change', apply);
  return () => {
    unsub();
    for (const query of media) query?.removeEventListener('change', apply);
  };
}

export function chooseTheme(value: Theme) {
  preference.set(value);
  try { localStorage.setItem('switchbay.theme', value); } catch { /* Keep the selected appearance for this window. */ }
}

export function chooseScreenReader(value: boolean) {
  screenReaderMode.set(value);
  try { localStorage.setItem('switchbay.screenReaderMode', String(value)); } catch { /* Keep the current preference. */ }
}

export function contrast(a: string, b: string): number {
  const luminance = (hex: string) => {
    const channels = hex.slice(1).match(/../g) ?? [];
    const linear = channels.map((value) => {
      const s = parseInt(value, 16) / 255;
      return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722;
  };
  const [first, second] = [luminance(a), luminance(b)];
  return (Math.max(first, second) + 0.05) / (Math.min(first, second) + 0.05);
}
