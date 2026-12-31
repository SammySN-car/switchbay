<script lang="ts">
  // Handoff board (08 §8, FR-606) with resume source (08 §9, FR-608) and delete package (08 §3).
  import { onMount } from 'svelte';
  import type { Readable, Writable } from 'svelte/store';
  import type {
    Handoff, HandoffGetResult, HandoffListResult, HandoffReason, HandoffResumeSourceResult, HandoffStatus,
    SessionSummary,
  } from '../protocol/generated';
  import { AGENT_LABEL } from '../layout/quota';
  import { gestureAt } from '../inbox/gesture';
  import { rpc } from '../rpc';
  import { profilesById } from '../profiles/state';
  import Chain from './Chain.svelte';

  let { handoffs, sessions, call = rpc, onjump, onresume }: {
    handoffs: Writable<Record<string, Handoff>>;
    sessions: Readable<Record<string, SessionSummary>>;
    call?: typeof rpc;
    onjump: (sessionId: string) => void;
    onresume: (session: SessionSummary) => void;
  } = $props();

  const STATUS: Record<HandoffStatus, string> = {
    draft: 'Draft', awaiting_summary: 'Awaiting summary', ready: 'Ready', launching: 'Launching',
    launched: 'Launched', completed: 'Completed', failed: 'Failed', cancelled: 'Cancelled',
  };
  const REASON: Record<HandoffReason, string> = {
    manual: 'Manual', limit_hit: 'Limit hit', task_done: 'Task done', resume_back: 'Resume back',
  };
  const OPEN: HandoffStatus[] = ['draft', 'awaiting_summary', 'ready', 'launching'];
  const FINISHED: HandoffStatus[] = ['launched', 'completed', 'failed', 'cancelled'];
  // Statuses where the source was actually handed off (a cancelled draft never was).
  const RESUMABLE: HandoffStatus[] = ['launched', 'completed', 'failed'];
  const SIZE = { cols: 120, rows: 30 };

  type Panel =
    | { kind: 'package'; id: string; markdown?: string; missing?: boolean }
    | { kind: 'resume'; id: string; returnPackage: boolean; dirty: boolean; confirmDirty: boolean }
    | { kind: 'delete'; id: string };

  let statusFilter = $state<'all' | HandoffStatus>('all');
  let repoFilter = $state('all');
  let profileFilter = $state('all');
  let chainFor = $state<string>();
  let panel = $state<Panel>();
  let busy = $state(false);
  let error = $state('');
  let notice = $state('');

  const all = $derived(Object.values($handoffs).sort((a, b) => b.createdAt - a.createdAt));
  const repos = $derived([...new Set(all.map((h) => h.worktreePath))].sort());
  const rows = $derived(all.filter((h) => (statusFilter === 'all' || h.status === statusFilter)
    && (repoFilter === 'all' || h.worktreePath === repoFilter)
    && (profileFilter === 'all' || h.targetProfileId === profileFilter
      || $sessions[h.sourceSessionId]?.profileId === profileFilter)));
  const profileOptions = $derived(Object.values($profilesById));

  onMount(() => {
    call<HandoffListResult>('handoff.list', { limit: 500 })
      .then(({ handoffs: list }) => handoffs.update((current) => ({
        ...Object.fromEntries(list.map((h) => [h.handoffId, h])), ...current,
      })))
      .catch(() => { error = 'Could not load handoffs.'; });
  });

  function label(sessionId: string | undefined, agent: Handoff['sourceAgent']) {
    const session = sessionId ? $sessions[sessionId] : undefined;
    return session ? `${AGENT_LABEL[agent]} · ${session.name}` : AGENT_LABEL[agent];
  }

  function canResume(h: Handoff) {
    const source = $sessions[h.sourceSessionId];
    return RESUMABLE.includes(h.status) && !!source && !source.live && source.resumable;
  }

  /** A package folder exists only once a launch started writing it (08 §3). */
  function written(h: Handoff) {
    return FINISHED.includes(h.status) && h.launchedAt !== undefined;
  }

  function returnAvailable(h: Handoff) {
    return !!h.targetSessionId && (h.status === 'launched' || h.status === 'completed');
  }

  function show(next: Panel) {
    panel = next;
    error = '';
    notice = '';
  }

  async function openPackage(h: Handoff) {
    show({ kind: 'package', id: h.handoffId });
    try {
      const { packageMarkdown } = await call<HandoffGetResult>('handoff.get', { handoffId: h.handoffId });
      if (panel?.kind === 'package' && panel.id === h.handoffId) {
        panel = packageMarkdown === undefined || packageMarkdown === null
          ? { ...panel, missing: true } : { ...panel, markdown: packageMarkdown };
      }
    } catch {
      error = 'Could not read the handoff package.';
    }
  }

  async function cancel(h: Handoff) {
    error = '';
    try {
      await call('handoff.cancel', { handoffId: h.handoffId });
    } catch {
      error = 'Could not cancel the handoff.';
    }
  }

  async function resume(event: MouseEvent) {
    if (panel?.kind !== 'resume' || busy || event.type !== 'click' || gestureAt(event) === undefined) return;
    if (panel.dirty && !panel.confirmDirty) return;
    const current = panel;
    busy = true;
    error = '';
    try {
      const result = await call<HandoffResumeSourceResult>('handoff.resumeSource', {
        handoffId: current.id, createReturnPackage: current.returnPackage, size: SIZE,
        ...(current.returnPackage && current.confirmDirty ? { confirmDirty: true } : {}),
      });
      const created = result.handoff;
      if (created) handoffs.update((list) => ({ ...list, [created.handoffId]: created }));
      panel = undefined;
      onresume(result.session);
    } catch (failure) {
      if (String(failure).includes('-32032')) {
        panel = { ...current, dirty: true, confirmDirty: false };
        error = 'The worktree has uncommitted changes. Confirm below to resume with them as they are.';
      } else {
        error = 'Could not resume the source session.';
      }
    } finally {
      busy = false;
    }
  }

  async function deletePackage(event: MouseEvent) {
    if (panel?.kind !== 'delete' || busy || event.type !== 'click' || gestureAt(event) === undefined) return;
    const id = panel.id;
    busy = true;
    error = '';
    try {
      await call('handoff.deletePackage', { handoffId: id });
      panel = undefined;
      notice = 'Package files deleted.';
    } catch (failure) {
      error = String(failure).includes('did not write')
        ? 'Switchbay removed its own files. Files you added are still in the package folder.'
        : 'Could not delete the package. It may already be gone or changed outside Switchbay.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="board" aria-labelledby="handoff-board-heading">
  <h1 id="handoff-board-heading">Handoffs</h1>
  <div class="filters">
    <label>Status
      <select bind:value={statusFilter}>
        <option value="all">All</option>
        {#each Object.entries(STATUS) as [value, text] (value)}<option {value}>{text}</option>{/each}
      </select>
    </label>
    <label>Folder
      <select bind:value={repoFilter}>
        <option value="all">All folders</option>
        {#each repos as repo (repo)}<option value={repo}>{repo}</option>{/each}
      </select>
    </label>
    {#if profileOptions.length > 1}
      <label>Profile
        <select bind:value={profileFilter}>
          <option value="all">All profiles</option>
          {#each profileOptions as p (p.profileId)}<option value={p.profileId}>{p.name}</option>{/each}
        </select>
      </label>
    {/if}
  </div>

  {#if error}<p role="alert">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}

  {#if rows.length === 0}
    <p>No handoffs yet. Use <strong>Hand off</strong> on a session to create one.</p>
  {:else}
    <table>
      <thead>
        <tr><th scope="col">Source → Target</th><th scope="col">Reason</th><th scope="col">Created</th>
          <th scope="col">Status</th><th scope="col">Actions</th></tr>
      </thead>
      <tbody>
        {#each rows as h (h.handoffId)}
          <tr data-handoff-id={h.handoffId}>
            <td>{label(h.sourceSessionId, h.sourceAgent)} → {label(h.targetSessionId, h.targetAgent)}</td>
            <td>{REASON[h.reason]}</td>
            <td><time datetime={new Date(h.createdAt).toISOString()}>{new Date(h.createdAt).toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })}</time></td>
            <td><span class="pill" class:pass={h.status === 'completed' || h.status === 'launched'}>{STATUS[h.status]}</span>{#if h.error}<br /><small>{h.error}</small>{/if}</td>
            <td class="actions">
              <button type="button" class="quiet" onclick={() => chainFor = chainFor === h.sourceSessionId ? undefined : h.sourceSessionId}
                aria-pressed={chainFor === h.sourceSessionId}>Chain</button>
              {#if written(h)}
                <button type="button" class="quiet" onclick={() => openPackage(h)}>Open package</button>
              {/if}
              {#if h.targetSessionId && $sessions[h.targetSessionId]}
                <button type="button" onclick={() => onjump(h.targetSessionId!)}>Jump to target</button>
              {/if}
              {#if canResume(h)}
                <button type="button" class="quiet" onclick={() => show({
                  kind: 'resume', id: h.handoffId, returnPackage: returnAvailable(h), dirty: false, confirmDirty: false,
                })}>Resume source</button>
              {/if}
              {#if written(h)}
                <button type="button" class="quiet danger-text" onclick={() => show({ kind: 'delete', id: h.handoffId })}>Delete package</button>
              {/if}
              {#if OPEN.includes(h.status)}
                <button type="button" class="quiet danger-text" onclick={() => cancel(h)}>Cancel</button>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  {#if chainFor}
    {#key `${chainFor}:${all.length}`}
      <Chain sessionId={chainFor} {call} {onjump} />
    {/key}
  {/if}

  {#if panel?.kind === 'package'}
    {@const current = panel}
    <section aria-label="Handoff package">
      {#if current.missing}
        <p>The package folder is missing or was changed outside Switchbay.</p>
      {:else if current.markdown !== undefined}
        <pre>{current.markdown}</pre>
      {:else}
        <p>Loading package…</p>
      {/if}
      <button type="button" onclick={() => panel = undefined}>Close</button>
    </section>
  {:else if panel?.kind === 'resume'}
    {@const current = panel}
    {@const h = $handoffs[current.id]}
    <section aria-label="Resume source">
      <p>Resume {label(h?.sourceSessionId, h?.sourceAgent ?? 'generic')} with its own native resume, in the same folder.</p>
      {#if h && returnAvailable(h)}
        <label><input type="checkbox" bind:checked={panel.returnPackage} />
          First write a return package from {label(h.targetSessionId, h.targetAgent)} and point the resumed session at it</label>
      {/if}
      {#if current.dirty && current.returnPackage}
        <label><input type="checkbox" bind:checked={panel.confirmDirty} />
          I understand: uncommitted changes stay in place and the resumed agent sees them as they are</label>
      {/if}
      <button type="button" disabled={busy || (current.dirty && current.returnPackage && !current.confirmDirty)}
        onclick={resume}>Resume {AGENT_LABEL[h?.sourceAgent ?? 'generic']}</button>
      <button type="button" onclick={() => panel = undefined}>Cancel</button>
    </section>
  {:else if panel?.kind === 'delete'}
    <section aria-label="Delete package">
      <p>Delete the files Switchbay wrote for this handoff (HANDOFF.md, meta.json and any overflow files)?
        Files you added to the folder are kept. The board entry stays.</p>
      <button type="button" disabled={busy} onclick={deletePackage}>Delete package files</button>
      <button type="button" onclick={() => panel = undefined}>Keep package</button>
    </section>
  {/if}
</section>

<style>
  .filters {
    display: flex;
    gap: var(--sb-space-3);
    margin-block: var(--sb-space-2) var(--sb-space-4);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sb-space-1);
  }
  .actions button { min-height: 1.7rem; font-size: var(--sb-text-sm); }
  .danger-text { color: var(--sb-state-error); }
  .filters label { display: grid; gap: 2px; font-size: var(--sb-text-xs); color: var(--sb-muted); font-weight: 600; }
  td { font-size: var(--sb-text-sm); }
  pre {
    max-height: 24rem;
    overflow: auto;
    white-space: pre-wrap;
  }
  section[aria-label] {
    border-top: 1px solid var(--sb-border);
    margin-top: 0.75rem;
    padding-top: 0.5rem;
  }
</style>
