<script lang="ts">
  // 09 §2 status bar: daemon state, live sessions, waiting count, footprint check, version.
  import type { Readable, Writable } from 'svelte/store';
  import type { SessionSummary } from '../protocol/generated';
  import type { FootprintOperation } from '../stores';
  import { statusParts, type DaemonStatus } from './status';

  let {
    daemon,
    sessions,
    footprint,
    version,
  }: {
    daemon: Readable<DaemonStatus>;
    sessions: Writable<Record<string, SessionSummary>>;
    footprint: Writable<Record<string, FootprintOperation>>;
    version: string;
  } = $props();

  const parts = $derived(
    statusParts(
      $daemon,
      Object.values($sessions),
      Object.values($footprint).flatMap((op) => (op.result ? [op.result] : [])),
    ),
  );
</script>

<footer class="statusbar" role="status">
  <span class="status-text" class:alert={parts.some((part) => part.startsWith('Switchbay changed'))}>{parts.join(' · ')}</span>
  <span class="version">v{version}</span>
</footer>

<style>
  .alert { color: var(--sb-state-error); font-weight: 600; }
</style>
