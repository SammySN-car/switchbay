// Generic presets (05 §5, 10 §7 `[[generic.presets]]`, FR-112, G-01).
import { validateExtra } from '../launch/validation';

export type Preset = {
  id: string; display_name: string; command: string; args: string[]; resume_args: string[];
  initial_prompt_args: string[]; env: Record<string, string>; prompt_patterns: string[]; enabled: boolean;
};

/** Built-in presets: command name only, no flags, no prompt patterns (05 §5, U-30). */
export const BUILTIN: { id: string; display_name: string }[] = [
  { id: 'opencode', display_name: 'OpenCode' },
  { id: 'aider', display_name: 'Aider' },
  { id: 'copilot', display_name: 'GitHub Copilot CLI' },
  { id: 'amp', display_name: 'Amp' },
  { id: 'qwen', display_name: 'Qwen Code' },
];

export function blank(id = '', display_name = ''): Preset {
  return { id, display_name, command: id, args: [], resume_args: [], initial_prompt_args: [], env: {},
    prompt_patterns: [], enabled: true };
}

export function normalise(value: unknown): Preset {
  const raw = (value ?? {}) as Partial<Preset>;
  const list = (v: unknown) => Array.isArray(v) ? v.map(String) : [];
  return {
    id: String(raw.id ?? ''), display_name: String(raw.display_name ?? ''), command: String(raw.command ?? ''),
    args: list(raw.args), resume_args: list(raw.resume_args), initial_prompt_args: list(raw.initial_prompt_args),
    env: Object.fromEntries(Object.entries(raw.env ?? {}).map(([k, v]) => [k, String(v)])),
    prompt_patterns: list(raw.prompt_patterns), enabled: raw.enabled === true,
  };
}

/** One entry per non-blank line, trimmed. */
export const lines = (text: string) => text.split(/\r?\n/u).map((line) => line.trim()).filter(Boolean);

/** `NAME=value` lines; returns the first malformed line as an error. */
export function parseEnv(text: string): { env: Record<string, string> } | { bad: string } {
  const env: Record<string, string> = {};
  for (const line of lines(text)) {
    const equals = line.indexOf('=');
    if (equals <= 0) return { bad: line };
    env[line.slice(0, equals).trim()] = line.slice(equals + 1);
  }
  return { env };
}

/**
 * Client-side checks before `config.set`. The daemon validates again (forbidden flags in every
 * argument list, reserved env names, regex syntax) and its `-32060` message is shown as is.
 */
export function problem(preset: Preset, others: Preset[]): string | null {
  if (!preset.id) return 'Enter an ID.';
  if (!/^[A-Za-z0-9._-]+$/u.test(preset.id)) return 'The ID may contain only letters, digits, -, _ and .';
  if (others.some((other) => other.id.toLowerCase() === preset.id.toLowerCase())) {
    return `The ID ${preset.id} is already used by another preset.`;
  }
  if (!preset.command) return 'Enter the command to run.';
  for (const [label, args] of [['Arguments', preset.args], ['Resume arguments', preset.resume_args],
    ['Initial prompt arguments', preset.initial_prompt_args]] as const) {
    const bad = validateExtra('generic', [...args]);
    if (bad) return `${label}: ${bad} is not allowed (Switchbay never bypasses approvals).`;
  }
  if (preset.initial_prompt_args.length && !preset.initial_prompt_args.some((a) => a.includes('{prompt}'))) {
    return 'Initial prompt arguments must contain {prompt}.';
  }
  return null;
}
