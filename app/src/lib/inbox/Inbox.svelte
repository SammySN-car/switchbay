<script lang="ts">
  import { onMount } from 'svelte';
  import { AGENT_LABEL } from '../layout/quota';
  import type { AgentId, Approval, ApprovalListResult, ApprovalRespondParams, ApprovalRespondResult, ApprovalStatus, ProfileListResult } from '../protocol/generated';
  import type { Stores } from '../stores';
  import { rpc } from '../rpc';
  import Card from './Card.svelte';

  let { stores, onjump, call = rpc }: { stores: Stores; onjump: (id: string) => void; call?: typeof rpc } = $props();
  let approvals = $derived(stores.approvals);
  let sessions = $derived(stores.sessions);
  let notices = $derived(stores.notices);
  let view = $state<'pending' | 'history'>('pending');
  let now = $state(Date.now());
  let loadError = $state(false);
  let historyError = $state(false);
  let historyLoading = $state(false);
  let history = $state<Approval[]>([]);
  let profileNames = $state<Record<string, string>>({ prf_default: 'Default' });
  let status = $state<ApprovalStatus | ''>('');
  let agent = $state<AgentId | ''>('');
  let profile = $state('');
  let sessionId = $state('');
  let date = $state('');
  let canLoadMore = $state(false);
  let generation = 0;

  const PAGE_SIZE = 100;
  const statusLabel: Record<ApprovalStatus, string> = {
    pending: 'Pending', allowed: 'Allowed once', allowed_session: 'Allowed for session',
    denied: 'Denied', cancelled_turn: 'Turn cancelled', timeout_native: 'Timed out',
    answered_in_pane: 'Answered in pane', expired: 'Expired', withdrawn: 'Withdrawn',
  };
  const profileOf = (sessionId: string) => $sessions[sessionId]?.profileId ?? '';
  const cards = $derived(Object.values($approvals).filter((approval) => (approval.status === 'pending'
    || approval.status === 'timeout_native' && now - (approval.resolvedAt ?? approval.createdAt) <= 600_000)
    && (!profile || profileOf(approval.sessionId) === profile))
    .sort((a, b) => a.createdAt - b.createdAt || a.approvalId.localeCompare(b.approvalId)));
  const pendingCount = $derived(cards.filter((card) => card.status === 'pending').length);
  const historyRows = $derived(history.filter((row) => (!agent || row.agent === agent) &&
    (!profile || profileOf(row.sessionId) === profile) &&
    (!status || row.status === status) && (!date || new Date(row.createdAt).toLocaleDateString('sv-SE') === date)));
  const unresolvedOverlay = $derived($notices.filter((notice) => notice.code === 'SC-X08').at(-1));

  onMount(() => {
    let mounted = true;
    const ticker = window.setInterval(() => { now = Date.now(); }, 1000);
    call<ApprovalListResult>('approval.list', {}).then(({ approvals: rows }) => {
      if (!mounted) return;
      approvals.update((current) => ({ ...Object.fromEntries(rows.map((row) => [row.approvalId, row])), ...current }));
    }).catch(() => { if (mounted) loadError = true; });
    call<ProfileListResult>('profile.list', {}).then(({ profiles }) => {
      if (mounted && profiles) profileNames = Object.fromEntries(profiles.map((profile) => [profile.profileId, profile.name]));
    }).catch(() => {});
    return () => { mounted = false; generation += 1; window.clearInterval(ticker); };
  });

  async function respond(params: ApprovalRespondParams) {
    const { approval } = await call<ApprovalRespondResult>('approval.respond', params);
    approvals.update((current) => {
      const existing = current[approval.approvalId];
      if (existing && existing.status !== 'pending') return current;
      return { ...current, [approval.approvalId]: approval };
    });
  }

  async function loadHistory(append = false) {
    const request = ++generation;
    historyLoading = true;
    historyError = false;
    const beforeCreatedAt = append ? history.at(-1)?.createdAt : undefined;
    try {
      const result = await call<ApprovalListResult>('approval.history', {
        limit: PAGE_SIZE,
        ...(sessionId ? { sessionId } : {}),
        ...(beforeCreatedAt !== undefined ? { beforeCreatedAt } : {}),
      });
      if (generation !== request) return;
      history = append ? [...history, ...result.approvals] : result.approvals;
      canLoadMore = result.approvals.length === PAGE_SIZE;
    } catch {
      if (generation === request) historyError = true;
    } finally {
      if (generation === request) historyLoading = false;
    }
  }

  function showHistory() {
    view = 'history';
    void loadHistory();
  }
</script>

<section aria-labelledby="inbox-title">
  <header>
    <h1 id="inbox-title">Approval inbox</h1>
    <span class="count" class:some={pendingCount > 0} aria-live="polite">{pendingCount} pending</span>
    <div class="tabs" role="group" aria-label="Inbox view">
      <button type="button" aria-pressed={view === 'pending'} onclick={() => view = 'pending'}>Pending</button>
      <button type="button" aria-pressed={view === 'history'} onclick={showHistory}>History</button>
    </div>
  </header>
  {#if Object.keys(profileNames).length > 1}
    <label class="profile-filter">Filter by profile
      <select bind:value={profile}>
        <option value="">All profiles</option>
        {#each Object.entries(profileNames) as [id, name] (id)}<option value={id}>{name}</option>{/each}
      </select>
    </label>
  {/if}
  {#if view === 'pending'}
    {#if unresolvedOverlay}
      <aside>
        <span>{unresolvedOverlay.message}</span>
        {#if unresolvedOverlay.sessionId}
          <button type="button" onclick={() => onjump(unresolvedOverlay.sessionId!)}>Jump to pane</button>
        {/if}
        <button type="button" onclick={() => notices.update((all) => all.filter((n) => n.seq !== unresolvedOverlay?.seq))}>Dismiss</button>
      </aside>
    {/if}
    <div class="cards" data-inbox-list>
      {#each cards as approval (approval.approvalId)}
        <Card {approval} session={$sessions[approval.sessionId]}
          profileName={profileNames[$sessions[approval.sessionId]?.profileId ?? '']} {now} onrespond={respond} {onjump} />
      {:else}
        <p>{loadError ? 'Could not load approval requests.' : profile ? 'No pending approvals for this profile.' : 'No pending approvals.'}</p>
      {/each}
    </div>
  {:else}
    <div class="filters">
      <label>Filter by session
        <select bind:value={sessionId} onchange={() => loadHistory()}>
          <option value="">All sessions</option>
          {#each Object.values($sessions) as session (session.sessionId)}
            <option value={session.sessionId}>{session.name}</option>
          {/each}
        </select>
      </label>
      <label>Filter by agent
        <select bind:value={agent}>
          <option value="">All agents</option>
          {#each Object.entries(AGENT_LABEL) as [id, label] (id)}<option value={id}>{label}</option>{/each}
        </select>
      </label>
      <label>Filter by status
        <select bind:value={status}>
          <option value="">All statuses</option>
          {#each Object.entries(statusLabel).filter(([id]) => id !== 'pending') as [id, label] (id)}
            <option value={id}>{label}</option>
          {/each}
        </select>
      </label>
      <label>Filter by date <input type="date" bind:value={date} /></label>
    </div>
    {#if historyError}<p role="status">Could not load approval history.</p>{/if}
    {#if historyRows.length > 0}
      <table>
        <thead><tr><th>Session</th><th>Agent</th><th>Request</th><th>Status</th><th>Time</th></tr></thead>
        <tbody>
          {#each historyRows as row (row.approvalId)}
            <tr>
              <td title={row.sessionId}>{$sessions[row.sessionId]?.name ?? 'Removed session'}</td>
              <td>{AGENT_LABEL[row.agent]}</td>
              <td>{row.toolName ?? row.kind}</td>
              <td>{statusLabel[row.status]}</td>
              <td>{new Date(row.resolvedAt ?? row.createdAt).toLocaleString()}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if !historyError}
      <p>{historyLoading ? 'Loading history…' : 'No matching approval history.'}</p>
    {/if}
    {#if canLoadMore}
      <button type="button" onclick={() => loadHistory(true)} disabled={historyLoading}>Load older</button>
    {/if}
  {/if}
</section>

<style>
  section, .cards { display: grid; gap: var(--sb-space-4); }
  header, .tabs, aside { display: flex; align-items: center; gap: var(--sb-space-3); flex-wrap: wrap; }
  header h1 { margin: 0; }
  .count { color: var(--sb-muted); font-size: var(--sb-text-sm); }
  .count.some { color: var(--sb-state-needs); font-weight: 600; }
  .tabs { margin-inline-start: auto; }
  .filters { display: grid; grid-template-columns: repeat(auto-fit, minmax(10rem, 1fr)); gap: var(--sb-space-3); align-items: end; }
  .profile-filter { max-width: 18rem; }
  aside { padding: var(--sb-space-2) var(--sb-space-3); border-inline-start: 3px solid var(--sb-state-needs); background: var(--sb-surface); border-radius: var(--sb-radius-sm); font-size: var(--sb-text-sm); }
  label { display: grid; gap: 2px; font-size: var(--sb-text-xs); color: var(--sb-muted); font-weight: 600; }
  table { font-size: var(--sb-text-sm); }
</style>
