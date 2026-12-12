<script lang="ts">
  import { onMount } from 'svelte';
  import { attachTerminal } from '../term/transport';

  let { sessionId, native }: { sessionId: string; native: boolean } = $props();
  let host: HTMLPreElement;
  let preview = $state('');

  onMount(() => {
    if (!native) return;
    const decoder = new TextDecoder();
    let stream: Awaited<ReturnType<typeof attachTerminal>> | undefined;
    let revision = 0;

    async function connect() {
      const version = ++revision;
      try {
        const opened = await attachTerminal({ sessionId, mode: 'thumbnail' }, (frame) => {
          if (version === revision && frame.kind === 'snapshot') {
            preview = decoder.decode(frame.bytes);
          }
        });
        if (version !== revision) await opened.close();
        else stream = opened;
      } catch {
        // The card remains usable when a session has no retained terminal.
      }
    }

    function disconnect() {
      revision++;
      void stream?.close().catch(() => {});
      stream = undefined;
    }

    if (typeof IntersectionObserver === 'undefined') {
      void connect();
      return disconnect;
    }
    let visible = false;
    const observer = new IntersectionObserver(([entry]) => {
      if (visible === entry.isIntersecting) return;
      visible = entry.isIntersecting;
      if (visible) void connect();
      else disconnect();
    });
    observer.observe(host);
    return () => {
      observer.disconnect();
      disconnect();
    };
  });
</script>

<pre bind:this={host} role="img" aria-label="Terminal preview">{preview}</pre>

<style>
  pre {
    margin: 0;
    padding: 0.42rem;
    height: 8lh;
    overflow: hidden;
    border-radius: 0.25rem;
    background: var(--sb-bg, #141c29);
    color: var(--sb-fg, #f1f5fc);
    font: 0.75rem/1.35 "Cascadia Mono", Consolas, monospace;
    white-space: pre;
  }
</style>
