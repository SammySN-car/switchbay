// Daemon → client notifications (03 §7), typed with the generated sb-protocol types.
import type {
  AgentsUpdatedNotification,
  ApprovalEventNotification,
  DaemonNoticeNotification,
  DaemonSyncedNotification,
  FootprintCompletedNotification,
  HandoffUpdatedNotification,
  InventoryUpdatedNotification,
  QuotaUpdatedNotification,
  SessionEventNotification,
  SessionExitedNotification,
  SessionRemovedNotification,
  SessionStateChangedNotification,
  TermClosedNotification,
  TermSnapshotDoneNotification,
  TermTitleChangedNotification,
  TimelineAppendedNotification,
} from './generated';

/** Method name → params type for every notification of 03 §7. */
export interface NotificationMap {
  'daemon.synced': DaemonSyncedNotification;
  'daemon.notice': DaemonNoticeNotification;
  'agents.updated': AgentsUpdatedNotification;
  'session.created': SessionEventNotification;
  'session.updated': SessionEventNotification;
  'session.stateChanged': SessionStateChangedNotification;
  'session.exited': SessionExitedNotification;
  'session.removed': SessionRemovedNotification;
  'timeline.appended': TimelineAppendedNotification;
  'approval.created': ApprovalEventNotification;
  'approval.resolved': ApprovalEventNotification;
  'quota.updated': QuotaUpdatedNotification;
  'handoff.updated': HandoffUpdatedNotification;
  'inventory.updated': InventoryUpdatedNotification;
  'footprint.completed': FootprintCompletedNotification;
  'term.snapshotDone': TermSnapshotDoneNotification;
  'term.closed': TermClosedNotification;
  'term.titleChanged': TermTitleChangedNotification;
}

export type NotificationMethod = keyof NotificationMap;

/** The 03 §7 table, in document order. */
export const NOTIFICATION_METHODS = [
  'daemon.synced',
  'daemon.notice',
  'agents.updated',
  'session.created',
  'session.updated',
  'session.stateChanged',
  'session.exited',
  'session.removed',
  'timeline.appended',
  'approval.created',
  'approval.resolved',
  'quota.updated',
  'handoff.updated',
  'inventory.updated',
  'footprint.completed',
  'term.snapshotDone',
  'term.closed',
  'term.titleChanged',
] as const satisfies readonly NotificationMethod[];

/** A notification with method-specific params. */
export type TypedNotification = {
  [M in NotificationMethod]: { method: M; params: NotificationMap[M] };
}[NotificationMethod];

export function isNotificationMethod(method: string): method is NotificationMethod {
  return (NOTIFICATION_METHODS as readonly string[]).includes(method);
}
