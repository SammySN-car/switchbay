// @vitest-environment jsdom
import { render, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { session } from '../layout/fixtures';
import TerminalPane from './TerminalPane.svelte';

const wire = vi.hoisted(() => ({
  input: vi.fn(async (_bytes: Uint8Array) => {}),
  close: vi.fn(async () => {}),
  selection: '',
  handler: undefined as ((event: KeyboardEvent) => boolean) | undefined,
  ack: vi.fn(async (_seq: number) => {}),
}));
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: vi.fn(async () => {}) }));
vi.mock('./suppressReplies', () => ({ suppressReplies: () => ({ dispose: () => {} }) }));
vi.mock('./transport', () => ({
  attachTerminal: vi.fn(async (_options, onframe) => {
    onframe({ kind: 'snapshot', seq: 7, bytes: new Uint8Array([65]) });
    onframe({ kind: 'output', seq: 7, bytes: new Uint8Array([66]) });
    return { info: { cols: 80, rows: 24 }, input: wire.input, close: wire.close, ack: wire.ack, resize: vi.fn(async () => {}) };
  }),
}));
vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    cols = 80;
    rows = 24;
    options = {};
    unicode = {};
    loadAddon() {}
    open() {}
    resize() {}
    focus() {}
    reset() {}
    onData() {}
    onBinary() {}
    dispose() {}
    write(_bytes: Uint8Array, done: () => void) { done(); }
    attachCustomKeyEventHandler(handler: typeof wire.handler) { wire.handler = handler; }
    getSelection() { return wire.selection; }
  },
}));
vi.mock('@xterm/addon-fit', () => ({ FitAddon: class { fit() {} } }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({ WebglAddon: class { onContextLoss() {} } }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
afterEach(() => { vi.unstubAllGlobals(); });

it('acknowledges rendered live output, sends Ctrl+C only without a selection, and detaches', async () => {
  class Observer { observe() {} disconnect() {} }
  vi.stubGlobal('IntersectionObserver', Observer);
  vi.stubGlobal('ResizeObserver', Observer);
  const copy = vi.fn(async () => {});
  const old = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: copy } });
  try {
    const view = render(TerminalPane, { props: { session: session('a', { state: 'working' }), focused: true } });
    await waitFor(() => expect(wire.ack).toHaveBeenCalledWith(8));
    const ctrlC = () => new KeyboardEvent('keydown', { key: 'c', ctrlKey: true, cancelable: true });
    const command = ctrlC();
    expect(wire.handler?.(command)).toBe(false);
    expect(command.defaultPrevented).toBe(true);
    await waitFor(() => expect(Array.from(wire.input.mock.calls[0]?.[0] ?? [])).toEqual([3]));
    wire.selection = 'selected text';
    wire.handler?.(ctrlC());
    expect(copy).toHaveBeenCalledWith('selected text');
    expect(wire.input).toHaveBeenCalledOnce();
    view.unmount();
    expect(wire.close).toHaveBeenCalledOnce();
  } finally {
    if (old) Object.defineProperty(navigator, 'clipboard', old);
    else Reflect.deleteProperty(navigator, 'clipboard');
  }
});
