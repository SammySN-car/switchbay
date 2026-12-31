// Plain-language titles, hints and controls for the daemon's config keys (docs/10 §7).
// The Settings page is still generated from `config.get`, so a key missing here is shown with a
// generated title instead of disappearing.

export type Kind = 'bool' | 'number' | 'text' | 'choice' | 'list' | 'json' | 'long';

export type Meta = {
  title: string;
  hint?: string;
  unit?: string;
  kind?: Kind;
  choices?: [value: string, label: string][];
  /** Wide control (prompts, JSON). */
  wide?: boolean;
};

export type Section = { id: string; title: string; blurb: string; groups: string[] };

/** Sections in the order people reach for them. Technical groups follow under "Advanced". */
export const SECTIONS: Section[] = [
  { id: 'general', title: 'General', blurb: 'The background service and language.', groups: ['general'] },
  { id: 'terminal', title: 'Terminal', blurb: 'How the terminal panes look and behave.', groups: ['terminal'] },
  { id: 'notifications', title: 'Notifications', blurb: 'Windows toasts and the global shortcut.', groups: ['notifications'] },
  { id: 'approvals', title: 'Approvals', blurb: 'How long an approval waits for you.', groups: ['approvals'] },
  { id: 'quota', title: 'Quota', blurb: 'When Switchbay warns and offers a handoff.', groups: ['quota'] },
  { id: 'handoff', title: 'Handoff', blurb: 'Moving a task from one agent to another.', groups: ['handoff'] },
  { id: 'updates', title: 'Updates', blurb: 'Checking GitHub for new Switchbay releases.', groups: ['updates'] },
];

export const ADVANCED: Section = {
  id: 'advanced', title: 'Advanced', blurb: 'Timings, privacy, retention and logging. The defaults suit most people.',
  groups: ['state', 'privacy', 'retention', 'logging', 'launcher', 'footprint'],
};

export const GROUP_TITLES: Record<string, string> = {
  state: 'State detection', privacy: 'Privacy', retention: 'Keeping history', logging: 'Logging',
  launcher: 'Launching programs', footprint: 'Footprint checks',
};

export const AGENT_NAMES: Record<string, string> = {
  claude: 'Claude Code', codex: 'Codex', agy: 'Antigravity CLI', gemini: 'Gemini CLI',
};
export const AGENT_ORDER = ['claude', 'codex', 'agy', 'gemini'];

const sec = (hint: string, title: string): Meta => ({ title, hint, unit: 'seconds', kind: 'number' });
const ms = (hint: string, title: string): Meta => ({ title, hint, unit: 'milliseconds', kind: 'number' });
const days = (title: string, hint?: string): Meta => ({ title, hint, unit: 'days', kind: 'number' });

export const META: Record<string, Meta> = {
  'general.start_daemon_at_login': { title: 'Start the background service when I sign in', hint: 'Lets sessions and quota tracking run before you open the window.' },
  'general.daemon_idle_exit_s': sec('How long the service waits with nothing running before it exits.', 'Stop the background service when idle'),
  'general.language': { title: 'Language', hint: 'Interface language code.', kind: 'text' },

  'terminal.font_family': { title: 'Font', hint: 'A font installed on this computer, with fallbacks.', kind: 'text', wide: true },
  'terminal.font_size': { title: 'Font size', hint: 'Between 6 and 72.', unit: 'px', kind: 'number' },
  'terminal.theme': { title: 'Colour scheme', hint: 'Use follow-app to match Switchbay, or a preset name.', kind: 'text' },
  'terminal.scrollback_lines': { title: 'Scrollback', hint: 'Lines kept above the visible screen.', unit: 'lines', kind: 'number' },
  'terminal.persist_scrollback': { title: 'Keep scrollback after a session ends', hint: 'Lets you read an old session; costs disk space.' },
  'terminal.raw_ring_bytes': { title: 'Output buffer', hint: 'Recent raw output kept per session so a window can reconnect and redraw.', unit: 'bytes', kind: 'number' },
  'terminal.max_live_terminals': { title: 'Most live terminals at once', hint: 'Between 1 and 32.', kind: 'number' },
  'terminal.confirm_paste_chars': { title: 'Ask before large pastes', hint: 'Pastes longer than this need a confirmation.', unit: 'characters', kind: 'number' },
  'terminal.passthrough_chords': { title: 'Keys that go to the program', hint: 'Shortcuts Switchbay leaves alone, as a list such as ["Ctrl+K"].', kind: 'list', wide: true },
  'terminal.shift_enter': { title: 'Shift+Enter for each agent', hint: 'One of lf, esc_cr, cr or backslash_cr per agent.', kind: 'json', wide: true },

  'notifications.enabled': { title: 'Show Windows notifications' },
  'notifications.on_done': { title: 'Notify when a session finishes' },
  'notifications.global_jump_hotkey': { title: 'Global shortcut: jump to the next waiting session', hint: 'Works from any app. Leave empty to turn it off.', kind: 'text' },

  'approvals.timeout_s': sec('How long an approval waits for you before it is marked timed out (15 to 600).', 'Approval timeout'),
  'approvals.sequential_hold_s': sec('For Claude: how long a request is held while the agent’s own dialog may still be waiting (5 to 60).', 'Hold time for Claude approvals'),
  'approvals.hold_without_ui': { title: 'Keep waiting when no window is open', hint: 'Otherwise the question goes straight back to the agent’s own prompt.' },

  'quota.warn_percent': { title: 'Warn me at', hint: 'Usage level that shows “Near limit”.', unit: '%', kind: 'number' },
  'quota.handoff_percent': { title: 'Offer a handoff at', hint: 'Usage level that suggests moving the task to another agent.', unit: '%', kind: 'number' },

  'handoff.offer_on_done': { title: 'Offer a handoff when a session finishes' },
  'handoff.auto_exclude': { title: 'Keep handoff files out of git without asking', hint: 'Adds /.switchbay/ to .git/info/exclude in the repository.' },
  'handoff.auto_complete_on_done': { title: 'Mark the handoff complete when the new session finishes' },
  'handoff.launch_prompt': { title: 'First message to the next agent', hint: 'Placeholders such as {handoffId} are filled in for you.', kind: 'long', wide: true },
  'handoff.summary_prompt': { title: 'Summary request to the source agent', kind: 'long', wide: true },

  'updates.check': { title: 'Check GitHub for new releases', hint: 'The only network call Switchbay makes by itself.' },
  'updates.channel': { title: 'Release channel', kind: 'choice', choices: [['stable', 'Stable'], ['beta', 'Beta']] },

  'state.starting_timeout_s': sec('How long a new session may stay “Starting”.', 'Starting timeout'),
  'state.override_grace_ms': ms('Pause before a heuristic can replace a hook-reported state.', 'Override grace'),
  'state.hint_ttl_s': sec('How long a hint from the screen stays valid.', 'Hint lifetime'),
  'state.heuristic_working_ttl_ms': ms('How long output counts as “Working”.', 'Working lifetime'),
  'state.heuristic_quiet_ms': ms('Quiet time before a session counts as idle.', 'Quiet time'),
  'state.working_unknown_after_s': sec('A session that stays “Working” this long is shown as unknown.', 'Working too long'),
  'state.stale_badge_after_s': sec('When the “stale” badge appears.', 'Stale after'),

  'privacy.store_prompts': { title: 'Remember prompts in the timeline', hint: 'Off by default; prompts are never sent anywhere.' },
  'privacy.store_raw_payloads': { title: 'Keep full hook payloads', hint: 'For debugging only. Larger database.' },
  'privacy.redact_patterns': { title: 'Extra patterns to redact', hint: 'Regular expressions, added to the built-in ones.', kind: 'list', wide: true },

  'retention.timeline_days': days('Timeline events'),
  'retention.claims_days': days('Quota claims'),
  'retention.transitions_days': days('State changes'),
  'retention.approvals_days': days('Approvals'),
  'retention.quota_days': days('Quota samples'),
  'retention.inventory_keep': { title: 'Inventory snapshots kept', hint: 'Per agent, profile and repository.', kind: 'number' },
  'retention.footprint_days': days('Footprint checks'),
  'retention.removed_sessions_days': days('Removed sessions', 'How long a removed session can be restored.'),
  'retention.scrollback_days': days('Saved scrollback'),

  'logging.level': { title: 'Log detail', kind: 'choice', choices: [['error', 'Errors only'], ['warn', 'Warnings'], ['info', 'Normal'], ['debug', 'Debug'], ['trace', 'Trace']] },
  'logging.max_files': { title: 'Log files kept', kind: 'number' },

  'launcher.npm_shim_mode': { title: 'npm launchers', hint: 'How npm-installed agents are started.', kind: 'choice', choices: [['auto', 'Automatic'], ['cmd', 'Always through cmd.exe']] },
  'launcher.extra_search_dirs': { title: 'Extra folders to find agents in', kind: 'list', wide: true },

  'footprint.auto_check': { title: 'Check what a session changed outside its folder' },
  'footprint.extra_watch_paths': { title: 'Extra paths to watch', kind: 'list', wide: true },

  // Per agent: keys are agents.<id>.<name>; matched by name in `agentMeta`.
};

const AGENT_FIELD: Record<string, Meta> = {
  enabled: { title: 'Use this agent' },
  path: { title: 'Program path', hint: 'Leave empty to find it automatically.', kind: 'text', wide: true },
  env: { title: 'Extra environment variables', hint: 'JSON object, e.g. {"NAME": "value"}. Credentials cannot be set here.', kind: 'json', wide: true },
  hooks_transport: { title: 'Hook delivery', hint: 'How Claude Code reports events.', kind: 'choice', choices: [['auto', 'Automatic'], ['http', 'Local HTTP'], ['command', 'Command']] },
  agents_json: { title: 'Read the session registry', hint: 'Fallback source of state for Claude Code.' },
  agents_json_interval_s: sec('How often the registry is read.', 'Registry refresh'),
  keep_node_options: { title: 'Keep NODE_OPTIONS', hint: 'Pass your NODE_OPTIONS through to the agent.' },
  integration: { title: 'Integration', kind: 'choice', choices: [] },
  allow_unpinned_app_server: { title: 'Use the app server with untested Codex versions' },
  osc7501: { title: 'Terminal status signal (OSC 7501)', kind: 'choice', choices: [['auto', 'Automatic'], ['force', 'Always on']] },
  tool_hooks: { title: 'Hook every tool call', hint: 'More detail in the timeline; slower.' },
};

const INTEGRATION: Record<string, [string, string][]> = {
  codex: [['app_server', 'App server'], ['tui', 'Terminal only']],
  agy: [['tui', 'Terminal only'], ['tui+hooks', 'Terminal and hooks']],
};

function guessUnit(name: string): string | undefined {
  if (name.endsWith('_ms')) return 'milliseconds';
  if (name.endsWith('_s')) return 'seconds';
  if (name.endsWith('_days')) return 'days';
  return undefined;
}

function humanise(name: string): string {
  const text = name.replace(/_(s|ms|days)$/, '').replaceAll('_', ' ');
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Title, hint and control for one config key, falling back to a generated title. */
export function metaFor(key: string, value: unknown): Meta {
  const known = META[key];
  if (known) return { kind: kindOf(value), ...known };
  const [scope, agent, name] = key.split('.');
  if (scope === 'agents' && agent && name && AGENT_FIELD[name]) {
    const meta = { kind: kindOf(value), ...AGENT_FIELD[name] };
    if (name === 'integration') meta.choices = INTEGRATION[agent] ?? [];
    return meta;
  }
  return { title: humanise(key.split('.').at(-1) ?? key), unit: guessUnit(key), kind: kindOf(value) };
}

function kindOf(value: unknown): Kind {
  if (typeof value === 'boolean') return 'bool';
  if (typeof value === 'number') return 'number';
  if (Array.isArray(value)) return 'list';
  if (value && typeof value === 'object') return 'json';
  return 'text';
}
