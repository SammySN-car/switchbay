<script lang="ts">
  // State chip (FR-202..204): glyph + state + kind + source + timer; tooltip with the last 5
  // claims (provenance). Done is bold while unseen; `stale` shows a badge (06 §6).
  import type { Readable } from 'svelte/store';
  import type { StateClaimRecord, StateInfo } from '../protocol/generated';
  import { now as appNow } from './ticker';
  import { STATE_GLYPH, chipAriaLabel, chipText, formatElapsed, provenanceLines, STALE_LABEL } from './chip';

  let {
    info,
    history = [],
    now = appNow,
    id = `chip-${Math.random().toString(36).slice(2)}`,
  }: {
    info: StateInfo;
    history?: StateClaimRecord[];
    now?: Readable<number>;
    id?: string;
  } = $props();

  let open = $state(false);
  const lines = $derived(provenanceLines(history));
  const unseen = $derived(info.state === 'done' && !info.seen);
</script>

<span class="chip-wrapper">
  <button
    type="button"
    class="chip state-{info.state}"
    class:unseen
    class:stale={info.stale === true}
    aria-describedby={open ? `${id}-spoken ${id}-tip` : `${id}-spoken`}
    onmouseenter={() => (open = true)}
    onmouseleave={() => (open = false)}
    onfocus={() => (open = true)}
    onblur={() => (open = false)}
  >
    <span class="glyph" aria-hidden="true">{STATE_GLYPH[info.state]}</span>
    <span class="text">{chipText(info)}</span>
    <span class="timer">{formatElapsed($now - info.since)}</span>
    {#if info.stale}
      <span class="badge">{STALE_LABEL}</span>
    {/if}
  </button>
  <span id="{id}-spoken" class="visually-hidden">{chipAriaLabel(info, $now)}</span>
  {#if open}
    <span class="tooltip" role="tooltip" id="{id}-tip">
      {#if lines.length === 0}
        <span>No state claims recorded yet.</span>
      {:else}
        <ol>
          {#each lines as line, i (i)}
            <li>{line}</li>
          {/each}
        </ol>
      {/if}
    </span>
  {/if}
</span>

<style>
  .chip-wrapper { position: relative; display: inline-flex; }
  .chip {
    font: inherit;
    font-size: var(--sb-text-sm);
    background: color-mix(in srgb, currentColor 10%, transparent);
    border: 1px solid color-mix(in srgb, currentColor 30%, transparent);
    border-radius: 99px;
    padding: 0 0.6rem;
    min-height: 1.5rem;
    display: inline-flex;
    gap: 0.4em;
    align-items: center;
    color: var(--sb-state-unknown, inherit);
  }
  .chip.state-starting { color: var(--sb-state-starting, inherit); }
  .chip.state-working { color: var(--sb-state-working, inherit); }
  .chip.state-needsYou { color: var(--sb-state-needs, inherit); }
  .chip.state-idle { color: var(--sb-state-idle, inherit); }
  .chip.state-done { color: var(--sb-state-done, inherit); }
  .chip.state-error { color: var(--sb-state-error, inherit); }
  .chip.state-exited { color: var(--sb-state-exited, inherit); }
  .chip.unseen { font-weight: 700; }
  .chip.state-working .glyph { animation: sb-pulse 1.2s ease-in-out infinite; }
  @media (prefers-reduced-motion: reduce) {
    .chip.state-working .glyph { animation: none; }
  }
  @keyframes sb-pulse {
    50% { opacity: 0.4; }
  }
  .tooltip {
    position: absolute;
    top: 100%;
    left: 0;
    z-index: 10;
    white-space: nowrap;
  }
</style>
