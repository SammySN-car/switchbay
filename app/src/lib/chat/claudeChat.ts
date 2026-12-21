// Claude chat window (09 §14): opens claude.ai beside the panes and copies a pane's screen text
// so the user can paste it into the chat. Nothing is sent to the page by Switchbay.
import { invoke } from '@tauri-apps/api/core';
import { rpc } from '../rpc';

export function openClaudeChat(call: typeof invoke = invoke): Promise<unknown> {
  return call('open_claude_chat');
}

/** Opens the ChatGPT window (same kind of window as the Claude one). */
export function openChatgptChat(call: typeof invoke = invoke): Promise<unknown> {
  return call('open_chatgpt_chat');
}

export interface ChatBundle {
  text: string;
  filesIncluded: number;
  filesSkipped: number;
  approxTokens: number;
  truncated: boolean;
  project: string;
}

/**
 * Copies a text description of the git project in `cwd` (file list, uncommitted changes and the
 * contents of tracked, non-secret files up to a size budget) for the user to paste into a chat.
 * `size` is about 4k (small), 15k (standard) or 60k (large) tokens. Returns the bundle summary; rejects with a readable message when `cwd` is not a git project.
 */
export type BundleSize = 'small' | 'standard' | 'large';

export async function copyProjectForChat(
  cwd: string,
  size: BundleSize = 'standard',
  call: typeof invoke = invoke,
  write: (text: string) => Promise<void> = (text) => navigator.clipboard.writeText(text),
): Promise<ChatBundle> {
  const bundle = await call<ChatBundle>('build_chat_bundle', { cwd, size });
  await write(bundle.text);
  return bundle;
}

/** Copies the visible text of a pane to the clipboard; returns the number of non-empty lines. */
export async function copyScreenForChat(
  sessionId: string,
  call: typeof rpc = rpc,
  write: (text: string) => Promise<void> = (text) => navigator.clipboard.writeText(text),
): Promise<number> {
  const { text } = await call<{ text: string }>('term.snapshotText', { sessionId });
  const trimmed = text.replace(/[ \t]+$/gm, '').replace(/\n{3,}/g, '\n\n').trim();
  await write(trimmed);
  return trimmed.split('\n').filter((line) => line.trim()).length;
}
