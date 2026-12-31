// Design-time sample data. Loaded only by `vite dev` with `?fixtures` in the address (see
// main.ts), so a design pass can be previewed in a normal browser without the daemon. The
// dynamic import is dropped from release builds.
import { stores } from '../lib/stores';
import { profilesById } from '../lib/profiles/state';
import { preference, type Theme } from '../styles/theme';
import type {
  Approval, Handoff, Profile, QuotaEntry, SessionSummary, StateName,
} from '../lib/protocol/generated';

const NOW = Date.now();
const minutes = (n: number) => NOW - n * 60_000;

const capabilities = {
  statusSources: ['hook'], approvals: 'full', quota: 'statusline', resume: true,
  handoffLastMessage: 'hook', hooks: 'ok', osc7501: 'ok', conptyHost: 'inbox', launchMode: 'direct',
  selfChecks: {},
} as unknown as SessionSummary['capabilities'];

function session(
  n: number, name: string, agent: SessionSummary['agent'], profileId: string, repo: string, branch: string,
  state: StateName, detail: string | undefined, extra: Partial<SessionSummary> = {},
): SessionSummary {
  return {
    sessionId: `ses_${String(n).padStart(2, '0')}`, name, agent, profileId,
    cwd: `C:\\work\\${repo}`, repoRoot: `C:\\work\\${repo}`, branch, headCommit: 'a5cc568', dirtyCount: n % 4,
    state: { state, source: 'hook', since: minutes(n * 3), detail, seen: state !== 'needsYou' && state !== 'done' },
    createdAt: minutes(90 + n), lastActivityAt: minutes(n), resumable: true, live: state !== 'exited',
    capabilities, pendingApprovals: state === 'needsYou' ? 1 : 0, agentVersion: '1.0.0', ...extra,
  } as SessionSummary;
}

const sessions: SessionSummary[] = [
  session(1, 'Fix flaky pipe test', 'claude', 'prf_default', 'switchbay', 'fix/pipe-flake', 'needsYou', 'Write needs approval'),
  session(2, 'Refactor store writer', 'codex', 'prf_codex2', 'switchbay', 'refactor/writer', 'working', undefined),
  session(3, 'Draft release notes', 'claude', 'prf_default', 'switchbay', 'main', 'idle', undefined),
  session(4, 'API pagination', 'gemini', 'prf_default', 'billing-api', 'feat/pagination', 'working', undefined),
  session(5, 'Migrate to vitest', 'claude', 'prf_work', 'web-app', 'chore/vitest', 'done', 'Finished: 42 files changed'),
  session(6, 'Investigate OOM', 'agy', 'prf_default', 'billing-api', 'main', 'error', 'Rate limit reached', {
    state: { state: 'error', errorKind: 'rate_limit', source: 'hook', since: minutes(14), detail: 'Rate limit reached', seen: false },
  } as Partial<SessionSummary>),
  session(7, 'Trust prompt', 'codex', 'prf_default', 'web-app', 'main', 'starting', undefined),
  session(8, 'Old spike', 'claude', 'prf_default', 'scratch', 'main', 'exited', undefined),
  ...['Add retry to uploader', 'Tidy CI cache keys', 'Rename config keys', 'Write migration guide', 'Profile cold start'].map((name, i) =>
    session(9 + i, name, i % 2 ? 'codex' : 'claude', 'prf_default', 'web-app', `task/${i}`, 'exited', undefined,
      { exit: { reason: 'daemon_lost', at: minutes(30 + i) } } as unknown as Partial<SessionSummary>)),
];

const profiles: Profile[] = [
  { profileId: 'prf_default', name: 'Default', color: '#5b8def', isDefault: true, createdAt: minutes(9000) },
  { profileId: 'prf_work', name: 'Work', color: '#e0833b', isDefault: false, createdAt: minutes(5000) },
  { profileId: 'prf_codex2', name: 'Codex 2', color: '#38b583', isDefault: false, createdAt: minutes(300) },
];

const window5h = (used: number) => ({ id: 'five_hour', usedPercent: used, windowMinutes: 300, resetsAt: NOW + 2.2 * 3_600_000 });
const weekly = (used: number) => ({ id: 'seven_day', usedPercent: used, windowMinutes: 10_080, resetsAt: NOW + 3.4 * 86_400_000 });
const quota: QuotaEntry[] = [
  { agent: 'claude', profileId: 'prf_default', status: 'warn', source: 'claude_statusline', observedAt: NOW - 4000, windows: [window5h(78), weekly(41)],
    sessionCostUsd: [{ sessionId: 'ses_01', usd: 2.4 }, { sessionId: 'ses_03', usd: 0.35 }],
    tokens: [{ sessionId: 'ses_01', input: 26_623, cached: 30_255, output: 4 }, { sessionId: 'ses_03', input: 1_200, cached: 48_000, output: 310 }] },
  { agent: 'claude', profileId: 'prf_work', status: 'ok', source: 'claude_statusline', observedAt: NOW - 9000, windows: [window5h(12), weekly(8)] },
  { agent: 'codex', profileId: 'prf_codex2', status: 'ok', source: 'codex_app_server', observedAt: NOW - 3000, windows: [window5h(33)] },
  { agent: 'gemini', profileId: 'prf_default', status: 'unknown', source: 'none', windows: [], unknownReason: 'Gemini CLI shows usage only when its daily limit is reached' },
  { agent: 'agy', profileId: 'prf_default', status: 'limit', source: 'agy_usage', observedAt: NOW - 60_000, windows: [{ id: 'five_hour', usedPercent: 100, windowMinutes: 300, resetsAt: NOW + 0.6 * 3_600_000 }] },
] as QuotaEntry[];

const approvals: Approval[] = [
  { approvalId: 'apr_1', sessionId: 'ses_01', agent: 'claude', channel: 'claude_hook', kind: 'file_change', toolName: 'Write',
    input: { file_path: 'crates/sb-ipc/tests/pipe.rs', content: 'use std::time::Duration;\n// …' }, cwd: 'C:\\work\\switchbay',
    options: ['allow_once', 'allow_session', 'deny', 'deny_with_message'], status: 'pending', createdAt: minutes(1), expiresAt: NOW + 19_000 },
  { approvalId: 'apr_2', sessionId: 'ses_02', agent: 'codex', channel: 'codex_app_server', kind: 'command', toolName: 'shell',
    input: { command: 'cargo test -p sb-store --no-fail-fast' }, cwd: 'C:\\work\\switchbay',
    options: ['allow_once', 'allow_session', 'deny', 'cancel_turn'], status: 'pending', createdAt: minutes(3) },
  { approvalId: 'apr_3', sessionId: 'ses_04', agent: 'gemini', channel: 'alert_only', kind: 'question', reason: 'Gemini is asking which environment to deploy to',
    options: ['answer_in_pane'], status: 'pending', createdAt: minutes(6) },
] as unknown as Approval[];

const handoffs: Handoff[] = [
  { handoffId: 'hof_1', sourceSessionId: 'ses_06', sourceAgent: 'agy', targetAgent: 'claude', targetProfileId: 'prf_work', targetSessionId: 'ses_05',
    reason: 'limit_hit', status: 'launched', worktreePath: 'C:\\work\\billing-api', branch: 'main', headCommit: 'a5cc568', dirtyCount: 2,
    packageDir: 'C:\\work\\billing-api\\.switchbay\\hof_1', launchPrompt: 'Continue the OOM investigation', summaryRequested: true, summaryCaptured: true,
    createdAt: minutes(40), launchedAt: minutes(39) },
] as unknown as Handoff[];

export function loadFixtures(): void {
  const theme = new URLSearchParams(location.search).get('theme');
  if (theme) preference.set(theme as Theme);
  stores.sessions.set(Object.fromEntries(sessions.map((s) => [s.sessionId, s])));
  stores.quota.set(Object.fromEntries(quota.map((q) => [`${q.agent}:${q.profileId}`, q])));
  stores.approvals.set(Object.fromEntries(approvals.map((a) => [a.approvalId, a])));
  stores.handoffs.set(Object.fromEntries(handoffs.map((h) => [h.handoffId, h])));
  profilesById.set(Object.fromEntries(profiles.map((p) => [p.profileId, p])));
}

/** Answers the daemon calls the screens make on load, so they show content in a plain browser. */
export function installMock(): void {
  const answers: Record<string, unknown> = {
    'daemon.ping': { pid: 1, version: '0.1.0' },
    'ui.state.get': { value: null },
    'profile.list': { profiles },
    'profile.authStatus': { profileId: 'prf_default', statuses: [
      { agent: 'claude', state: 'signed_in', method: 'oauth' }, { agent: 'codex', state: 'signed_in', method: 'chatgpt' },
      { agent: 'gemini', state: 'signed_out' }, { agent: 'agy', state: 'unknown', note: 'Sign in once to check' },
    ] },
    'config.get': { config: {
      general: { start_daemon_at_login: false, daemon_idle_exit_s: 300, language: 'en' },
      terminal: { scrollback_lines: 10000, raw_ring_bytes: 4194304, persist_scrollback: false, font_family: '"Cascadia Mono", Consolas, monospace', font_size: 13, theme: 'follow-app', shift_enter: { agy: 'cr', claude: 'lf', codex: 'esc_cr' }, confirm_paste_chars: 5000, passthrough_chords: [], max_live_terminals: 8 },
      launcher: { npm_shim_mode: 'auto', extra_search_dirs: [] },
      state: { starting_timeout_s: 20, override_grace_ms: 2000, hint_ttl_s: 30, heuristic_working_ttl_ms: 1500, heuristic_quiet_ms: 3000, working_unknown_after_s: 600, stale_badge_after_s: 120 },
      approvals: { timeout_s: 120, sequential_hold_s: 20, hold_without_ui: false },
      quota: { warn_percent: 80, handoff_percent: 95 },
      handoff: { offer_on_done: false, auto_exclude: false, auto_complete_on_done: true, launch_prompt: 'Read .switchbay/handoffs/{handoffId}/HANDOFF.md and continue the task it describes. First restate the task and the next step.', summary_prompt: 'Please write a handoff summary for another coding agent: the goal, what is done, what is left, and any traps.' },
      notifications: { enabled: true, on_done: true, global_jump_hotkey: '' },
      privacy: { store_prompts: false, store_raw_payloads: false, redact_patterns: [] },
      footprint: { auto_check: true, extra_watch_paths: [] },
      updates: { check: true, channel: 'stable' },
      logging: { level: 'info', max_files: 10 },
      retention: { timeline_days: 30, claims_days: 7, transitions_days: 30, approvals_days: 90, quota_days: 14, inventory_keep: 10, footprint_days: 90, removed_sessions_days: 7, scrollback_days: 7 },
      agents: {
        claude: { enabled: true, path: '', env: {}, hooks_transport: 'auto', agents_json: true, agents_json_interval_s: 15, keep_node_options: false },
        codex: { enabled: true, path: '', env: {}, integration: 'app_server', allow_unpinned_app_server: false, keep_node_options: false },
        agy: { enabled: true, path: '', env: {}, integration: 'tui', osc7501: 'auto' },
        gemini: { enabled: true, path: '', env: {}, tool_hooks: false, keep_node_options: false },
      },
    }, path: 'C:\\Users\\you\\AppData\\Local\\Switchbay\\config.toml' },
    'handoff.list': { handoffs },
    'approval.list': { approvals },
    'agents.list': { agents: [] },
  };
  const w = window as unknown as { __TAURI_INTERNALS__: unknown };
  w.__TAURI_INTERNALS__ = {
    transformCallback: () => 0,
    invoke: async (cmd: string, args?: { method?: string }) => {
      if (cmd !== 'rpc') return undefined;
      const method = args?.method ?? '';
      if (method in answers) return answers[method];
      throw new Error(`no sample answer for ${method}`);
    },
  };
}
