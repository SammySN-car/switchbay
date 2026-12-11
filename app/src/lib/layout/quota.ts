// Title-bar quota placeholder (09 §2); the real strip is Q-02.
import type { AgentId, QuotaEntry } from '../protocol/generated';

export const AGENT_LABEL: Record<AgentId, string> = {
  claude: 'Claude',
  codex: 'Codex',
  gemini: 'Gemini',
  agy: 'Antigravity',
  generic: 'Custom',
};

/** One compact label per (agent, profile): `Claude(work) 5h 78%`, or `unknown`. */
export function quotaLabel(e: QuotaEntry): string {
  const who =
    e.profileId === 'prf_default' ? AGENT_LABEL[e.agent] : `${AGENT_LABEL[e.agent]}(${e.profileId})`;
  const w = e.windows[0];
  if (e.status === 'unknown' || !w) return `${who} quota unknown`;
  return `${who} ${w.id} ${Math.round(w.usedPercent)}%`;
}
