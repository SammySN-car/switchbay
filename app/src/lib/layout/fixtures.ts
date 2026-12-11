// Test fixtures for layout and fleet components.
import type { SessionCapabilities, SessionSummary, StateInfo } from '../protocol/generated';

export const capabilities: SessionCapabilities = {
  statusSources: ['osc7501', 'process'],
  approvals: 'alert',
  quota: 'none',
  resume: false,
  handoffLastMessage: 'none',
  hooks: 'n/a',
  osc7501: 'not_seen',
  conptyHost: 'openconsole',
  launchMode: 'direct',
  selfChecks: {},
} as unknown as SessionCapabilities;

export function session(
  id: string,
  state: Partial<StateInfo> & Pick<StateInfo, 'state'>,
  extra: Partial<SessionSummary> = {},
): SessionSummary {
  return {
    sessionId: id,
    name: id,
    agent: 'claude',
    profileId: 'prf_default',
    cwd: 'C:\\src\\shop',
    repoRoot: 'C:\\src\\shop',
    state: { source: 'hook', since: 1000, seen: true, ...state },
    createdAt: 0,
    lastActivityAt: 0,
    resumable: false,
    live: true,
    capabilities,
    pendingApprovals: 0,
    ...extra,
  };
}
