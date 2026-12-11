/** Converts the originating trusted DOM event timestamp to Unix epoch milliseconds. */
export function gestureAt(event: MouseEvent | KeyboardEvent): number | undefined {
  if (!event.isTrusted || (event.type !== 'click' && event.type !== 'keydown')) return;
  if (event.type === 'keydown' && (event as KeyboardEvent).repeat) return;
  const stamp = event.timeStamp;
  if (!Number.isFinite(stamp) || stamp <= 0) return;
  return Math.floor(stamp >= 1_000_000_000_000 ? stamp : performance.timeOrigin + stamp);
}
