// One shared 1 s ticker for every chip timer (09 §12); runs only while something subscribes.
import { readable, type Readable } from 'svelte/store';

export const TICK_MS = 1000;

export function createTicker(intervalMs = TICK_MS, clock: () => number = Date.now): Readable<number> {
  return readable(clock(), (set) => {
    set(clock());
    const timer = setInterval(() => set(clock()), intervalMs);
    return () => clearInterval(timer);
  });
}

/** The application ticker. */
export const now: Readable<number> = createTicker();
