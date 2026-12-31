<script lang="ts">
  // Read-only inventory (11 §3, FR-901..906, I-03): what each agent loads, where it came from,
  // and which agents see each skill or instruction file. No install/enable/sync (FR-904).
  import { onMount } from 'svelte';
  import type { Readable, Writable } from 'svelte/store';
  import type {
    AgentId, InventoryGetResult, InventoryItem, InventorySnapshot, SessionSummary,
  } from '../protocol/generated';
  import type { InventoryEntry } from '../stores';
  import { gestureAt } from '../inbox/gesture';
  import { profilesById } from '../profiles/state';
  import { rpc } from '../rpc';
  import { MCP_NOTICE } from './notice';

  let { inventory, sessions, call = rpc }: {
    inventory: Writable<Record<string, InventoryEntry>>;
    sessions: Readable<Record<string, SessionSummary>>;
    call?: typeof rpc;
  } = $props();

  const AGENTS: { id: AgentId; label: string }[] = [
    { id: 'claude', label: 'Claude Code' },
    { id: 'codex', label: 'Codex' },
    { id: 'gemini', label: 'Gemini CLI' },
    { id: 'agy', label: 'Antigravity CLI' },
  ];
  const KIND: Record<InventoryItem['kind'], string> = {
    plugin: 'Plugin', extension: 'Extension', mcp_server: 'MCP server', skill: 'Skill', hook: 'Hook',
    instruction_file: 'Instruction file', subagent: 'Subagent', command: 'Command',
  };

  let profileId = $state('prf_default');
  let repoPath = $state('');
  let snapshots = $state<InventorySnapshot[]>([]);
  let pending = $state<string>();
  let expected = $state(0);
  let confirming = $state(false);
  let error = $state('');

  const repos = $derived([...new Set(Object.values($sessions)
    .map((s) => s.worktree?.path ?? s.repoRoot ?? s.cwd)
    .filter((p): p is string => Boolean(p)))].sort());
  const profiles = $derived(Object.values($profilesById));

  const arrived = $derived(pending
    ? Object.values($inventory).filter((e) => e.operationId === pending).map((e) => e.snapshot)
    : []);

  $effect(() => {
    if (!pending || arrived.length === 0) return;
    const byAgent = new Map(snapshots.map((s) => [s.agent, s]));
    for (const s of arrived) byAgent.set(s.agent, s);
    snapshots = [...byAgent.values()];
    if (arrived.length >= expected) pending = undefined;
  });

  const matrix = $derived.by(() => {
    const rows = new Map<string, InventoryItem>();
    for (const s of snapshots) {
      for (const item of s.items) {
        if (item.path && item.details?.visibleTo) rows.set(item.path.toLowerCase(), item);
      }
    }
    return [...rows.values()].sort((a, b) => a.kind.localeCompare(b.kind) || a.name.localeCompare(b.name));
  });

  async function load() {
    error = '';
    try {
      const result = await call<InventoryGetResult>('inventory.get', {
        profileId, ...(repoPath ? { repoPath } : {}),
      });
      // The daemon matches the canonical repo path; without one, keep user-files-only scans.
      snapshots = repoPath ? result.snapshots : result.snapshots.filter((s) => !s.repoPath);
    } catch {
      error = 'Could not load the stored inventory.';
    }
  }

  onMount(() => {
    if (repos.length) repoPath = repos[0];
    void load();
  });

  async function scan(includeHealthChecks: boolean) {
    error = '';
    confirming = false;
    try {
      const { operationId } = await call<{ operationId: string }>('inventory.scan', {
        profileId, ...(repoPath ? { repoPath } : {}), ...(includeHealthChecks ? { includeHealthChecks } : {}),
      });
      expected = AGENTS.length;
      pending = operationId;
    } catch (failure) {
      error = String(failure).includes('-32050')
        ? 'A scan is already running for this profile.'
        : 'Could not start the scan.';
    }
  }

  function checkServers(event: MouseEvent) {
    if (gestureAt(event) === undefined) return;
    void scan(true);
  }

  function snapshotOf(agent: AgentId) {
    return snapshots.find((s) => s.agent === agent);
  }

  function stateText(item: InventoryItem) {
    if (item.status) return item.status;
    if (item.enabled === true) return 'Enabled';
    if (item.enabled === false) return 'Disabled';
    return '—';
  }

  function cell(item: InventoryItem, agent: AgentId) {
    const value = (item.details?.visibleTo as Record<string, string> | undefined)?.[agent] ?? 'no';
    const note = (item.details?.visibleNote as Record<string, string> | undefined)?.[agent];
    return { value, note };
  }

  function described(item: InventoryItem) {
    const d = item.details ?? {};
    const parts: string[] = [];
    for (const key of ['description', 'command', 'url', 'transport', 'version']) {
      if (typeof d[key] === 'string') parts.push(d[key] as string);
    }
    if (Array.isArray(d.envNames)) parts.push(`env: ${(d.envNames as string[]).join(', ')}`);
    if (typeof d.count === 'number') parts.push(`${d.count} ${d.count === 1 ? 'hook' : 'hooks'}`);
    return parts.join(' · ');
  }
</script>

<section aria-labelledby="inventory-heading" class="page inventory">
  <header>
    <h1 id="inventory-heading">Inventory</h1>
    <p>What each agent loads, read through its own list commands and files. Read-only: change these in the agent itself.</p>
  </header>
  <div class="controls card">
    <label>Profile
      <select bind:value={profileId} onchange={load}>
        {#if !profiles.some((p) => p.profileId === 'prf_default')}<option value="prf_default">Default</option>{/if}
        {#each profiles as profile (profile.profileId)}<option value={profile.profileId}>{profile.name}</option>{/each}
      </select>
    </label>
    <label>Repository
      <select bind:value={repoPath} onchange={load}>
        <option value="">No repository (user files only)</option>
        {#each repos as repo (repo)}<option value={repo}>{repo}</option>{/each}
      </select>
    </label>
    <button type="button" class="primary" disabled={pending !== undefined} onclick={() => scan(false)}>Scan</button>
    <button type="button" class="quiet" disabled={pending !== undefined} onclick={() => confirming = true}>Check MCP servers…</button>
  </div>
  {#if confirming}
    <div class="notice" role="group" aria-label="Check MCP servers">
      <div class="notice-main"><p>{MCP_NOTICE}</p></div>
      <div class="notice-actions">
        <button type="button" class="quiet" onclick={() => confirming = false}>Cancel</button>
        <button type="button" class="primary" onclick={checkServers}>Start servers and check</button>
      </div>
    </div>
  {/if}
  {#if pending}<p role="status">Scanning…</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}

  {#if snapshots.length === 0 && !pending}
    <div class="card empty"><strong>No inventory yet</strong><p>Choose Scan to list the instructions, skills, commands and servers each agent loads here.</p></div>
  {/if}

  {#if matrix.length}
    <table class="matrix">
      <caption>Visible to</caption>
      <thead><tr><th scope="col">File</th>{#each AGENTS as agent (agent.id)}<th scope="col">{agent.label}</th>{/each}</tr></thead>
      <tbody>
        {#each matrix as item (item.path)}
          <tr>
            <th scope="row"><span title={item.path}>{item.name}</span> <small>{KIND[item.kind]}</small></th>
            {#each AGENTS as agent (agent.id)}
              {@const c = cell(item, agent.id)}
              <td class={c.value} title={c.note}>{c.value === 'conditional' ? 'Conditional' : c.value === 'yes' ? 'Yes' : 'No'}</td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  {#each AGENTS as agent (agent.id)}
    {@const snap = snapshotOf(agent.id)}
    {#if snap}
      <section aria-labelledby={`inventory-${agent.id}`} data-agent={agent.id}>
        <h2 id={`inventory-${agent.id}`}>{agent.label}</h2>
        <p class="meta">Scanned {new Date(snap.takenAt).toLocaleString()}{snap.repoPath ? ` · ${snap.repoPath}` : ''}</p>
        {#if snap.items.length}
          <table>
            <caption class="visually-hidden">{agent.label} inventory</caption>
            <thead><tr><th scope="col">Name</th><th scope="col">Kind</th><th scope="col">Scope</th><th scope="col">State</th><th scope="col">Details</th><th scope="col">Source</th></tr></thead>
            <tbody>
              {#each snap.items as item, index (`${item.origin}:${item.kind}:${item.name}:${index}`)}
                <tr>
                  <th scope="row">{item.name}</th>
                  <td>{KIND[item.kind]}</td>
                  <td>{item.scope}</td>
                  <td>{stateText(item)}</td>
                  <td>{described(item)}</td>
                  <td><code>{item.origin}</code></td>
                </tr>
              {/each}
            </tbody>
          </table>
        {:else}
          <p>Nothing found.</p>
        {/if}
        {#if snap.errors.length}
          <ul class="errors" aria-label={`${agent.label} scan problems`}>
            {#each snap.errors as problem, index (`${problem.origin}:${index}`)}
              <li><code>{problem.origin}</code>: {problem.message}</li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}
  {/each}
</section>

<style>
  .controls { display: flex; flex-wrap: wrap; gap: var(--sb-space-4); align-items: end; padding: var(--sb-space-3) var(--sb-space-4); }
  .controls label { min-width: 12rem; }
  .page > .notice { margin: 0; }
  .empty { display: grid; gap: var(--sb-space-1); text-align: center; padding: var(--sb-space-6, 2rem); }
  .empty p { margin: 0; color: var(--sb-muted); }
  code { word-break: break-all; }
  .meta { color: var(--sb-muted); margin: 0; }
  .matrix td.yes { font-weight: 600; }
  .matrix td.conditional { font-style: italic; }
  .errors { color: var(--sb-state-error); }
  .visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
</style>
