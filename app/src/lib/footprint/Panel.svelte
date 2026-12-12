<script lang="ts">
  // Zero-footprint self-check (11 §6, FR-1001..1004): baseline, check now, results.
  import { onMount } from 'svelte';
  import type { Writable } from 'svelte/store';
  import type { FootprintListResult, FootprintResult } from '../protocol/generated';
  import type { FootprintOperation } from '../stores';
  import { profilesById } from '../profiles/state';
  import { rpc } from '../rpc';

  let { footprint, call = rpc }: {
    footprint: Writable<Record<string, FootprintOperation>>;
    call?: typeof rpc;
  } = $props();

  let profileId = $state('prf_default');
  let history = $state<FootprintResult[]>([]);
  let pending = $state<string>();
  let error = $state('');

  const results = $derived.by(() => {
    const byId = new Map(history.map((r) => [r.checkId, r]));
    for (const op of Object.values($footprint)) if (op.result) byId.set(op.result.checkId, op.result);
    return [...byId.values()].sort((a, b) => b.at - a.at).slice(0, 20);
  });
  const profiles = $derived(Object.values($profilesById));
  const done = $derived(pending !== undefined && $footprint[pending] !== undefined);

  $effect(() => {
    if (done) pending = undefined;
  });

  onMount(() => {
    call<FootprintListResult>('footprint.list', { limit: 20 })
      .then((list) => { history = list.results; })
      .catch(() => { error = 'Could not load earlier footprint checks.'; });
  });

  async function start(method: 'footprint.baseline' | 'footprint.check') {
    error = '';
    try {
      const { operationId } = await call<{ operationId: string }>(method, { profileId });
      pending = operationId;
    } catch (failure) {
      error = String(failure).includes('-32050')
        ? 'A footprint check is already running for this profile.'
        : 'Could not start the footprint check.';
    }
  }

  function name(id: string) {
    return $profilesById[id]?.name ?? (id === 'prf_default' ? 'Default' : id);
  }

  function file(path: string) {
    return path.split(/[\\/]/).at(-1) ?? path;
  }
</script>

<section aria-labelledby="footprint-heading">
  <h2 id="footprint-heading">Zero-footprint check</h2>
  <p>Switchbay hashes the agents' own settings files, then checks later that it never changed them.
    Only hashes are stored; credential files and transcripts are never opened.</p>
  <label>Profile
    <select bind:value={profileId}>
      {#if !profiles.some((p) => p.profileId === 'prf_default')}<option value="prf_default">Default</option>{/if}
      {#each profiles as profile (profile.profileId)}<option value={profile.profileId}>{profile.name}</option>{/each}
    </select>
  </label>
  <button type="button" disabled={pending !== undefined} onclick={() => start('footprint.baseline')}>Take baseline</button>
  <button type="button" disabled={pending !== undefined} onclick={() => start('footprint.check')}>Check now</button>
  {#if pending}<p role="status">Checking…</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}

  {#if results.length === 0}
    <p>No checks yet.</p>
  {:else}
    <ul class="results">
      {#each results as result (result.checkId)}
        {@const own = result.changes.filter((c) => c.attribution === 'switchbay')}
        {@const others = result.changes.filter((c) => c.attribution === 'agent_or_user')}
        <li class:fail={result.verdict === 'fail'}>
          <strong>
            {#if result.verdict === 'pass'}Footprint ok
            {:else if result.verdict === 'fail'}Switchbay changed agent settings
            {:else}No baseline yet: take one first{/if}
          </strong>
          · {name(result.profileId)} · {new Date(result.at).toLocaleString()}
          {#if result.verdict !== 'no_baseline'} · {result.filesChecked} files checked{/if}
          {#if own.length}
            <ul>
              {#each own as change (change.path)}
                <li>
                  <span title={change.path}>{file(change.path)}</span> ({change.change})
                  {#each change.fingerprints ?? [] as hit (hit.line)}
                    <div>line {hit.line}: <code>{hit.text}</code></div>
                  {/each}
                </li>
              {/each}
            </ul>
          {/if}
          {#if others.length}
            <details>
              <summary>{others.length} {others.length === 1 ? 'file' : 'files'} changed by the agents or you</summary>
              <ul>
                {#each others as change (change.path)}
                  <li><span title={change.path}>{change.path}</span> ({change.change})</li>
                {/each}
              </ul>
            </details>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  label { display: block; margin-block: .35rem; }
  .results { list-style: none; padding: 0; }
  .results > li { border-bottom: 1px solid var(--sb-muted, GrayText); padding-block: .4rem; }
  .fail strong { color: var(--sb-state-error); }
  code { white-space: pre-wrap; word-break: break-all; }
</style>
