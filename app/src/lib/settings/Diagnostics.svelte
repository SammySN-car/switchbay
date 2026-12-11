<script lang="ts">
  import { onMount } from 'svelte';
  import { writable, type Readable } from 'svelte/store';
  import spec from '../../../../docs/16-runtime-self-checks.md?raw';
  import type { AgentInfo, AgentsListResult, DaemonInfoResult, DiagCollectResult, SelfCheckStatus, SessionSummary } from '../protocol/generated';
  import { rpc } from '../rpc';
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

<section aria-labelledby="diagnostics-heading">
  <h1 id="diagnostics-heading">About / Diagnostics</h1>
  <p>Switchbay {pkg.version}{info ? ` · daemon ${info.daemonVersion} · protocol ${info.protocolVersion}` : ''}</p>
  {#if info}
    <p>Console host: {info.consoleHost ?? 'Unknown'}</p>
    <p>Daemon PID {info.pid}{info.pipe ? ` · ${info.pipe}` : ''}</p>
    {#if info.startedAt}<p>Started {new Date(info.startedAt).toLocaleString()}</p>{/if}
    {#if info.logDir}<p>Log folder: {info.logDir}</p>{/if}
  {/if}
  {#if loadError}<p>Some daemon details are unavailable.</p>{/if}
  <label><input type="checkbox" bind:checked={includeLogs} /> Include recent redacted logs</label>
  <label><input type="checkbox" bind:checked={includeConfig} /> Include redacted configuration</label>
  <button type="button" disabled={busy} onclick={collect}>Collect diagnostics</button>
  {#if status}<p role="status">{status}</p>{/if}
  {#if details}<label>Diagnostic bundle <textarea readonly value={details}></textarea></label>{/if}
  <h2>Detected agents</h2>
  <ul>
    {#each agents as agent (`${agent.agent}:${agent.presetId ?? ''}`)}
      <li>
        {agent.displayName} {agent.version ?? ''} · {agent.supported.replaceAll('_', ' ')}
        {#if agent.source} · {agent.source}{/if}
        {#each Object.entries(agent.capabilityText) as [key, text] (key)}
          <p>{text}</p>
        {/each}
      </li>
    {/each}
  </ul>
  <table>
    <caption>Runtime self-checks</caption>
    <thead><tr><th scope="col">Check</th><th scope="col">Result</th><th scope="col">Capability text</th></tr></thead>
    <tbody>
      {#each checks as check (check.id)}
        {@const result = outcome(check.id)}
        <tr id={check.id}>
          <th scope="row"><a href={`#${check.id}`}>{check.id}</a> {check.description}</th>
          <td>{result === 'pass' ? 'Pass' : result === 'fallback' ? 'Fallback' : 'Pending check'}</td>
          <td>{check.text === '(none)' ? '—' : check.text}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</section>
<style>
  label { display: block; margin-block: .35rem; }
  table { width: 100%; border-collapse: collapse; }
  th, td { padding: .4rem; text-align: start; vertical-align: top; border-bottom: 1px solid var(--sb-muted, GrayText); }
  textarea { display: block; width: 100%; min-height: 10rem; }
</style>
