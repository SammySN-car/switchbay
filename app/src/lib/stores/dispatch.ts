// Applies daemon notifications (03 §7) to the stores.
import type { JsonRpcNotification } from '../protocol/generated';
import {
  isNotificationMethod,
  type NotificationMap,
  type NotificationMethod,
} from '../protocol/notifications';
import {
  MAX_NOTICES,
  MAX_TIMELINE_EVENTS,
  agentProfileKey,
  stores as defaultStores,
  type Stores,
} from './index';

type Handlers = { [M in NotificationMethod]: (s: Stores, p: NotificationMap[M]) => void };

let noticeSeq = 0;

function without<T>(rec: Record<string, T>, key: string): Record<string, T> {
  const next = { ...rec };
  delete next[key];
  return next;
}

const handlers: Handlers = {
  'daemon.synced': (s, p) => s.synced.update((t) => new Set(t).add(p.topic)),

  'daemon.notice': (s, p) =>
    s.notices.update((n) => [...n, { ...p, seq: ++noticeSeq }].slice(-MAX_NOTICES)),

  'agents.updated': (s, p) => s.agents.set(p.agents),

  'session.created': (s, p) =>
    s.sessions.update((all) => ({ ...all, [p.session.sessionId]: p.session })),

  'session.updated': (s, p) =>
    s.sessions.update((all) => ({ ...all, [p.session.sessionId]: p.session })),

  'session.stateChanged': (s, p) => {
    s.sessions.update((all) => {
      const cur = all[p.sessionId];
      // Unknown session: the next session.created / resync brings the full summary.
      return cur ? { ...all, [p.sessionId]: { ...cur, state: p.state } } : all;
    });
    s.lastClaims.update((c) => ({ ...c, [p.sessionId]: p.claim }));
  },

  'session.exited': (s, p) =>
    s.sessions.update((all) => {
      const cur = all[p.sessionId];
      if (!cur) return all;
      if (cur.currentRunId !== undefined && cur.currentRunId !== p.runId) return all;
      return {
        ...all,
        [p.sessionId]: { ...cur, live: false, exit: p.exit, resumable: p.resumable },
      };
    }),

  'session.removed': (s, p) => {
    s.sessions.update((all) => without(all, p.sessionId));
    s.lastClaims.update((c) => without(c, p.sessionId));
    s.timelines.update((t) => without(t, p.sessionId));
    s.approvals.update((a) =>
      Object.fromEntries(Object.entries(a).filter(([, x]) => x.sessionId !== p.sessionId)),
    );
  },

  'timeline.appended': (s, p) =>
    s.timelines.update((t) => {
      const next = { ...t };
      for (const ev of p.events) {
        const list = next[ev.sessionId] ?? [];
        if (list.some((e) => e.eventId === ev.eventId)) continue;
        next[ev.sessionId] = [...list, ev]
          .sort((a, b) => a.eventId - b.eventId)
          .slice(-MAX_TIMELINE_EVENTS);
      }
      return next;
    }),

  'approval.created': (s, p) =>
    s.approvals.update((a) => ({ ...a, [p.approval.approvalId]: p.approval })),

  'approval.resolved': (s, p) =>
    s.approvals.update((a) => ({ ...a, [p.approval.approvalId]: p.approval })),

  'quota.updated': (s, p) =>
    s.quota.update((q) => ({
      ...q,
      [agentProfileKey(p.entry.agent, p.entry.profileId)]: p.entry,
    })),

  'handoff.updated': (s, p) =>
    s.handoffs.update((h) => ({ ...h, [p.handoff.handoffId]: p.handoff })),

  'inventory.updated': (s, p) =>
    s.inventory.update((i) => ({
      ...i,
      [agentProfileKey(p.snapshot.agent, p.snapshot.profileId)]: {
        operationId: p.operationId,
        snapshot: p.snapshot,
      },
    })),

  'footprint.completed': (s, p) =>
    s.footprint.update((f) => ({
      ...f,
      [p.operationId]: { operationId: p.operationId, kind: p.kind, result: p.result },
    })),

  'term.snapshotDone': (s, p) =>
    s.terms.update((t) => ({
      ...t,
      [p.streamId]: { ...(t[p.streamId] ?? { streamId: p.streamId }), snapshotDoneSeq: p.seq },
    })),

  'term.closed': (s, p) =>
    s.terms.update((t) => ({
      ...t,
      [p.streamId]: { ...(t[p.streamId] ?? { streamId: p.streamId }), closed: p.reason },
    })),

  'term.titleChanged': (s, p) =>
    s.terms.update((t) => ({
      ...t,
      [p.streamId]: { ...(t[p.streamId] ?? { streamId: p.streamId }), title: p.title },
    })),
};

/** The handler table, exposed so tests can prove every 03 §7 method has one. */
export const handledMethods: readonly NotificationMethod[] = Object.keys(
  handlers,
) as NotificationMethod[];

/**
 * Applies one notification. Returns `false` for methods this client does not know (ignored,
 * so a newer daemon can add notifications) and for malformed params.
 */
export function handleNotification(
  msg: Pick<JsonRpcNotification, 'method' | 'params'>,
  s: Stores = defaultStores,
): boolean {
  if (!isNotificationMethod(msg.method)) return false;
  if (typeof msg.params !== 'object' || msg.params === null) return false;
  const handler = handlers[msg.method] as (s: Stores, p: unknown) => void;
  handler(s, msg.params);
  return true;
}
