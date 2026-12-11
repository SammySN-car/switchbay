import { Channel, invoke } from '@tauri-apps/api/core';
import type { TermAttachParams, TermAttachResult, TermSize } from '../protocol/generated';
import { decodeFrame, type TerminalFrame } from './manager';

export async function attachTerminal(
  params: TermAttachParams,
  receive: (frame: TerminalFrame) => void,
) {
  const channel = new Channel<ArrayBuffer | number[]>((message) => {
    const frame = decodeFrame(message);
    if (frame) receive(frame);
  });
  const info = await invoke<TermAttachResult & { connectionGeneration: number }>(
    'term_attach_channel', { params, onFrame: channel },
  );
  const scope = { streamId: info.streamId, connectionGeneration: info.connectionGeneration };
  return {
    info,
    input: (bytes: Uint8Array) =>
      invoke<void>('term_send_input', { ...scope, data: Array.from(bytes) }),
    ack: (ackedSeq: number) => invoke<void>('term_send_ack', { ...scope, ackedSeq }),
    resize: (size: TermSize) => invoke<void>('term_control', { ...scope, size }),
    async close() {
      channel.onmessage = () => {};
      await invoke('term_control', scope);
    },
  };
}
