<script lang="ts">
  import { tick } from 'svelte';
  import type { QuotaEntry, SessionSummary, SessionTimelineResult, StateClaimRecord, TimelineEvent } from '../protocol/generated';
  import type { LayoutStore } from '../layout/layout';
  import { AGENT_LABEL } from '../layout/quota';
  import { NEEDS_YOU_LABEL, STATE_LABEL } from '../layout/states';
  import { profilesById } from '../profiles/state';
  import { rpc } from '../rpc';
  import Chip from './Chip.svelte';
  import FleetThumbnail from './FleetThumbnail.svelte';

  let { session, layout, latest, claim, quota, native }: {
    session: SessionSummary;
    layout: LayoutStore;
    latest?: TimelineEvent;
    claim?: StateClaimRecord;
    quota?: QuotaEntry;
    native: boolean;
  } = $props();

  let savedEvent = $state<TimelineEvent>();
  const kind = $derived(session.state.needsYouKind ? ': ' + NEEDS_YOU_LABEL[session.state.needsYouKind] : '');
  const account = $derived($profilesById[session.profileId]);
  const profile = $derived(account?.name ?? (session.profileId === 'prf_default' ? 'Default' : 'Profile unavailable'));
  const sessionName = $derived(session.name + ', ' + STATE_LABEL[session.state.state] + kind);
  const cwd = $derived(session.cwd.split(/[\\/]/).filter(Boolean).slice(-2).join('\\'));
  const quotaWindow = $derived(quota?.status !== 'unknown' ? quota?.windows[0] : undefined);
  const quotaValue = $derived(Math.min(100, Math.max(0, quotaWindow?.usedPercent ?? 0)));

  $effect(() => {
    const id = session.sessionId;
    const changedAt = session.lastActivityAt;
    if (!native || (latest && latest.at >= changedAt)) return;
    let active = true;
    async function readLatest() {
      await tick();
      try {
        const result = await rpc<SessionTimelineResult>('session.timeline', { sessionId: id, limit: 1 });
        if (active) savedEvent = result.events[0];
      } catch {
        // A session can end or be removed while a card is visible.
      }
    }
    void readLatest();
    return () => { active = false; };
  });

  const event = $derived(latest && (!savedEvent || latest.at >= savedEvent.at) ? latest : savedEvent);

  function cardKey(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault();
      layout.focusSession(session.sessionId);
    } else if (event.key === ' ') {
      event.preventDefault();
      layout.toggleSplit(session.sessionId);
    }
  }
</script>

<article class="fleet-card" aria-label={session.name}>
  <div class="card-header">
    <button class="card-title" type="button" aria-label={sessionName}
      aria-pressed={$layout.split.includes(session.sessionId)}
      ondblclick={() => layout.focusSession(session.sessionId)}
      onkeydown={cardKey}
      onclick={() => layout.toggleSplit(session.sessionId)}>{session.name}</button>
    <span>{[AGENT_LABEL[session.agent], session.agentVersion].filter(Boolean).join(' ')}</span>
  </div>
  <Chip info={session.state} history={claim ? [claim] : []} id={'fleet-chip-' + session.sessionId} />
  {#if event}<p class="summary" title={event.summary}>{event.summary}</p>{/if}
  <p class="location" title={session.cwd}>{cwd || session.cwd}</p>
  {#if session.branch || session.worktree || session.headCommit}
    <p class="branch">
      {(session.branch ?? session.headCommit?.slice(0, 7) ?? '') +
        (session.dirtyCount ? ' · ' + session.dirtyCount + ' changed' : '')}
      {#if session.worktree && !session.worktree.isMain}
        <span class="worktree" title={session.worktree.path}>{session.agent === 'codex' && !session.branch && session.worktree.createdBy === 'agent_flag'
          ? 'Codex worktree (detached)' : 'Worktree'}</span>
      {/if}
    </p>
  {/if}
  <div class="usage">
    <span style:border-inline-start={account ? `3px solid ${account.color}` : undefined}
      style:padding-inline-start={account ? '0.35rem' : undefined}>{profile}</span>
    {#if quotaWindow}
      <meter min="0" max="100" value={quotaValue} aria-label={quotaWindow.id + ' quota used'}></meter>
      <span title={quota?.source}>{Math.round(quotaWindow.usedPercent)}%</span>
    {:else}
      <span title={quota?.unknownReason}>Quota unknown</span>
    {/if}
  </div>
  {#key session.currentRunId}
    <FleetThumbnail sessionId={session.sessionId} {native} />
  {/key}
</article>

<style>
  .fleet-card {
    display: grid;
    gap: 0.35rem;
    min-width: 0;
    padding: 0.65rem;
    border: 1px solid color-mix(in srgb, currentColor 25%, transparent);
    border-radius: 0.45rem;
  }
  .card-header, .usage { display: flex; align-items: baseline; gap: 0.4rem; justify-content: space-between; }
  .card-title { font: inherit; font-weight: 650; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .card-title[aria-pressed="true"] { outline: 2px solid var(--sb-focus, Highlight); }
  .fleet-card p { margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .location, .branch, .usage { font-size: 0.85em; }
  .worktree { margin-inline-start: 0.25rem; }
  meter { flex: 1; min-width: 1.5rem; }
</style>
