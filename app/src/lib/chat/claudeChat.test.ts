import { expect, it, vi } from 'vitest';
import type { rpc } from '../rpc';
import { copyProjectForChat, copyScreenForChat, openChatgptChat, openClaudeChat } from './claudeChat';

it('opens the chat window through the single app command', async () => {
  const call = vi.fn(async () => undefined);
  await openClaudeChat(call as never);
  expect(call).toHaveBeenCalledWith('open_claude_chat');
});

it('copies a pane screen without trailing blanks and reports its size', async () => {
  const call = vi.fn(async () => ({ text: 'PS C:\\x> build   \n\n\n\n error: boom  \n' }));
  const write = vi.fn(async () => undefined);
  const lines = await copyScreenForChat('ses_1', call as unknown as typeof rpc, write);
  expect(call).toHaveBeenCalledWith('term.snapshotText', { sessionId: 'ses_1' });
  expect(write).toHaveBeenCalledWith('PS C:\\x> build\n\n error: boom');
  expect(lines).toBe(2);
});

it('opens the ChatGPT window through its own app command', async () => {
  const call = vi.fn(async () => undefined);
  await openChatgptChat(call as never);
  expect(call).toHaveBeenCalledWith('open_chatgpt_chat');
});

it('copies the project bundle to the clipboard and returns its summary', async () => {
  const bundle = { text: '# Project context: demo', filesIncluded: 3, filesSkipped: 1, approxTokens: 9, truncated: false, project: 'demo' };
  const call = vi.fn(async () => bundle);
  const write = vi.fn(async () => undefined);
  const result = await copyProjectForChat('C:\\repo', 'large', call as never, write);
  expect(call).toHaveBeenCalledWith('build_chat_bundle', { cwd: 'C:\\repo', size: 'large' });
  expect(write).toHaveBeenCalledWith('# Project context: demo');
  expect(result.filesIncluded).toBe(3);
});
