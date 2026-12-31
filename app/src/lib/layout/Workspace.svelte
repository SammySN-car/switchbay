<script lang="ts">
  // 09 §3 layouts: Focus (one pane), Split (2 to 4 panes, 2×2), Grid (cards only).
  import type { Readable, Writable } from 'svelte/store';
  import type { QuotaEntry, SessionSummary, StateClaimRecord, TimelineEvent } from '../protocol/generated';
  import Chip from '../fleet/Chip.svelte';
  import FleetGrid from '../fleet/FleetGrid.svelte';
  import TerminalPane from '../term/TerminalPane.svelte';
  import { MAX_SPLIT, type LayoutMode, type LayoutStore } from './layout';
  import { profilesById } from '../profiles/state';
  import { AGENT_LABEL } from './quota';

  let {
    sessions,
    layout,
    lastClaims,
    quotas,
    timelines,
    ontimeline,
    onhandoff,
    onnewprofile,
  }: {
    sessions: Writable<Record<string, SessionSummary>>;
    layout: LayoutStore;
    /** Latest claim per session (provenance tooltip until session.get history is loaded). */
    lastClaims?: Writable<Record<string, StateClaimRecord>>;
    quotas?: Readable<Record<string, QuotaEntry>>;
    timelines?: Readable<Record<string, TimelineEvent[]>>;
    ontimeline?: (sessionId: string) => void;
    onhandoff?: (sessionId: string) => void;
    /** Open the launcher with this session's agent and folder, to start it under another profile. */
    onnewprofile?: (sessionId: string) => void;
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

  const focused = $derived($layout.focused ? $sessions[$layout.focused] : undefined);
  const splitPanes = $derived(
    $layout.split.map((id) => $sessions[id]).filter((s): s is SessionSummary => s !== undefined),
  );

  function header(s: SessionSummary): string {
    const parts = [s.name, AGENT_LABEL[s.agent]];
    if (s.agentVersion) parts[1] = `${parts[1]} ${s.agentVersion}`;
    return parts.join(' · ');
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
    {@const account = $profilesById[s.profileId]}
    <section class="pane" aria-label={header(s)}>
      <div class="pane-head">
        <span class="title">{header(s)}</span>
        <Chip info={s.state} history={historyOf(s.sessionId)} id="chip-{s.sessionId}" />
        {#if (account && s.profileId !== 'prf_default') || (s.worktree && !s.worktree.isMain)}
          <span class="meta">
            {#if account && s.profileId !== 'prf_default'}
              <span class="tag" style:--dot={account.color}>{account.name}</span>
            {/if}
            {#if s.worktree && !s.worktree.isMain}
              <span class="tag" title={s.worktree.path}>{s.agent === 'codex' && !s.branch && s.worktree.createdBy === 'agent_flag'
                ? 'Codex worktree (detached)' : 'Worktree'}{s.dirtyCount ? ` · ${s.dirtyCount} changed` : ''}</span>
            {/if}
          </span>
        {/if}
        <span class="pane-actions">
          {#if ontimeline}<button type="button" class="quiet" onclick={() => ontimeline?.(s.sessionId)}>Timeline</button>{/if}
          {#if onnewprofile && s.agent !== 'agy' && s.agent !== 'generic'}<button type="button" class="quiet" onclick={() => onnewprofile?.(s.sessionId)}>New in another profile</button>{/if}
          {#if onhandoff}<button type="button" onclick={() => onhandoff?.(s.sessionId)}>Hand off</button>{/if}
        </span>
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
      <div class="empty card"><strong>No session selected</strong><p>Select a session in the sidebar.</p></div>
    {/if}
  {:else if $layout.mode === 'split'}
    {#if splitPanes.length === 0}
      <div class="empty card">
        <strong>Nothing to show side by side yet</strong>
        <p>Select up to {MAX_SPLIT} sessions in the grid with Space to show them side by side.</p>
      </div>
    {:else}
      <div class="split split-{splitPanes.length}">
        {#each splitPanes as s (s.sessionId)}
          {@render pane(s)}
        {/each}
      </div>
    {/if}
  {:else}
    <FleetGrid {sessions} {layout} {lastClaims} {quotas} {timelines} />
  {/if}
</main>

<style>
  .workspace { min-width: 0; flex: 1 0 auto; display: flex; flex-direction: column; }
  .pane { display: flex; flex-direction: column; gap: var(--sb-space-3); min-width: 0; min-height: 15rem; }
  .workspace > .pane { flex: 1; min-height: 22rem; }
  .pane-head { display: flex; gap: var(--sb-space-3); align-items: center; }
  .pane-head .title { margin-inline-end: 0; }
  .meta { display: inline-flex; gap: var(--sb-space-2); flex-wrap: wrap; }
  .tag { display: inline-flex; align-items: center; gap: .35rem; font-size: var(--sb-text-xs); color: var(--sb-muted); }
  .tag[style*="--dot"]::before { content: ""; inline-size: .5rem; block-size: .5rem; border-radius: 50%; background: var(--dot); }
  .pane-actions { display: inline-flex; gap: var(--sb-space-2); margin-inline-start: auto; }
  .split { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--sb-space-4); min-height: 60vh; }
  .empty { display: grid; gap: var(--sb-space-1); text-align: center; padding: var(--sb-space-6, 2rem); margin-block-start: var(--sb-space-3); }
  .empty p { margin: 0; color: var(--sb-muted); }
  .split-1 { grid-template-columns: minmax(0, 1fr); }
</style>
