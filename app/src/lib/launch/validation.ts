import type { AgentId, AgentInfo } from '../protocol/generated';

const settings: Record<Exclude<AgentId, 'generic'>, {
  switches: string[];
  lists: string[];
  values: string[];
}> = {
  claude: {
    switches: ['--strict-mcp-config', '--verbose'],
    lists: ['--debug', '--allowedTools', '--disallowedTools', '--add-dir', '--mcp-config'],
    values: ['--model', '--effort', '--agent', '--permission-mode', '--setting-sources', '--fallback-model'],
  },
  codex: {
    switches: ['--search', '--no-alt-screen'], lists: [],
    values: ['-m', '--model', '-p', '--profile', '-s', '--sandbox', '-a', '--ask-for-approval', '--add-dir', '--enable', '--disable', '-c'],
  },
  gemini: {
    switches: ['-s', '--sandbox', '--screen-reader', '-d', '--debug', '--skip-trust'],
    lists: ['--include-directories', '-e', '--extensions', '--policy'],
    values: ['-m', '--approval-mode'],
  },
  agy: {
    switches: ['--sandbox'], lists: [],
    values: ['--model', '--effort', '--agent', '--add-dir', '--mode', '--project', '--new-project', '--log-file'],
  },
};

const forbidden = new Set([
  '--dangerously-skip-permissions', '--allow-dangerously-skip-permissions',
  '--dangerously-bypass-approvals-and-sandbox', '--dangerously-bypass-hook-trust',
  '--approve-for-me', '--yolo', '--bare', '--safe-mode', '--acp', '--experimental-acp',
  '--auto', '--full-auto', '-y',
]);

function acceptsValue(agent: AgentId, flag: string, value: string): boolean {
  if (value === '' || value.startsWith('-') || value.includes('\0')) return false;
  if (agent === 'claude' && flag === '--permission-mode') {
    return ['default', 'acceptEdits', 'plan', 'manual'].includes(value);
  }
  if (agent === 'gemini' && flag === '--approval-mode') return ['default', 'plan'].includes(value);
  if (agent === 'agy' && flag === '--mode') return ['plan', 'accept-edits'].includes(value);
  if (agent === 'codex') {
    if (flag === '-a' || flag === '--ask-for-approval') return value === 'on-request';
    if (flag === '-s' || flag === '--sandbox') return ['read-only', 'workspace-write'].includes(value);
    if (flag === '-c') {
      const clean = value.replace(/[\s'"]/gu, '').toLowerCase();
      const equals = clean.indexOf('=');
      return equals > 0 && !['tui.notification_condition', 'tui.notification_method', 'tui.notifications'].includes(clean.slice(0, equals))
        && !['approval', 'sandbox_mode=danger', 'trust_level'].some((part) => clean.includes(part));
    }
  }
  return true;
}

/** Mirrors the adapter's argv validation. The daemon checks the same arguments before spawn. */
export function validateExtra(agent: AgentId, args: string[]): string | null {
  for (let i = 0; i < args.length; i += 1) {
    const raw = args[i];
    const equals = raw.indexOf('=');
    const flag = equals === -1 ? raw : raw.slice(0, equals);
    const inline = equals === -1 ? undefined : raw.slice(equals + 1);
    if (raw.includes('\0') || forbidden.has(flag.toLowerCase())) return flag.split('\0')[0];
    if (agent === 'generic') {
      const value = (inline ?? args[i + 1])?.toLowerCase();
      if (
        (['-a', '--ask-for-approval'].includes(flag) && value === 'never') ||
        (flag === '--approval-mode' && ['yolo', 'auto_edit'].includes(value ?? '')) ||
        (flag === '--permission-mode' && ['bypasspermissions', 'auto', 'dontask'].includes(value ?? ''))
      ) return flag;
      continue;
    }
    const rules = settings[agent];
    if (rules.switches.includes(flag) && inline === undefined) continue;
    if (rules.lists.includes(flag)) {
      if (inline === undefined) {
        while (i + 1 < args.length && !args[i + 1].startsWith('-')) {
          i += 1;
          if (args[i].includes('\0')) return flag;
        }
      }
      continue;
    }
    if (!rules.values.includes(flag) || !acceptsValue(agent, flag, inline ?? args[++i] ?? '')) return flag;
  }
  return null;
}

const shimPunctuation = " .,:;/\\-_()[]'?!@#+=*~";

export function promptError(agent: AgentInfo | undefined, text: string): string {
  const shim = agent?.launch === 'cmd' || agent?.launch === 'node_direct'
    || agent?.kind === 'cmd_shim' || agent?.kind === 'bat_shim';
  const limit = shim ? 1000 : 2000;
  if ([...text].length > limit) return `Use at most ${limit} characters.`;
  if (text.trimStart().startsWith('-')) return 'Start the prompt with text so the agent cannot interpret it as an option.';
  if (shim && [...text].some((character) => !/^[\p{L}\p{N}]$/u.test(character) && !shimPunctuation.includes(character))) {
    return 'Use letters, numbers, spaces and safe punctuation. Quotes, shell operators and newlines are unavailable for this launcher.';
  }
  return text.includes('\0') ? 'The prompt contains a NUL character.' : '';
}
