import type { AgentId } from '../protocol/generated';

type EnterMapping = 'lf' | 'esc_cr' | 'cr' | 'backslash_cr';

const defaults: Record<AgentId, EnterMapping> = {
  claude: 'lf',
  codex: 'esc_cr',
  gemini: 'cr',
  agy: 'cr',
  generic: 'cr',
};

const enterBytes: Record<EnterMapping, string> = {
  lf: '\n',
  esc_cr: '\x1b\r',
  cr: '\r',
  backslash_cr: '\\\r',
};

export function multilineEnter(agent: AgentId, mapping = defaults[agent]): string {
  return enterBytes[mapping];
}

export function copyOrInterrupt(selection: string, shift: boolean): 'copy' | 'interrupt' {
  return shift || selection !== '' ? 'copy' : 'interrupt';
}

export function needsPasteConfirmation(text: string, maxChars = 5000): boolean {
  return text.length > maxChars || text.split(/\r\n|\n|\r/, 51).length > 50;
}
