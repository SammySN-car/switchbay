<script lang="ts">
  import { onMount } from 'svelte';
  import { writable, type Readable } from 'svelte/store';
  import spec from '../../../../docs/16-runtime-self-checks.md?raw';
  import type { AgentInfo, AgentsListResult, DaemonInfoResult, DiagCollectResult, SelfCheckStatus, SessionSummary } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { updateNote } from './config';
  const supportText = { yes: 'Supported', degraded: 'Limited support', no: 'Unavailable', not_installed: 'Not installed' };
  import pkg from '../../../package.json';

  type Info = DaemonInfoResult & { consoleHost?: string; pipe?: string; checks?: Record<string, SelfCheckStatus> };
  let { call = rpc, copy = (text) => navigator.clipboard.writeText(text), sessions = writable({}) }: {
    call?: typeof rpc; copy?: (text: string) => Promise<void>; sessions?: Readable<Record<string, SessionSummary>>;
  } = $props();
  const plain = (text: string) => text.replace(/\\\|/g, '|').replace(/`/g, '').replace(/\[([^\]]+)\]\([^)]*\)/g, '$1');
  const checks = spec.split(/\r?\n/).filter((line) => /^\| SC-[A-Z]\d+ \|/.test(line)).map((line) => {
    const cells = line.split(/(?<!\\)\|/).slice(1, -1).map((cell) => plain(cell.trim()));
    return { id: cells[0], description: cells[1], text: cells[5] };
  });
  const area = { claude: 'C', codex: 'X', gemini: 'G', agy: 'A', generic: 'P' };
  let info = $state<Info>();
  let agents = $state<AgentInfo[]>([]);
  let includeLogs = $state(false);
  let includeConfig = $state(false);
  let busy = $state(false);
  let status = $state('');
  let details = $state('');
  let loadError = $state(false);
  onMount(() => {
    void call<Info>('daemon.info').then((value) => { info = value; }).catch(() => { loadError = true; });
    void call<AgentsListResult>('agents.list').then(({ agents: list }) => { agents = list; }).catch(() => { loadError = true; });
  });

  function outcome(id: string): SelfCheckStatus {
    const match = Object.values($sessions).filter((session) => area[session.agent] === id[3] &&
      session.capabilities.selfChecks[id] !== undefined).sort((a, b) => b.lastActivityAt - a.lastActivityAt)[0];
    return match?.capabilities.selfChecks[id] ?? info?.checks?.[id] ?? 'pending_check';
  }

  async function collect() {
    if (busy) return;
    busy = true;
    status = '';
    details = '';
    try {
      const { text } = await call<DiagCollectResult>('diag.collect', { includeLogs, includeConfig });
      try { await copy(text); status = 'Diagnostics copied to the clipboard.'; }
      catch { details = text; status = 'Diagnostics are ready to copy below.'; }
    } catch {
      status = 'Could not collect diagnostics.';
    } finally {
      busy = false;
    }
  }
</script>

<section class="page" aria-labelledby="diagnostics-heading">
  <header>
    <h1 id="diagnostics-heading">About / Diagnostics</h1>
    <p>Switchbay {pkg.version}{info ? ` · daemon ${info.daemonVersion} · protocol ${info.protocolVersion}` : ''}</p>
  </header>

  <div class="card">
    <h2>This computer</h2>
    {#if info}
      <dl class="facts">
        <dt>Console host</dt><dd>{info.consoleHost ?? 'Unknown'}</dd>
        <dt>Background service</dt><dd>Process {info.pid}{#if info.startedAt} · started {new Date(info.startedAt).toLocaleString()}{/if}</dd>
        {#if info.logDir}<dt>Logs</dt><dd><code>{info.logDir}</code></dd>{/if}
        {#if info.pipe}<dt>Pipe</dt><dd><code>{info.pipe}</code></dd>{/if}
        {#if $updateNote}<dt>Updates</dt><dd>{$updateNote}</dd>{/if}
      </dl>
    {:else if loadError}
      <p class="muted">Some daemon details are unavailable.</p>
    {/if}
  </div>

  <div class="card support">
    <h2>Support bundle</h2>
    <p class="muted">Copies a redacted summary to the clipboard so you can paste it into an issue. Secrets are removed first.</p>
    <label class="check"><input type="checkbox" class="switch" bind:checked={includeLogs} /> Include recent redacted logs</label>
    <label class="check"><input type="checkbox" class="switch" bind:checked={includeConfig} /> Include redacted configuration</label>
    <div class="row"><button type="button" class="primary" disabled={busy} onclick={collect}>Collect diagnostics</button></div>
    {#if status}<p role="status">{status}</p>{/if}
    {#if details}<label>Diagnostic bundle <textarea readonly value={details}></textarea></label>{/if}
  </div>

  <div>
    <h2>Detected agents</h2>
    <ul class="agents">
      {#each agents as agent (`${agent.agent}:${agent.presetId ?? ''}`)}
        <li class="card">
          <div class="agent-head">
            <strong>{agent.displayName}</strong>
            <span class="muted">{agent.version ?? ''}</span>
            <span class="pill" class:pass={agent.supported === 'yes'} class:fallback={agent.supported === 'degraded'}>{supportText[agent.supported]}</span>
            {#if agent.source}<span class="muted src">{agent.source}</span>{/if}
          </div>
          {#each Object.entries(agent.capabilityText) as [key, text] (key)}
            <p>{text}</p>
          {/each}
        </li>
      {/each}
    </ul>
  </div>

  <div>
    <h2>Runtime self-checks</h2>
    <table>
      <caption class="visually-hidden">Runtime self-checks</caption>
      <thead><tr><th scope="col">Result</th><th scope="col">Check</th><th scope="col">What it means</th></tr></thead>
      <tbody>
        {#each checks as check (check.id)}
          {@const result = outcome(check.id)}
          <tr id={check.id}>
            <td><span class="pill" class:pass={result === 'pass'} class:fallback={result === 'fallback'}>{result === 'pass' ? 'Pass' : result === 'fallback' ? 'Fallback' : 'Not run yet'}</span></td>
            <th scope="row"><span class="what">{check.description}</span> <a class="id" href={`#${check.id}`}>{check.id}</a></th>
            <td class="muted">{check.text === '(none)' ? '—' : check.text}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</section>

<style>
  h2 { font-size: var(--sb-text); margin: 0 0 var(--sb-space-3); }
  .support { display: grid; gap: var(--sb-space-3); }
  .support h2, .support p { margin: 0; }
  .row { display: flex; gap: var(--sb-space-3); }
  .agents { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(22rem, 1fr)); gap: var(--sb-space-3); }
  .agents li { display: grid; gap: var(--sb-space-2); align-content: start; font-size: var(--sb-text-sm); padding: var(--sb-space-3) var(--sb-space-4); }
  .agents p { margin: 0; color: var(--sb-muted); }
  .agent-head { display: flex; align-items: center; gap: var(--sb-space-2); flex-wrap: wrap; font-size: var(--sb-text); }
  .src { margin-inline-start: auto; font-size: var(--sb-text-xs); }
  td, th { font-size: var(--sb-text-sm); }
  th[scope="row"] { text-transform: none; letter-spacing: 0; font-size: var(--sb-text-sm); color: var(--sb-fg); font-weight: 600; }
  .id { font-family: var(--sb-mono); font-size: var(--sb-text-xs); font-weight: 400; color: var(--sb-muted); margin-inline-start: .4rem; }
  textarea { display: block; width: 100%; min-height: 10rem; font-family: var(--sb-mono); font-size: var(--sb-text-xs); }
</style>
