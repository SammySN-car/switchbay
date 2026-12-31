<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import type { SessionSummary } from '../protocol/generated';
  import { copyOrInterrupt, multilineEnter, needsPasteConfirmation } from './input';
  import { TerminalDelivery, type TerminalFrame } from './manager';
  import { attachTerminal } from './transport';
  import { suppressReplies } from './suppressReplies';
  import '@xterm/xterm/css/xterm.css';
  import { get } from 'svelte/store';
  import { chordOf, keyboard } from '../commands/preferences';
  import { isTerminalAction, shortcut } from '../commands/commands';
  import { configState } from '../settings/config';
  import { activeTheme, screenReaderMode } from '../../styles/theme';

  let { session, focused }: { session: SessionSummary; focused: boolean } = $props();
  let host: HTMLDivElement;
  let error = $state(false);
  let searching = $state(false);
  let searchInput = $state<HTMLInputElement>();
  let search = (query: string) => { void query; };
  let focusTerminal = () => {};
  let fitFocused = $state<() => void>(() => {});

  $effect(() => {
    if (focused) fitFocused();
  });

  onMount(() => {
    if (!isTauri()) return;
    let stop = () => {};
    let disposed = false;
    let hiddenTimer: ReturnType<typeof setTimeout> | undefined;
    let visible = true;

    async function show() {
      const [{ Terminal }, { FitAddon }, { Unicode11Addon }, { SearchAddon }, { WebglAddon }, { WebLinksAddon }] =
        await Promise.all([
          import('@xterm/xterm'), import('@xterm/addon-fit'), import('@xterm/addon-unicode11'),
          import('@xterm/addon-search'), import('@xterm/addon-webgl'), import('@xterm/addon-web-links'),
        ]);
      if (disposed || !visible) return;
      const terminal = new Terminal({
        allowProposedApi: true,
        fontFamily: '"Cascadia Mono", Consolas, monospace',
        fontSize: 13,
        cursorBlink: false,
        scrollback: 10_000,
      });
      type TerminalPreferences = { font_family?: string; font_size?: number; scrollback_lines?: number;
        confirm_paste_chars?: number; shift_enter?: Partial<Record<SessionSummary['agent'], NonNullable<Parameters<typeof multilineEnter>[1]>>> };
      let preferences: TerminalPreferences = {};
      const updateColors = () => {
        const colors = getComputedStyle(document.documentElement);
        terminal.options.theme = {
          background: colors.getPropertyValue('--sb-bg').trim() || '#141c29',
          foreground: colors.getPropertyValue('--sb-fg').trim() || '#f1f5fc',
        };
      };
      const stopTheme = activeTheme.subscribe(updateColors);
      const stopAccessibility = screenReaderMode.subscribe((value) => { terminal.options.screenReaderMode = value; });
      const stopPreferences = configState.subscribe((value) => {
        preferences = (value.terminal ?? {}) as TerminalPreferences;
        terminal.options.fontFamily = preferences.font_family ?? '"Cascadia Mono", Consolas, monospace';
        terminal.options.fontSize = preferences.font_size ?? 13;
        terminal.options.scrollback = preferences.scrollback_lines ?? 10_000;
      });
      const fit = new FitAddon();
      const finder = new SearchAddon();
      terminal.loadAddon(fit);
      terminal.loadAddon(finder);
      terminal.loadAddon(new Unicode11Addon());
      terminal.loadAddon(new WebLinksAddon((_, uri) => {
        if (/^https?:\/\//i.test(uri)) window.open(uri, '_blank', 'noopener,noreferrer');
      }));
      terminal.unicode.activeVersion = '11';
      terminal.open(host);
      try {
        const renderer = new WebglAddon();
        renderer.onContextLoss(() => renderer.dispose());
        terminal.loadAddon(renderer);
      } catch {
        // xterm keeps its DOM renderer on systems without a usable WebGL context.
      }
      const querySuppression = suppressReplies(terminal);
      focusTerminal = () => terminal.focus();
      search = (query) => { finder.findNext(query); };
      const encoder = new TextEncoder();
      let stream: Awaited<ReturnType<typeof attachTerminal>> | undefined;
      let stopped = false;
      let inputQueue = Promise.resolve();
      let lastSize = '';

      function send(bytes: Uint8Array) {
        const destination = stream;
        if (!destination || !session.live) return;
        inputQueue = inputQueue.then(async () => {
          for (let start = 0; !stopped && start < bytes.length; start += 64 * 1024) {
            await destination.input(bytes.subarray(start, start + 64 * 1024));
          }
        }).catch(() => { if (!stopped) error = true; });
      }

      terminal.onData((text) => send(encoder.encode(text)));
      terminal.onBinary((text) => send(Uint8Array.from(text, (c) => c.charCodeAt(0))));
      function copy(interrupt: boolean) {
        const selection = terminal.getSelection();
        if (copyOrInterrupt(selection, !interrupt) === 'copy') {
          if (selection) void navigator.clipboard.writeText(selection).catch(() => {});
        } else send(encoder.encode('\x03'));
      }
      function find() {
        searching = true;
        requestAnimationFrame(() => searchInput?.focus());
      }
      function pasteText(text: string) {
        if (!stopped && text && (!needsPasteConfirmation(text, preferences.confirm_paste_chars) || window.confirm('Paste this large block into the terminal?'))) {
          terminal.paste(text);
        }
      }
      function command(event: Event) {
        const action: unknown = (event as CustomEvent).detail;
        if (action === 'copy' || action === 'copy-or-interrupt') copy(action !== 'copy');
        else if (action === 'find') find();
        else if (action === 'paste') void navigator.clipboard.readText().then(pasteText).catch(() => {});
        else if (action === 'font-increase' || action === 'font-decrease' || action === 'font-reset') {
          terminal.options.fontSize = action === 'font-reset' ? preferences.font_size ?? 13
            : Math.max(8, Math.min(40, (terminal.options.fontSize ?? 13) + (action === 'font-increase' ? 1 : -1)));
          refit();
        }
      }
      const pane = host.parentElement;
      pane?.addEventListener('switchbay:terminal-command', command);
      terminal.attachCustomKeyEventHandler((event) => {
        if (event.type !== 'keydown' || event.isComposing) return true;
        const keys = get(keyboard);
        if (keys.passthrough.some((chord) => chord.toLowerCase() === chordOf(event).toLowerCase())) return true;
        // App chords (Ctrl+Shift+…, Ctrl+K, Ctrl+Tab) are not sent to the agent; they bubble to
        // the window's shortcut handler so keyboard focus can leave the pane (NFR-017).
        const action = shortcut(event, host, keys.passthrough, keys.bindings);
        if (action && !isTerminalAction(action)) return false;
        const key = event.key.toLowerCase();
        if (event.ctrlKey && !event.altKey && key === 'c') {
          copy(!event.shiftKey);
        } else if (event.ctrlKey && key === 'f') {
          find();
        } else if (key === 'enter' && (event.shiftKey || event.ctrlKey || event.altKey)) {
          const rebound = session.agent === 'claude' &&
            session.capabilities.selfChecks['SC-C11'] === 'fallback';
          send(encoder.encode(multilineEnter(session.agent,
            rebound ? 'backslash_cr' : preferences.shift_enter?.[session.agent])));
        } else if (event.ctrlKey && key === 'v') {
          if (!event.shiftKey) return false; // Let the browser dispatch the paste event.
          void navigator.clipboard.readText().then(pasteText).catch(() => {});
        } else {
          return true;
        }
        event.preventDefault();
        return false;
      });

      function paste(event: ClipboardEvent) {
        event.preventDefault();
        event.stopImmediatePropagation();
        const text = event.clipboardData?.getData('text/plain');
        if (text && (!needsPasteConfirmation(text) || window.confirm('Paste this large block into the terminal?'))) {
          terminal.paste(text);
        }
      }
      host.addEventListener('paste', paste, true);

      function refit() {
        if (!focused || stopped || !session.live) return;
        fit.fit();
        const size = { cols: terminal.cols, rows: terminal.rows };
        const key = [size.cols, size.rows].join('x');
        if (stream && key !== lastSize) {
          lastSize = key;
          void stream.resize(size).catch(() => { if (!stopped) error = true; });
        }
      }
      fitFocused = refit;
      const resizes = new ResizeObserver(refit);
      resizes.observe(host);
      if (focused) fit.fit();

      const delivery = new TerminalDelivery({
        schedule: (run) => window.requestAnimationFrame(run),
        reset: () => terminal.reset(),
        write: (bytes, done, kind) => terminal.write(bytes, () => {
          // V-01 / NFR-012: one mark per drawn snapshot batch, timed by tests/perf.
          if (kind === 'snapshot') {
            window.requestAnimationFrame(() =>
              performance.mark('switchbay:snapshot-drawn', { detail: session.sessionId }));
          }
          done();
        }),
        ack: (seq) => { void stream?.ack(seq).catch(() => { if (!stopped) error = true; }); },
      });
      const queued: TerminalFrame[] = [];
      stop = () => {
        stopped = true;
        delivery.dispose();
        resizes.disconnect();
        host.removeEventListener('paste', paste, true);
        pane?.removeEventListener('switchbay:terminal-command', command);
        stopPreferences();
        stopAccessibility();
        stopTheme();
        querySuppression.dispose();
        terminal.dispose();
        void stream?.close().catch(() => {});
        fitFocused = () => {};
        focusTerminal = () => {};
      };
      try {
        performance.mark('switchbay:attach', { detail: session.sessionId });
        const result = await attachTerminal({
          sessionId: session.sessionId, resize: focused && session.live,
          size: { cols: terminal.cols, rows: terminal.rows },
        }, (frame) => {
          if (stopped) return;
          if (stream) delivery.push(frame);
          else queued.push(frame);
        });
        if (stopped) {
          await result.close();
          return;
        }
        lastSize = [result.info.cols, result.info.rows].join('x');
        terminal.resize(result.info.cols, result.info.rows);
        stream = result;
        for (const frame of queued.splice(0)) delivery.push(frame);
        if (focused) terminal.focus();
      } catch {
        if (!stopped) error = true;
      }
    }

    function start() {
      error = false;
      void show().catch(() => { if (!disposed) error = true; });
    }
    const observer = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting) {
        clearTimeout(hiddenTimer);
        if (!visible) {
          visible = true;
          start();
        }
      } else {
        clearTimeout(hiddenTimer);
        hiddenTimer = setTimeout(() => {
          visible = false;
          stop();
        }, 30_000);
      }
    });
    observer.observe(host);
    start();
    return () => {
      disposed = true;
      clearTimeout(hiddenTimer);
      observer.disconnect();
      stop();
    };
  });
</script>

<div class="terminal-shell" data-terminal-pane data-session-id={session.sessionId}>
  {#if searching}
    <label class="terminal-search">
      Find in scrollback
      <input bind:this={searchInput} onkeydown={(event) => {
        if (event.key === 'Enter') search(event.currentTarget.value);
        if (event.key === 'Escape') {
          searching = false;
          focusTerminal();
        }
      }} />
    </label>
  {/if}
  {#if error}<p class="terminal-error" role="status">Terminal connection unavailable.</p>{/if}
  <div class="terminal-host" bind:this={host} onfocusin={() => {
    if (!isTauri() || !session.live) return;
    void invoke('rpc', { method: 'session.markSeen', params: { sessionId: session.sessionId } })
      .catch(() => {});
  }}></div>
</div>

<style>
  .terminal-shell { position: relative; display: grid; min-height: 14rem; min-width: 0; flex: 1; overflow: hidden; border: 1px solid var(--sb-border); border-radius: var(--sb-radius); background: var(--sb-bg); }
  .terminal-shell:focus-within { border-color: var(--sb-border-strong); box-shadow: 0 0 0 1px var(--sb-gold-soft); }
  .terminal-host { position: absolute; inset: 0; overflow: hidden; background: var(--sb-bg, #141c29); }
  .terminal-search, .terminal-error { z-index: 1; padding: 0.35rem; background: var(--sb-bg, #141c29); }
  .terminal-search { position: absolute; right: 0.5rem; top: 0.5rem; border: 1px solid var(--sb-border-strong); border-radius: var(--sb-radius-sm); background: var(--sb-surface); }
</style>
