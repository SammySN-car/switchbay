// UI stores fed by daemon notifications (03 §7, task U-02). The daemon is the source of truth;
// stores only mirror what notifications and RPC results say.
import { derived, get, writable, type Readable, type Writable } from 'svelte/store';
import type {
  AgentInfo,
  Approval,
  DaemonNoticeNotification,
  FootprintKind,
  FootprintResult,
  Handoff,
  InventorySnapshot,
  QuotaEntry,
  SessionSummary,
  StateClaimRecord,
  TermClosedReason,
  TimelineEvent,
} from '../protocol/generated';

/** Most recent notices kept for the status bar / notices panel. */
export const MAX_NOTICES = 100;
/** Timeline events kept per session in memory (older pages come from `session.timeline`). */
export const MAX_TIMELINE_EVENTS = 1000;

export interface Notice extends DaemonNoticeNotification {
  /** Local receive order. */
  seq: number;
}

export interface FootprintOperation {
  operationId: string;
  kind: FootprintKind;
  result?: FootprintResult;
}

export interface TermStreamState {
  streamId: number;
  title?: string;
  /** `seq` of the last `term.snapshotDone`. */
  snapshotDoneSeq?: number;
  closed?: TermClosedReason;
}

export interface InventoryEntry {
  operationId: string;
  snapshot: InventorySnapshot;
}

export interface Stores {
  /** Topics for which `daemon.synced` arrived. */
  synced: Writable<Set<string>>;
  notices: Writable<Notice[]>;
  agents: Writable<AgentInfo[]>;
  sessions: Writable<Record<string, SessionSummary>>;
  /** Last claim per session (provenance tooltip). */
  lastClaims: Writable<Record<string, StateClaimRecord>>;
  timelines: Writable<Record<string, TimelineEvent[]>>;
  approvals: Writable<Record<string, Approval>>;
  pendingApprovals: Readable<Approval[]>;
  quota: Writable<Record<string, QuotaEntry>>;
  handoffs: Writable<Record<string, Handoff>>;
  inventory: Writable<Record<string, InventoryEntry>>;
  footprint: Writable<Record<string, FootprintOperation>>;
  terms: Writable<Record<number, TermStreamState>>;
}

/** Key for per-(agent, profile) stores. */
export function agentProfileKey(agent: string, profileId: string): string {
  return `${agent}:${profileId}`;
}

export function createStores(): Stores {
  const approvals = writable<Record<string, Approval>>({});
  return {
    synced: writable(new Set<string>()),
    notices: writable([]),
    agents: writable([]),
    sessions: writable({}),
    lastClaims: writable({}),
    timelines: writable({}),
    approvals,
    pendingApprovals: derived(approvals, (a) =>
      Object.values(a)
        .filter((x) => x.status === 'pending')
        .sort((x, y) => x.createdAt - y.createdAt),
    ),
    quota: writable({}),
    handoffs: writable({}),
    inventory: writable({}),
    footprint: writable({}),
    terms: writable({}),
  };
}

/** Pending approvals for one session. */
export function pendingForSession(stores: Stores, sessionId: string): Approval[] {
  return get(stores.pendingApprovals).filter((a) => a.sessionId === sessionId);
}

/** The application-wide stores. */
export const stores: Stores = createStores();
