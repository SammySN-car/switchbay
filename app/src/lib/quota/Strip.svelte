<script lang="ts">
  import type { Readable } from 'svelte/store';
  import type { QuotaEntry, QuotaSource, SessionSummary } from '../protocol/generated';
  import { AGENT_LABEL } from '../layout/quota';
  import { now } from '../fleet/ticker';
  import { agentProfileKey } from '../stores';
  import { profilesById } from '../profiles/state';
  import { rpc } from '../rpc';
  import { windowLabel } from './labels';
  import { forecast } from './forecast';

  let { quota, sessions }: {
    quota: Readable<Record<string, QuotaEntry>>; sessions: Readable<Record<string, SessionSummary>>;
  } = $props();
  const entries = $derived.by(() => {
    const all = { ...$quota };
    for (const session of Object.values($sessions)) {
      if (!session.live) continue;
      const { agent, profileId } = session;
      all[agentProfileKey(agent, profileId)] ??= {
        agent, profileId, status: 'unknown', windows: [], source: 'none',
        unknownReason: unknownReason(session),
      };
    }
    return Object.values(all).sort((a, b) => a.agent.localeCompare(b.agent) || a.profileId.localeCompare(b.profileId));
  });
  const source: Record<QuotaSource, string> = {
    claude_statusline: 'Claude statusline', codex_app_server: 'Codex app-server',
    agy_title: 'Antigravity title relay', agy_usage: 'Antigravity usage',
    gemini_screen: 'Gemini usage-limit dialog', none: 'No vendor source',
  };
  const resetTime = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
  const dollars = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'USD' });
  const count = new Intl.NumberFormat();
  const refreshSession = $derived(Object.values($sessions).find((session) => {
    if (session.agent !== 'agy' || !session.live) return false;
    const version = session.agentVersion?.match(/^(\d+)\.(\d+)\.(\d+)/);
    if (!version) return false;
    const [, major, minor, patch] = version.map(Number);
    return major > 1 || (major === 1 && (minor > 5 || (minor === 5 && patch >= 22)));
  }));
  let refreshing = $state(false);
  let refreshError = $state('');

  async function refresh(event: MouseEvent) {
    if (!event.isTrusted || !refreshSession || refreshing) return;
    refreshing = true;
    refreshError = '';
    try {
      await rpc('quota.refresh', { sessionId: refreshSession.sessionId });
    } catch {
      refreshError = 'Could not refresh Antigravity quota';
    } finally {
      refreshing = false;
    }
  }

  function unknownReason(session: SessionSummary) {
    switch (session.agent) {
      case 'claude': return 'Waiting for a Claude statusline sample';
      case 'codex': return session.capabilities.codexMode === 'tui' ? 'Codex quota requires app-server mode' : 'Waiting for a Codex app-server sample';
      case 'agy': return 'Waiting for an Antigravity title relay sample';
      case 'gemini': return 'Gemini CLI shows usage only when its daily limit is reached';
      case 'generic': return 'This CLI reports no quota through Switchbay';
    }
  }

  function age(at: number | undefined, time: number) {
    if (at === undefined) return '';
    const seconds = Math.max(0, Math.floor((time - at) / 1000));
    if (seconds === 0) return ' · just now';
    return seconds < 60 ? ` · ${seconds} sec ago` : ` · ${Math.floor(seconds / 60)} min ago`;
  }
</script>

<div class="quota-strip" role="status" aria-label="Quota">
  {#if entries.length === 0}
    <span class="muted">Quota: no data yet</span>
  {:else}
    {#each entries as entry (`${entry.agent}:${entry.profileId}`)}
      {@const account = $profilesById[entry.profileId]}
      <div class:warn={entry.status === 'warn'} class:limit={entry.status === 'limit'}>
        <strong style:border-inline-start={account ? `3px solid ${account.color}` : undefined}
          style:padding-inline-start={account ? '0.35rem' : undefined}>
          {AGENT_LABEL[entry.agent]}{entry.profileId === 'prf_default' ? '' : ` (${account?.name ?? entry.profileId})`}
        </strong>
        {#if entry.status === 'warn' || entry.status === 'limit'}
          <span>{entry.status === 'warn' ? 'Near limit' : 'Limit'}</span>
        {/if}
        {#if entry.windows.length === 0}
          <span>Quota unknown{entry.unknownReason ? ` · ${entry.unknownReason}` : ''}</span>
        {/if}
        {#each entry.windows as window (window.id)}
          {@const label = windowLabel(window.id, window.windowMinutes)}
          <span>{label} {Math.round(window.usedPercent)}%</span>
          <meter min="0" max="100" value={window.usedPercent} aria-label={`${AGENT_LABEL[entry.agent]} ${label} used`}></meter>
          {#if window.resetsAt !== undefined && Number.isFinite(window.resetsAt) && Math.abs(window.resetsAt) <= 8.64e15}
            <span title="Reset time">↻{resetTime.format(window.resetsAt)}</span>
          {/if}
          {@const pace = forecast(window.id, window.usedPercent, window.resetsAt, window.windowMinutes, $now)}
          {#if pace}
            <span class="pace" title="Estimate from this window's pace so far">on pace to hit the limit about {resetTime.format(pace.limitAt)}</span>
          {/if}
        {/each}
        {#each entry.sessionCostUsd ?? [] as cost (cost.sessionId)}
          <span>{(entry.sessionCostUsd?.length ?? 0) > 1 ? `${$sessions[cost.sessionId]?.name ?? 'Session'}: ` : ''}{dollars.format(cost.usd)} ({entry.agent === 'agy' ? 'list-price estimate' : "Claude's estimate"})</span>
        {/each}
        {#each entry.tokens ?? [] as tokens (tokens.sessionId)}
          <span title={$sessions[tokens.sessionId]?.name}>{(entry.tokens?.length ?? 0) > 1 ? `${$sessions[tokens.sessionId]?.name ?? 'Session'}: ` : ''}{count.format(tokens.input)} input · {count.format(tokens.cached)} cached · {count.format(tokens.output)} output tokens{entry.agent === 'claude' ? ' (latest request)' : ''}{#if tokens.input + tokens.cached > 0} · {Math.round(tokens.cached / (tokens.input + tokens.cached) * 100)}% from cache{/if}</span>
        {/each}
        {#if entry.source !== 'none'}
          <small>{source[entry.source]}{age(entry.observedAt, $now)}</small>
        {/if}
        {#if entry.agent === 'agy' && refreshSession}
          <button type="button" disabled={refreshing} onclick={refresh}>
            {refreshing ? 'Refreshing Antigravity quota…' : 'Refresh Antigravity quota'}
          </button>
          {#if refreshError}<span>{refreshError}</span>{/if}
        {/if}
      </div>
    {/each}
  {/if}
</div>

<style>
  .quota-strip { display: flex; flex-wrap: wrap; gap: 0.5rem 1rem; padding: 0.25rem 0.875rem; }
  .quota-strip > div { display: flex; flex-wrap: wrap; align-items: center; gap: 0.35rem; }
  .quota-strip meter { inline-size: 3rem; }
  .pace { font-style: italic; }
  .warn, .limit { border-block-end: 2px solid currentColor; }
</style>
