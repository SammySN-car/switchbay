// Layout state (09 §3): Focus (one terminal + sidebar), Split (2 to 4 panes), Grid (cards only).
// Persisted through `ui.state.set {key:"layout"}` (03 §6.25); task U-04.
import { get, writable, type Readable } from 'svelte/store';

export type LayoutMode = 'focus' | 'split' | 'grid';
/** Title-bar screens (09 §2). */
export type Screen = 'fleet' | 'inbox' | 'handoffs' | 'inventory' | 'profiles' | 'settings' | 'diagnostics';

/** Up to 4 panes in split view (2×2 grid). */
export const MAX_SPLIT = 4;

export interface LayoutState {
  mode: LayoutMode;
  screen: Screen;
  /** Session shown in focus layout (and the focused pane in split). */
  focused: string | null;
  /** Sessions in split view, in pane order. */
  split: string[];
  /** Sidebar groups the user collapsed (group keys). */
  collapsed: string[];
}

export const DEFAULT_LAYOUT: LayoutState = {
  mode: 'grid',
  screen: 'fleet',
  focused: null,
  split: [],
  collapsed: [],
};

/** Saves `ui.state` values; injected so tests and the Tauri shell differ only here. */
export type Persist = (key: string, value: unknown) => unknown;

export interface LayoutStore extends Readable<LayoutState> {
  setMode(mode: LayoutMode): void;
  setScreen(screen: Screen): void;
  /** Opens one session in the focus layout (double-click / Enter, sidebar click). */
  focusSession(sessionId: string): void;
  /** Space in the grid: add or remove a session from the split selection (max 4). */
  toggleSplit(sessionId: string): void;
  toggleGroup(key: string): void;
  /** Drops a removed session from focus and split. */
  forgetSession(sessionId: string): void;
  /** Restores a value read with `ui.state.get {key:"layout"}`; invalid parts fall back. */
  restore(value: unknown): void;
}

function sanitize(value: unknown): LayoutState {
  const v = (value ?? {}) as Partial<Record<keyof LayoutState, unknown>>;
  const modes: LayoutMode[] = ['focus', 'split', 'grid'];
  const screens: Screen[] = ['fleet', 'inbox', 'handoffs', 'inventory', 'profiles', 'settings', 'diagnostics'];
  const strings = (x: unknown): string[] =>
    Array.isArray(x) ? x.filter((s): s is string => typeof s === 'string') : [];
  const split = [...new Set(strings(v.split))].slice(0, MAX_SPLIT);
  return {
    mode: modes.includes(v.mode as LayoutMode) ? (v.mode as LayoutMode) : DEFAULT_LAYOUT.mode,
    screen: screens.includes(v.screen as Screen) ? (v.screen as Screen) : DEFAULT_LAYOUT.screen,
    focused: typeof v.focused === 'string' ? v.focused : null,
    split,
    collapsed: [...new Set(strings(v.collapsed))],
  };
}

export function createLayoutStore(
  persist: Persist = () => {},
  initial: LayoutState = DEFAULT_LAYOUT,
): LayoutStore {
  const store = writable<LayoutState>({ ...initial });
  const update = (f: (s: LayoutState) => LayoutState) => {
    store.update(f);
    void persist('layout', get(store));
  };
  return {
    subscribe: store.subscribe,
    setMode: (mode) =>
      update((s) => {
        if (mode === 'split' && s.split.length < 2) {
          // Split needs two panes; seed it with the focused session.
          const split = s.focused ? [s.focused] : s.split;
          return { ...s, mode, split, screen: 'fleet' };
        }
        return { ...s, mode, screen: 'fleet' };
      }),
    setScreen: (screen) => update((s) => ({ ...s, screen })),
    focusSession: (id) => update((s) => ({ ...s, mode: 'focus', screen: 'fleet', focused: id })),
    toggleSplit: (id) =>
      update((s) => {
        if (s.split.includes(id)) {
          return { ...s, split: s.split.filter((x) => x !== id) };
        }
        if (s.split.length >= MAX_SPLIT) return s;
        return { ...s, split: [...s.split, id] };
      }),
    toggleGroup: (key) =>
      update((s) => ({
        ...s,
        collapsed: s.collapsed.includes(key)
          ? s.collapsed.filter((k) => k !== key)
          : [...s.collapsed, key],
      })),
    forgetSession: (id) =>
      update((s) => {
        const split = s.split.filter((x) => x !== id);
        const focused = s.focused === id ? null : s.focused;
        const mode = s.mode === 'focus' && focused === null ? 'grid' : s.mode;
        return { ...s, focused, split, mode };
      }),
    restore: (value) => store.set(sanitize(value)),
  };
}

/** The application layout store. */
export const layout: LayoutStore = createLayoutStore();
