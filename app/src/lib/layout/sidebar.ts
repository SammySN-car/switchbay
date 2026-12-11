// Sidebar grouping (09 §2): sessions grouped by repository, each group in fleet order (U-04).
import type { SessionSummary } from '../protocol/generated';
import { sortSessions } from './states';

export interface SidebarGroup {
  /** Repo root, or the session cwd when it is not in a repository. */
  key: string;
  /** Leaf folder name shown as the group header. */
  label: string;
  sessions: SessionSummary[];
}

/** Last path component of a Windows or POSIX path. */
export function leafName(path: string): string {
  const parts = path.split(/[\\/]+/).filter((p) => p.length > 0);
  return parts.length > 0 ? parts[parts.length - 1] : path;
}

function groupKey(s: SessionSummary): string {
  return s.repoRoot ?? s.cwd;
}

/**
 * Groups sessions by repo. Groups are ordered by their most urgent session (fleet order of
 * the first member), then by label.
 */
export function groupSessions(sessions: Iterable<SessionSummary>): SidebarGroup[] {
  const groups = new Map<string, SidebarGroup>();
  for (const s of sortSessions(sessions)) {
    const key = groupKey(s).toLowerCase();
    let group = groups.get(key);
    if (!group) {
      group = { key, label: leafName(groupKey(s)), sessions: [] };
      groups.set(key, group);
    }
    group.sessions.push(s);
  }
  return [...groups.values()];
}

/** Sidebar order flattened (Ctrl+Shift+1..9 use this order, 09 §8). */
export function sidebarOrder(groups: SidebarGroup[], collapsed: ReadonlySet<string>): string[] {
  return groups
    .filter((g) => !collapsed.has(g.key))
    .flatMap((g) => g.sessions.map((s) => s.sessionId));
}
