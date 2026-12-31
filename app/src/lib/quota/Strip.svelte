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

  function topWindow(entry: QuotaEntry) {
    return entry.windows.reduce<QuotaEntry['windows'][number] | undefined>(
      (best, window) => (!best || window.usedPercent > best.usedPercent ? window : best), undefined);
  }

  function totalCost(entry: QuotaEntry) {
    return (entry.sessionCostUsd ?? []).reduce((sum, cost) => sum + cost.usd, 0);
  }

  function cacheShare(entry: QuotaEntry) {
    const all = entry.tokens ?? [];
    const input = all.reduce((sum, t) => sum + t.input + t.cached, 0);
    return input > 0 ? Math.round(all.reduce((sum, t) => sum + t.cached, 0) / input * 100) : undefined;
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
    <details class="qd">
      <summary>
        <span class="qd-title">Usage</span>
        {#each entries as entry (`${entry.agent}:${entry.profileId}`)}
          {@const top = topWindow(entry)}
          <span class="chip-q" class:warn={entry.status === 'warn'} class:limit={entry.status === 'limit'}
            style:--dot={$profilesById[entry.profileId]?.color ?? 'var(--sb-border-strong)'} aria-hidden="true">
            <i></i>{AGENT_LABEL[entry.agent]}{entry.profileId === 'prf_default' ? '' : ` · ${$profilesById[entry.profileId]?.name ?? ''}`}
            <b>{top ? `${Math.round(top.usedPercent)}%` : '–'}</b>
            {#if top}<meter min="0" max="100" value={top.usedPercent} tabindex="-1"></meter>{/if}
          </span>
        {/each}
        <span class="qd-toggle" aria-hidden="true">Details</span>
      </summary>
      <div class="qd-body">
    {#each entries as entry (`${entry.agent}:${entry.profileId}`)}
      {@const account = $profilesById[entry.profileId]}
      <div class="q" class:warn={entry.status === 'warn'} class:limit={entry.status === 'limit'}>
        <div class="q-head">
          <strong style:--dot={account?.color ?? 'var(--sb-border-strong)'}>
            {AGENT_LABEL[entry.agent]}{entry.profileId === 'prf_default' ? '' : ` (${account?.name ?? entry.profileId})`}
          </strong>
          {#if entry.status === 'warn' || entry.status === 'limit'}
            <span class="badge">{entry.status === 'warn' ? 'Near limit' : 'Limit'}</span>
          {/if}
        </div>
        {#if entry.windows.length === 0}
          <div class="q-row"><span class="muted">Quota unknown{entry.unknownReason ? ` · ${entry.unknownReason}` : ''}</span></div>
        {/if}
        {#each entry.windows as window (window.id)}
          {@const label = windowLabel(window.id, window.windowMinutes)}
          <div class="q-row">
            <span class="win-label">{label}</span>
            <span class="win-pct">{Math.round(window.usedPercent)}%</span>
            <meter min="0" max="100" value={window.usedPercent} aria-label={`${AGENT_LABEL[entry.agent]} ${label} used`}></meter>
            {#if window.resetsAt !== undefined && Number.isFinite(window.resetsAt) && Math.abs(window.resetsAt) <= 8.64e15}
              <span class="reset" title="Reset time">↻{resetTime.format(window.resetsAt)}</span>
            {/if}
          </div>
          {@const pace = forecast(window.id, window.usedPercent, window.resetsAt, window.windowMinutes, $now)}
          {#if pace}
            <div class="q-row pace" title="Estimate from this window's pace so far">on pace to hit the limit about {resetTime.format(pace.limitAt)}</div>
          {/if}
        {/each}
        {#if (entry.sessionCostUsd?.length ?? 0) > 0 || (entry.tokens?.length ?? 0) > 0}
          <details class="q-usage">
            <summary>Usage{#if totalCost(entry) > 0} · {dollars.format(totalCost(entry))}{/if}{#if cacheShare(entry) !== undefined} · {cacheShare(entry)}% from cache{/if}</summary>
            {#each entry.sessionCostUsd ?? [] as cost (cost.sessionId)}
              <span>{(entry.sessionCostUsd?.length ?? 0) > 1 ? `${$sessions[cost.sessionId]?.name ?? 'Session'}: ` : ''}{dollars.format(cost.usd)} ({entry.agent === 'agy' ? 'list-price estimate' : "Claude's estimate"})</span>
            {/each}
            {#each entry.tokens ?? [] as tokens (tokens.sessionId)}
              <span title={$sessions[tokens.sessionId]?.name}>{(entry.tokens?.length ?? 0) > 1 ? `${$sessions[tokens.sessionId]?.name ?? 'Session'}: ` : ''}{count.format(tokens.input)} input · {count.format(tokens.cached)} cached · {count.format(tokens.output)} output tokens{entry.agent === 'claude' ? ' (latest request)' : ''}{#if tokens.input + tokens.cached > 0} · {Math.round(tokens.cached / (tokens.input + tokens.cached) * 100)}% from cache{/if}</span>
            {/each}
          </details>
        {/if}
        {#if entry.source !== 'none'}
          <small class="q-source">{source[entry.source]}{age(entry.observedAt, $now)}</small>
        {/if}
        {#if entry.agent === 'agy' && refreshSession}
          <div class="q-row">
            <button type="button" class="quiet" disabled={refreshing} onclick={refresh}>
              {refreshing ? 'Refreshing Antigravity quota…' : 'Refresh Antigravity quota'}
            </button>
            {#if refreshError}<span>{refreshError}</span>{/if}
          </div>
        {/if}
      </div>
    {/each}
      </div>
    </details>
  {/if}
</div>

<style>
  .quota-strip { background: var(--sb-bg); border-bottom: 1px solid var(--sb-border); }
  .quota-strip > .muted { display: block; padding: 8px var(--sb-space-4); font-size: var(--sb-text-sm); }
  .qd > summary {
    display: flex; align-items: center; gap: var(--sb-space-2); padding: 6px var(--sb-space-4); list-style: none;
    cursor: pointer; overflow-x: auto; font-weight: 400;
  }
  .qd > summary::-webkit-details-marker { display: none; }
  .qd-title { font-size: var(--sb-text-xs); font-weight: 700; letter-spacing: .08em; text-transform: uppercase; color: var(--sb-muted); margin-inline-end: var(--sb-space-1); }
  .chip-q {
    display: inline-flex; align-items: center; gap: .4rem; padding: 2px .7rem 2px .55rem; white-space: nowrap;
    background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: 99px; font-size: var(--sb-text-sm);
  }
  .chip-q i { inline-size: .5rem; block-size: .5rem; border-radius: 50%; background: var(--dot); flex: none; }
  .chip-q b { font-weight: 650; }
  .chip-q meter { inline-size: 2.6rem; }
  .chip-q.warn { border-color: color-mix(in srgb, var(--sb-state-needs) 60%, var(--sb-border)); }
  .chip-q.limit { border-color: color-mix(in srgb, var(--sb-state-error) 70%, var(--sb-border)); }
  .chip-q.warn b { color: var(--sb-state-needs); }
  .chip-q.limit b { color: var(--sb-state-error); }
  .qd-toggle { margin-inline-start: auto; color: var(--sb-accent); font-size: var(--sb-text-sm); font-weight: 600; white-space: nowrap; }
  .qd-toggle::after { content: " ▾"; }
  .qd[open] .qd-toggle::after { content: " ▴"; }
  .qd-body { display: flex; align-items: flex-start; gap: var(--sb-space-2); padding: 0 var(--sb-space-4) var(--sb-space-3); overflow-x: auto; }
  .q {
    display: grid; align-content: start; gap: 3px; inline-size: 17.5rem; flex: none;
    padding: var(--sb-space-2) var(--sb-space-3); background: var(--sb-surface);
    border: 1px solid var(--sb-border); border-radius: var(--sb-radius);
  }
  .q.warn { border-color: color-mix(in srgb, var(--sb-state-needs) 55%, var(--sb-border)); }
  .q.limit { border-color: color-mix(in srgb, var(--sb-state-error) 65%, var(--sb-border)); }
  .q-head { display: flex; align-items: baseline; gap: var(--sb-space-2); flex-wrap: wrap; }
  .q-head strong { display: inline-flex; align-items: center; gap: .45rem; font-size: var(--sb-text-sm); }
  .q-head strong::before {
    content: ""; inline-size: .55rem; block-size: .55rem; border-radius: 50%; background: var(--dot); flex: none;
  }
  .q-source { font-size: var(--sb-text-xs); }
  .badge {
    padding: 0 .45rem; border-radius: 99px; font-size: var(--sb-text-xs); font-weight: 700;
    border: 1px solid currentColor;
  }
  .warn .badge { color: var(--sb-state-needs); }
  .limit .badge { color: var(--sb-state-error); }
  .q-row { display: flex; align-items: center; gap: var(--sb-space-2); font-size: var(--sb-text-sm); }
  .win-label { inline-size: 2.4rem; color: var(--sb-muted); }
  .win-pct { inline-size: 2.4rem; font-weight: 650; text-align: end; }
  .q-row meter { flex: 1; min-inline-size: 4rem; }
  .reset { color: var(--sb-muted); font-size: var(--sb-text-xs); white-space: nowrap; }
  .pace { color: var(--sb-muted); font-style: italic; font-size: var(--sb-text-xs); }
  .q-usage { display: grid; gap: 2px; padding-block-start: 3px; border-top: 1px dashed var(--sb-border); color: var(--sb-muted); font-size: var(--sb-text-xs); }
  .q-usage summary { cursor: pointer; color: var(--sb-fg); font-weight: 560; }
  .q-usage > span { display: block; padding-inline-start: .9rem; line-height: 1.35; }
  .warn meter::-webkit-meter-optimum-value, .warn meter::-webkit-meter-suboptimum-value, .warn meter::-webkit-meter-even-less-good-value { background: var(--sb-state-needs); }
  .limit meter::-webkit-meter-optimum-value, .limit meter::-webkit-meter-suboptimum-value, .limit meter::-webkit-meter-even-less-good-value { background: var(--sb-state-error); }
</style>
