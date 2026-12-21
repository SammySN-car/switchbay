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
