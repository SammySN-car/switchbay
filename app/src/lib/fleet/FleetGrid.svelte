<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { readable, type Readable } from 'svelte/store';
  import type { QuotaEntry, SessionSummary, StateClaimRecord, TimelineEvent } from '../protocol/generated';
  import type { LayoutStore } from '../layout/layout';
  import { profilesById } from '../profiles/state';
  import { AGENT_LABEL } from '../layout/quota';
  import { STATE_LABEL, STATE_PRIORITY, compareSessions } from '../layout/states';
  import { agentProfileKey } from '../stores';
  import FleetCard from './FleetCard.svelte';

  let {
    sessions, layout, quotas = readable({}), timelines = readable({}),
    lastClaims = readable({}), native = isTauri(),
  }: {
    sessions: Readable<Record<string, SessionSummary>>;
    layout: LayoutStore;
    quotas?: Readable<Record<string, QuotaEntry>>;
    timelines?: Readable<Record<string, TimelineEvent[]>>;
    lastClaims?: Readable<Record<string, StateClaimRecord>>;
    native?: boolean;
  } = $props();

  let sort = $state('state');
  let agent = $state('');
  let profile = $state('');
  let repo = $state('');
  let stateFilter = $state('');
  let group = $state('none');
  const all = $derived(Object.values($sessions));
  // V-01 / NFR-006: the first frame that shows session cards, timed by tests/perf.
  let fleetMarked = false;
  $effect(() => {
    if (!fleetMarked && all.length > 0) {
      fleetMarked = true;
      window.requestAnimationFrame(() => performance.mark('switchbay:fleet-ready'));
    }
  });

  const agents = $derived([...new Set(all.map((session) => session.agent))].sort());
  const profiles = $derived([...new Set(all.map((session) => session.profileId))].sort());
  const repositories = $derived([...new Set(all.flatMap((session) => session.repoRoot ? [session.repoRoot] : []))].sort());
  const visible = $derived(all.filter((session) =>
    (!agent || session.agent === agent) &&
    (!profile || session.profileId === profile) &&
    (!repo || session.repoRoot === repo) &&
    (!stateFilter || session.state.state === stateFilter)
  ).sort((a, b) => {
    if (sort === 'activity') return b.lastActivityAt - a.lastActivityAt || compareSessions(a, b);
    if (sort === 'name') return a.name.localeCompare(b.name) || compareSessions(a, b);
    return compareSessions(a, b);
  }));

  const groups = $derived.by(() => {
    const result = new Map<string, SessionSummary[]>();
    for (const session of visible) {
      const key = session.repoRoot ?? '';
      const entries = result.get(key) ?? [];
      entries.push(session);
      result.set(key, entries);
    }
    return [...result.entries()].sort(([a], [b]) => a.localeCompare(b));
  });

  function basename(path: string): string {
    return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
  }
</script>

{#if all.length > 0}
  <div class="fleet-controls" role="group" aria-label="Fleet filters">
    <label>Sort
      <select bind:value={sort}>
        <option value="state">State priority</option>
        <option value="activity">Last activity</option>
        <option value="name">Name</option>
      </select>
    </label>
    <label>Agent
      <select bind:value={agent}>
        <option value="">All agents</option>
        {#each agents as id (id)}<option value={id}>{AGENT_LABEL[id]}</option>{/each}
      </select>
    </label>
    <label>Profile
      <select bind:value={profile}>
        <option value="">All profiles</option>
        {#each profiles as id (id)}<option value={id}>{$profilesById[id]?.name ?? (id === 'prf_default' ? 'Default' : 'Profile unavailable')}</option>{/each}
      </select>
    </label>
    <label>Repository
      <select bind:value={repo}>
        <option value="">All repositories</option>
        {#each repositories as path (path)}<option value={path}>{path}</option>{/each}
      </select>
    </label>
    <label>State
      <select bind:value={stateFilter}>
        <option value="">All states</option>
        {#each STATE_PRIORITY as name (name)}<option value={name}>{STATE_LABEL[name]}</option>{/each}
      </select>
    </label>
    <label>Group
      <select bind:value={group}>
        <option value="none">None</option>
        <option value="repo">Repository</option>
      </select>
    </label>
  </div>
{/if}

{#snippet cards(entries: SessionSummary[], label: string)}
  <ul class="fleet-grid" aria-label={label}>
    {#each entries as session (session.sessionId)}
      <li>
        <FleetCard {session} {layout} {native}
          latest={$timelines[session.sessionId]?.at(-1)}
          claim={$lastClaims[session.sessionId]}
          quota={$quotas[agentProfileKey(session.agent, session.profileId)]} />
      </li>
    {/each}
  </ul>
{/snippet}

{#if visible.length === 0}
  <p class="muted">{all.length === 0 ? 'No sessions yet.' : 'No sessions match these filters.'}</p>
{:else if group === 'repo'}
  {#each groups as [path, entries] (path)}
    <section>
      <h2 title={path}>{path ? basename(path) : 'No repository'}</h2>
      {@render cards(entries, path || 'No repository')}
    </section>
  {/each}
{:else}
  {@render cards(visible, 'Fleet')}
{/if}

<style>
  .fleet-controls {
    display: flex; flex-wrap: wrap; align-items: end; gap: var(--sb-space-3); margin-block: 0 var(--sb-space-4);
    padding: var(--sb-space-3); background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius);
  }
  .fleet-controls label { display: grid; gap: 2px; font-size: var(--sb-text-xs); text-transform: uppercase; letter-spacing: .06em; font-weight: 650; }
  .fleet-controls select { max-width: 18rem; min-height: 1.85rem; text-transform: none; letter-spacing: 0; font-weight: 400; font-size: var(--sb-text-sm); }
  .fleet-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(15rem, 100%), 1fr));
    gap: var(--sb-space-3);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .fleet-grid li { min-width: 0; }
  section h2 { font-size: var(--sb-text-sm); text-transform: uppercase; letter-spacing: .08em; color: var(--sb-muted); margin-block: var(--sb-space-4) var(--sb-space-2); }
</style>
