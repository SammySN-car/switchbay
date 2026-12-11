<script lang="ts">
  // 09 §3 layouts: Focus (one pane), Split (2 to 4 panes, 2×2), Grid (cards only).
  import type { Writable } from 'svelte/store';
  import type { SessionSummary, StateClaimRecord } from '../protocol/generated';
  import Chip from '../fleet/Chip.svelte';
  import TerminalPane from '../term/TerminalPane.svelte';
  import { MAX_SPLIT, type LayoutMode, type LayoutStore } from './layout';
  import { NEEDS_YOU_LABEL, STATE_GLYPH, STATE_LABEL, sortSessions } from './states';
  import { AGENT_LABEL } from './quota';

  let {
    sessions,
    layout,
    lastClaims,
  }: {
    sessions: Writable<Record<string, SessionSummary>>;
    layout: LayoutStore;
    /** Latest claim per session (provenance tooltip until session.get history is loaded). */
    lastClaims?: Writable<Record<string, StateClaimRecord>>;
  } = $props();

  function historyOf(id: string): StateClaimRecord[] {
    const claim = lastClaims ? $lastClaims?.[id] : undefined;
    return claim ? [claim] : [];
  }

  const modes: { mode: LayoutMode; label: string }[] = [
    { mode: 'focus', label: 'Focus' },
    { mode: 'split', label: 'Split' },
    { mode: 'grid', label: 'Grid' },
  ];

  const ordered = $derived(sortSessions(Object.values($sessions)));
  const focused = $derived($layout.focused ? $sessions[$layout.focused] : undefined);
  const splitPanes = $derived(
    $layout.split.map((id) => $sessions[id]).filter((s): s is SessionSummary => s !== undefined),
  );

  function header(s: SessionSummary): string {
    const parts = [s.name, AGENT_LABEL[s.agent]];
    if (s.agentVersion) parts[1] = `${parts[1]} ${s.agentVersion}`;
    return parts.join(' · ');
  }

  function stateText(s: SessionSummary): string {
    const kind = s.state.needsYouKind ? `: ${NEEDS_YOU_LABEL[s.state.needsYouKind]}` : '';
    return `${STATE_LABEL[s.state.state]}${kind}`;
  }

  function onCardKey(e: KeyboardEvent, id: string) {
    if (e.key === 'Enter') {
      e.preventDefault();
      layout.focusSession(id);
    } else if (e.key === ' ') {
      e.preventDefault();
      layout.toggleSplit(id);
    }
  }
</script>

<main class="workspace">
  <div class="layout-switch" role="group" aria-label="Layout">
    {#each modes as m (m.mode)}
      <button
        type="button"
        aria-pressed={$layout.mode === m.mode}
        onclick={() => layout.setMode(m.mode)}
      >
        {m.label}
      </button>
    {/each}
  </div>

  {#snippet pane(s: SessionSummary)}
    <section class="pane" aria-label={header(s)}>
      <div class="pane-head">
        <span class="title">{header(s)}</span>
        <Chip info={s.state} history={historyOf(s.sessionId)} id="chip-{s.sessionId}" />
      </div>
      {#key s.currentRunId ?? s.sessionId}
        <TerminalPane session={s} focused={$layout.focused === s.sessionId} />
      {/key}
    </section>
  {/snippet}

  {#if $layout.mode === 'focus'}
    {#if focused}
      {@render pane(focused)}
    {:else}
      <p class="muted">Select a session in the sidebar.</p>
    {/if}
  {:else if $layout.mode === 'split'}
    {#if splitPanes.length === 0}
      <p class="muted">
        Select up to {MAX_SPLIT} sessions in the grid with Space to show them side by side.
      </p>
    {:else}
      <div class="split split-{splitPanes.length}">
        {#each splitPanes as s (s.sessionId)}
          {@render pane(s)}
        {/each}
      </div>
    {/if}
  {:else}
    <ul class="grid" aria-label="Fleet">
      {#each ordered as s (s.sessionId)}
        <li>
          <div
            class="card"
            role="button"
            tabindex="0"
            aria-label="{s.name}, {stateText(s)}"
            aria-pressed={$layout.split.includes(s.sessionId)}
            ondblclick={() => layout.focusSession(s.sessionId)}
            onkeydown={(e) => onCardKey(e, s.sessionId)}
          >
            <span class="title">{s.name}</span>
            <span class="agent">{AGENT_LABEL[s.agent]}</span>
            <span class="state state-{s.state.state}">
              <span aria-hidden="true">{STATE_GLYPH[s.state.state]}</span>
              {stateText(s)}
            </span>
          </div>
        </li>
      {/each}
    </ul>
    {#if ordered.length === 0}
      <p class="muted">No sessions yet.</p>
    {/if}
  {/if}
</main>

<style>
  .workspace { min-width: 0; flex: 1; }
  .pane { display: flex; flex-direction: column; min-width: 0; min-height: 15rem; }
  .workspace > .pane { min-height: 60vh; }
  .pane-head { display: flex; gap: 0.5rem; align-items: center; }
  .split { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0.5rem; min-height: 60vh; }
  .split-1 { grid-template-columns: minmax(0, 1fr); }
</style>
