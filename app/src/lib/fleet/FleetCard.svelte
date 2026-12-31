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

<article class="fleet-card state-{session.state.state}" aria-label={session.name}>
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
    <span class="account" style:--dot={account?.color ?? 'var(--sb-border-strong)'}>{profile}</span>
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
    --edge: var(--sb-border-strong);
    display: grid; grid-template-columns: minmax(0, 1fr); align-content: start; gap: 0.4rem; min-width: 0; overflow: hidden; padding: var(--sb-space-3) var(--sb-space-3) var(--sb-space-3) calc(var(--sb-space-3) + 3px);
    position: relative; background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius-lg);
    transition: border-color var(--sb-ease), box-shadow var(--sb-ease), background var(--sb-ease);
  }
  .fleet-card::before { content: ""; position: absolute; inset: 10px auto 10px 0; inline-size: 3px; border-radius: 0 3px 3px 0; background: var(--edge); }
  .fleet-card:hover { border-color: var(--sb-border-strong); background: color-mix(in srgb, var(--sb-surface) 70%, var(--sb-surface-2)); }
  .fleet-card.state-needsYou { --edge: var(--sb-state-needs); border-color: color-mix(in srgb, var(--sb-state-needs) 45%, var(--sb-border)); box-shadow: 0 0 0 1px color-mix(in srgb, var(--sb-state-needs) 18%, transparent); }
  .fleet-card.state-working { --edge: var(--sb-state-working); }
  .fleet-card.state-done { --edge: var(--sb-state-done); }
  .fleet-card.state-error { --edge: var(--sb-state-error); border-color: color-mix(in srgb, var(--sb-state-error) 45%, var(--sb-border)); }
  .fleet-card.state-exited { opacity: .72; }
  .card-header, .usage { display: flex; align-items: baseline; gap: 0.5rem; justify-content: space-between; min-width: 0; }
  .card-header > .card-title { flex: 1 1 auto; min-width: 0; }
  .card-header > span { color: var(--sb-muted); font-size: var(--sb-text-xs); white-space: nowrap; }
  .card-title {
    font: inherit; font-weight: 650; font-size: var(--sb-text); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    background: transparent; border-color: transparent; padding: 0; min-height: 0; text-align: start;
  }
  .card-title:hover:not(:disabled) { background: transparent; color: var(--sb-accent); }
  .card-title[aria-pressed="true"] { outline: 2px solid var(--sb-focus, Highlight); outline-offset: 3px; color: var(--sb-fg); }
  .fleet-card p { margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .summary { color: var(--sb-fg); font-size: var(--sb-text-sm); }
  .location, .branch { color: var(--sb-muted); font-size: var(--sb-text-xs); font-family: var(--sb-mono); }
  .usage { font-size: var(--sb-text-xs); color: var(--sb-muted); padding-block-start: var(--sb-space-2); border-top: 1px solid var(--sb-border); }
  .usage > span:first-child { color: var(--sb-fg); font-weight: 560; }
  .account { display: inline-flex; align-items: center; gap: .4rem; }
  .account::before { content: ""; inline-size: .5rem; block-size: .5rem; border-radius: 50%; background: var(--dot); }
  .worktree { margin-inline-start: 0.25rem; padding: 0 .35rem; border: 1px solid var(--sb-border-strong); border-radius: 99px; font-family: var(--sb-font); }
  meter { flex: 1; min-width: 1.5rem; }
</style>
