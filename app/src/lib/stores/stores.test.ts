// U-02: every 03 §7 notification updates the stores.
import { beforeEach, describe, expect, it } from 'vitest';
import { get } from 'svelte/store';
import type {
  Approval,
  Handoff,
  QuotaEntry,
  SessionSummary,
  StateClaimRecord,
  StateInfo,
  TimelineEvent,
} from '../protocol/generated';
import {
  NOTIFICATION_METHODS,
  isNotificationMethod,
  type NotificationMap,
  type NotificationMethod,
} from '../protocol/notifications';
import {
  MAX_NOTICES,
  MAX_TIMELINE_EVENTS,
  createStores,
  pendingForSession,
  stores as appStores,
  type Stores,
} from './index';
import { handleNotification, handledMethods } from './dispatch';

const working: StateInfo = { state: 'working', source: 'hook', since: 1000, seen: true };
const needsYou: StateInfo = {
  state: 'needsYou',
  needsYouKind: 'permission',
  source: 'hook',
  since: 2000,
  detail: 'Bash: npm install',
  seen: false,
};
const claim: StateClaimRecord = {
  state: 'needsYou',
  needsYouKind: 'permission',
  source: 'hook',
  at: 2000,
  accepted: true,
  detail: 'Bash: npm install',
};

function session(id: string, over: Partial<SessionSummary> = {}): SessionSummary {
  return {
    sessionId: id,
    name: `pane ${id}`,
    agent: 'claude',
    profileId: 'prf_default',
    cwd: 'C:\\repo',
    state: working,
    currentRunId: 'run_1',
    createdAt: 1,
    lastActivityAt: 1,
    resumable: true,
    live: true,
    capabilities: {
      statusSources: ['hook', 'osc7501'],
      approvals: 'answer',
      quota: 'vendor',
      resume: true,
      handoffLastMessage: 'stop_hook',
      hooks: 'active',
      osc7501: 'active',
      conptyHost: 'openconsole',
      launchMode: 'node_direct',
      selfChecks: { 'SC-H01': 'pass' },
    },
    pendingApprovals: 0,
    ...over,
  };
}

function approval(id: string, sessionId: string, over: Partial<Approval> = {}): Approval {
  return {
    approvalId: id,
    sessionId,
    agent: 'claude',
    channel: 'claude_hook',
    kind: 'command',
    toolName: 'Bash',
    options: ['allow_once', 'deny'],
    status: 'pending',
    createdAt: 10,
    ...over,
  };
}

function event(eventId: number, sessionId: string): TimelineEvent {
  return {
    eventId,
    sessionId,
    at: eventId * 10,
    kind: 'state',
    source: 'hook',
    summary: `event ${eventId}`,
  };
}

const quotaEntry: QuotaEntry = {
  agent: 'codex',
  profileId: 'prf_work',
  status: 'warn',
  windows: [{ id: 'primary', usedPercent: 81, windowMinutes: 300 }],
  source: 'codex_app_server',
  observedAt: 5,
};

const handoff: Handoff = {
  handoffId: 'hof_1',
  sourceSessionId: 'ses_a',
  sourceAgent: 'claude',
  targetAgent: 'codex',
  targetProfileId: 'prf_default',
  reason: 'limit_hit',
  status: 'ready',
  worktreePath: 'C:\\repo',
  dirtyCount: 2,
  packageDir: 'C:\\data\\handoffs\\hof_1',
  launchPrompt: 'Continue',
  summaryRequested: true,
  summaryCaptured: true,
  createdAt: 7,
};

function send<M extends NotificationMethod>(s: Stores, method: M, params: NotificationMap[M]) {
  expect(handleNotification({ method, params }, s)).toBe(true);
}

let s: Stores;
beforeEach(() => {
  s = createStores();
});

describe('notification table (03 §7)', () => {
  it('lists the 18 documented methods and has a handler for each', () => {
    expect(NOTIFICATION_METHODS).toHaveLength(18);
    expect([...handledMethods].sort()).toEqual([...NOTIFICATION_METHODS].sort());
    expect(isNotificationMethod('session.created')).toBe(true);
    expect(isNotificationMethod('session.unknownFuture')).toBe(false);
  });

  it('ignores unknown methods and malformed params without touching stores', () => {
    expect(handleNotification({ method: 'session.teleported', params: {} }, s)).toBe(false);
    expect(handleNotification({ method: 'session.created', params: null }, s)).toBe(false);
    expect(get(s.sessions)).toEqual({});
  });

  it('defaults to the application stores', () => {
    expect(handleNotification({ method: 'daemon.synced', params: { topic: 'agents' } })).toBe(true);
    expect(get(appStores.synced).has('agents')).toBe(true);
  });
});

describe('every notification updates the stores', () => {
  it('daemon.synced', () => {
    send(s, 'daemon.synced', { topic: 'sessions' });
    send(s, 'daemon.synced', { topic: 'approvals' });
    expect([...get(s.synced)].sort()).toEqual(['approvals', 'sessions']);
  });

  it('daemon.notice keeps the newest notices in order', () => {
    send(s, 'daemon.notice', {
      level: 'warn',
      code: 'hooks_blocked',
      message: 'm',
      sessionId: 'ses_a',
    });
    send(s, 'daemon.notice', { level: 'info', code: 'upgrade_pending', message: 'u' });
    const n = get(s.notices);
    expect(n.map((x) => x.code)).toEqual(['hooks_blocked', 'upgrade_pending']);
    expect(n[0].sessionId).toBe('ses_a');
    expect(n[1].seq).toBeGreaterThan(n[0].seq);
    for (let i = 0; i < MAX_NOTICES + 5; i++) {
      send(s, 'daemon.notice', { level: 'error', code: `c${i}`, message: '' });
    }
    expect(get(s.notices)).toHaveLength(MAX_NOTICES);
    expect(get(s.notices).at(-1)?.code).toBe(`c${MAX_NOTICES + 4}`);
  });

  it('agents.updated replaces the agent list', () => {
    send(s, 'agents.updated', {
      agents: [
        {
          agent: 'claude',
          displayName: 'Claude Code',
          minVersion: '2.1.295',
          supported: 'yes',
          capabilities: { hooks: 'yes' },
          capabilityText: {},
        },
      ],
    });
    expect(get(s.agents).map((a) => a.agent)).toEqual(['claude']);
    send(s, 'agents.updated', { agents: [] });
    expect(get(s.agents)).toEqual([]);
  });

  it('session.created and session.updated upsert the summary', () => {
    send(s, 'session.created', { session: session('ses_a') });
    expect(get(s.sessions).ses_a.name).toBe('pane ses_a');
    send(s, 'session.updated', { session: session('ses_a', { name: 'renamed' }) });
    expect(get(s.sessions).ses_a.name).toBe('renamed');
    expect(Object.keys(get(s.sessions))).toEqual(['ses_a']);
  });

  it('session.stateChanged updates state and the last claim', () => {
    send(s, 'session.created', { session: session('ses_a') });
    send(s, 'session.stateChanged', {
      sessionId: 'ses_a',
      state: needsYou,
      previous: working,
      claim,
    });
    expect(get(s.sessions).ses_a.state).toEqual(needsYou);
    expect(get(s.lastClaims).ses_a).toEqual(claim);
    // Unknown session: no phantom summary is created.
    send(s, 'session.stateChanged', {
      sessionId: 'ses_x',
      state: needsYou,
      previous: working,
      claim,
    });
    expect(get(s.sessions).ses_x).toBeUndefined();
  });

  it('session.exited marks the run exited (current run only)', () => {
    send(s, 'session.created', { session: session('ses_a') });
    send(s, 'session.exited', {
      sessionId: 'ses_a',
      runId: 'run_old',
      exit: { code: 1, reason: 'exited', at: 9 },
      resumable: false,
    });
    expect(get(s.sessions).ses_a.live).toBe(true);
    send(s, 'session.exited', {
      sessionId: 'ses_a',
      runId: 'run_1',
      exit: { code: 0, reason: 'exited', at: 10 },
      resumable: true,
    });
    const a = get(s.sessions).ses_a;
    expect(a.live).toBe(false);
    expect(a.exit).toEqual({ code: 0, reason: 'exited', at: 10 });
    expect(a.resumable).toBe(true);
  });

  it('session.removed drops the session and its per-session state', () => {
    send(s, 'session.created', { session: session('ses_a') });
    send(s, 'session.created', { session: session('ses_b') });
    send(s, 'approval.created', { approval: approval('apr_1', 'ses_a') });
    send(s, 'approval.created', { approval: approval('apr_2', 'ses_b') });
    send(s, 'timeline.appended', { events: [event(1, 'ses_a')] });
    send(s, 'session.stateChanged', {
      sessionId: 'ses_a',
      state: needsYou,
      previous: working,
      claim,
    });
    send(s, 'session.removed', { sessionId: 'ses_a' });
    expect(Object.keys(get(s.sessions))).toEqual(['ses_b']);
    expect(get(s.timelines).ses_a).toBeUndefined();
    expect(get(s.lastClaims).ses_a).toBeUndefined();
    expect(Object.keys(get(s.approvals))).toEqual(['apr_2']);
  });

  it('timeline.appended appends per session, ordered, deduplicated, capped', () => {
    send(s, 'timeline.appended', {
      events: [event(2, 'ses_a'), event(1, 'ses_a'), event(5, 'ses_b')],
    });
    send(s, 'timeline.appended', { events: [event(2, 'ses_a'), event(3, 'ses_a')] });
    expect(get(s.timelines).ses_a.map((e) => e.eventId)).toEqual([1, 2, 3]);
    expect(get(s.timelines).ses_b.map((e) => e.eventId)).toEqual([5]);
    const many = Array.from({ length: MAX_TIMELINE_EVENTS + 10 }, (_, i) =>
      event(100 + i, 'ses_c'),
    );
    send(s, 'timeline.appended', { events: many });
    const c = get(s.timelines).ses_c;
    expect(c).toHaveLength(MAX_TIMELINE_EVENTS);
    expect(c[0].eventId).toBe(110);
  });

  it('approval.created and approval.resolved drive the pending inbox', () => {
    send(s, 'approval.created', { approval: approval('apr_2', 'ses_a', { createdAt: 20 }) });
    send(s, 'approval.created', { approval: approval('apr_1', 'ses_b', { createdAt: 10 }) });
    expect(get(s.pendingApprovals).map((a) => a.approvalId)).toEqual(['apr_1', 'apr_2']);
    expect(pendingForSession(s, 'ses_a').map((a) => a.approvalId)).toEqual(['apr_2']);
    send(s, 'approval.resolved', {
      approval: approval('apr_2', 'ses_a', {
        createdAt: 20,
        status: 'allowed',
        resolvedAt: 30,
        resolvedBy: 'inbox',
      }),
    });
    expect(get(s.pendingApprovals).map((a) => a.approvalId)).toEqual(['apr_1']);
    expect(get(s.approvals).apr_2.status).toBe('allowed');
  });

  it('quota.updated keys entries by agent and profile', () => {
    send(s, 'quota.updated', { entry: quotaEntry });
    send(s, 'quota.updated', { entry: { ...quotaEntry, profileId: 'prf_default', status: 'ok' } });
    const q = get(s.quota);
    expect(q['codex:prf_work'].windows[0].usedPercent).toBe(81);
    expect(q['codex:prf_default'].status).toBe('ok');
  });

  it('handoff.updated upserts by id', () => {
    send(s, 'handoff.updated', { handoff });
    send(s, 'handoff.updated', { handoff: { ...handoff, status: 'launched', launchedAt: 8 } });
    expect(get(s.handoffs).hof_1.status).toBe('launched');
  });

  it('inventory.updated stores the snapshot per agent/profile with its operation', () => {
    send(s, 'inventory.updated', {
      operationId: 'op_1',
      snapshot: {
        snapshotId: 'inv_1',
        agent: 'gemini',
        profileId: 'prf_default',
        takenAt: 3,
        items: [],
        errors: [{ origin: 'settings', message: 'unreadable' }],
      },
    });
    const e = get(s.inventory)['gemini:prf_default'];
    expect(e.operationId).toBe('op_1');
    expect(e.snapshot.errors).toHaveLength(1);
  });

  it('footprint.completed records baseline and check results', () => {
    send(s, 'footprint.completed', { operationId: 'op_b', kind: 'baseline' });
    send(s, 'footprint.completed', {
      operationId: 'op_c',
      kind: 'check',
      result: {
        checkId: 'fpc_1',
        profileId: 'prf_default',
        at: 4,
        baselineAt: 3,
        verdict: 'pass',
        filesChecked: 12,
        changes: [],
      },
    });
    const f = get(s.footprint);
    expect(f.op_b).toEqual({ operationId: 'op_b', kind: 'baseline', result: undefined });
    expect(f.op_c.result?.verdict).toBe('pass');
  });

  it('term.snapshotDone, term.titleChanged and term.closed update the stream', () => {
    send(s, 'term.snapshotDone', { streamId: 3, seq: 4096 });
    send(s, 'term.titleChanged', { streamId: 3, title: 'build: running' });
    send(s, 'term.closed', { streamId: 3, reason: 'exited' });
    send(s, 'term.titleChanged', { streamId: 4, title: 'other' });
    expect(get(s.terms)[3]).toEqual({
      streamId: 3,
      snapshotDoneSeq: 4096,
      title: 'build: running',
      closed: 'exited',
    });
    expect(get(s.terms)[4]).toEqual({ streamId: 4, title: 'other' });
  });
});

describe('the example from 03 §7', () => {
  it('applies the documented session.stateChanged JSON', () => {
    send(s, 'session.created', { session: session('ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X') });
    const msg = JSON.parse(
      '{"jsonrpc":"2.0","method":"session.stateChanged","params":{"sessionId":"ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X","state":{"state":"needsYou","needsYouKind":"permission","source":"hook","since":1765181200000,"detail":"Bash: npm install","seen":true},"previous":{"state":"working","source":"hook","since":1765181100000,"seen":true},"claim":{"state":"needsYou","needsYouKind":"permission","source":"hook","at":1765181200000,"accepted":true,"detail":"Bash: npm install"}}}',
    );
    expect(handleNotification(msg, s)).toBe(true);
    const st = get(s.sessions).ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X.state;
    expect(st.state).toBe('needsYou');
    expect(st.needsYouKind).toBe('permission');
    expect(get(s.lastClaims).ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X.accepted).toBe(true);
  });
});
