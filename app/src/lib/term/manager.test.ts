// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { Terminal } from '@xterm/xterm';
import { copyOrInterrupt, multilineEnter, needsPasteConfirmation } from './input';
import { TerminalDelivery, type TerminalFrame } from './manager';

vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
});

const bytes = (s: string) => new TextEncoder().encode(s);

describe('terminal input', () => {
  it('copies a selection and interrupts only when Ctrl+C has no selection', () => {
    expect(copyOrInterrupt('selected', false)).toBe('copy');
    expect(copyOrInterrupt('', true)).toBe('copy');
    expect(copyOrInterrupt('', false)).toBe('interrupt');
  });

  it('maps the multiline key for all five agents', () => {
    expect(multilineEnter('claude')).toBe('\n');
    expect(multilineEnter('codex')).toBe('\x1b\r');
    for (const agent of ['gemini', 'agy', 'generic'] as const) {
      expect(multilineEnter(agent)).toBe('\r');
    }
    expect(multilineEnter('claude', 'backslash_cr')).toBe('\\\r');
  });

  it('uses xterm bracketed paste and flags large pastes for confirmation', async () => {
    const terminal = new Terminal();
    // The paste API only needs the backing textarea, so no renderer is started in jsdom.
    const { _core } = terminal as unknown as { _core: { textarea: HTMLTextAreaElement } };
    _core.textarea = document.createElement('textarea');
    const sent: string[] = [];
    terminal.onData((data) => sent.push(data));
    terminal.paste('one\ntwo');
    expect(sent).toEqual(['one\rtwo']);
    await new Promise<void>((resolve) => terminal.write('\x1b[?2004h', resolve));
    terminal.paste('one\ntwo');
    expect(sent.at(-1)).toBe('\x1b[200~one\rtwo\x1b[201~');
    expect(needsPasteConfirmation('x'.repeat(5000))).toBe(false);
    expect(needsPasteConfirmation('x'.repeat(5001))).toBe(true);
    expect(needsPasteConfirmation(new Array(50).fill('line').join('\n'))).toBe(false);
    expect(needsPasteConfirmation(new Array(51).fill('line').join('\n'))).toBe(true);
    terminal.dispose();
  });
});

describe('terminal flow control', () => {
  it('batches live output and acks only after the renderer consumes it', () => {
    const scheduled: (() => void)[] = [];
    const writes: { text: string; done: () => void }[] = [];
    const ack = vi.fn();
    const reset = vi.fn();
    const delivery = new TerminalDelivery({
      schedule: (run) => scheduled.push(run),
      write: (data, done) => writes.push({ text: new TextDecoder().decode(data), done }),
      reset,
      ack,
    });
    const frame = (kind: TerminalFrame['kind'], seq: number, text: string) =>
      delivery.push({ kind, seq, bytes: bytes(text) });
    frame('snapshot', 10, 'screen');
    frame('snapshot', 10, ' continued');
    frame('output', 10, 'A');
    frame('output', 11, 'BC');
    scheduled.shift()?.();
    expect(writes.map(({ text }) => text)).toEqual(['screen continued']);
    expect(reset).toHaveBeenCalledTimes(1);
    expect(ack).not.toHaveBeenCalled();
    writes[0].done();
    scheduled.shift()?.();
    expect(writes[1].text).toBe('ABC');
    expect(ack).not.toHaveBeenCalled();
    writes[1].done();
    expect(ack).toHaveBeenLastCalledWith(13);

    frame('snapshot', 50, 'resync');
    scheduled.shift()?.();
    expect(reset).toHaveBeenCalledTimes(2);
    writes[2].done();
    expect(ack).toHaveBeenCalledTimes(1);
    frame('output', 50, 'Z');
    scheduled.shift()?.();
    delivery.dispose();
    writes[3].done();
    expect(ack).toHaveBeenCalledTimes(1);
  });
});
