<script lang="ts">
  // Generic presets editor (FR-112, 05 §5, G-01): any command line in a pane, status from
  // OSC 7501 / OSC 9 / OSC 777 and labelled heuristics only. Saved with `config.set`.
  import { onMount } from 'svelte';
  import type { AgentInfo, AgentsListResult, ConfigResult } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { BUILTIN, blank, lines, normalise, parseEnv, problem, type Preset } from './presets';

  let { call = rpc }: { call?: typeof rpc } = $props();

  type Draft = { id: string; display_name: string; command: string; args: string; resume_args: string;
    initial_prompt_args: string; env: string; prompt_patterns: string; enabled: boolean };

  let presets = $state<Preset[]>([]);
  let detected = $state<Record<string, AgentInfo>>({});
  let loaded = $state(false);
  let busy = $state(false);
  let error = $state('');
  let status = $state('');
  let template = $state('');
  let editing = $state<{ index: number | null; draft: Draft }>();
  let deleting = $state<number>();

  const offered = $derived(BUILTIN.filter((b) => !presets.some((p) => p.id.toLowerCase() === b.id)));
  const restart = 'New and changed presets are used after the daemon restarts.';

  function remember(agents: AgentInfo[] | undefined) {
    detected = Object.fromEntries((agents ?? []).filter((a) => a.agent === 'generic' && a.presetId)
      .map((a) => [a.presetId!, a]));
  }

  function message(err: unknown) {
    return typeof err === 'string' ? err : err instanceof Error ? err.message : 'The daemon rejected the presets.';
  }

  onMount(() => {
    void Promise.all([call<ConfigResult>('config.get'), call<AgentsListResult>('agents.list')])
      .then(([result, list]) => {
        const generic = result.config.generic as { presets?: unknown[] } | undefined;
        presets = (generic?.presets ?? []).map(normalise);
        remember(list.agents);
        loaded = true;
      })
      .catch(() => { error = 'Could not load the presets.'; });
  });

  async function refresh() {
    error = '';
    busy = true;
    try {
      remember((await call<AgentsListResult>('agents.refresh')).agents);
    } catch {
      error = 'Could not check the executables.';
    } finally {
      busy = false;
    }
  }

  async function save(next: Preset[]): Promise<boolean> {
    error = '';
    status = '';
    busy = true;
    try {
      const result = await call<ConfigResult>('config.set', { patch: { generic: { presets: next } } });
      const generic = result.config.generic as { presets?: unknown[] } | undefined;
      presets = (generic?.presets ?? next).map(normalise);
      status = `Saved. ${restart}`;
      return true;
    } catch (err) {
      error = message(err);
      return false;
    } finally {
      busy = false;
    }
  }

  function toDraft(p: Preset): Draft {
    return { ...p, args: p.args.join('\n'), resume_args: p.resume_args.join('\n'),
      initial_prompt_args: p.initial_prompt_args.join('\n'),
      env: Object.entries(p.env).map(([k, v]) => `${k}=${v}`).join('\n'),
      prompt_patterns: p.prompt_patterns.join('\n') };
  }

  function add() {
    const builtin = BUILTIN.find((b) => b.id === template);
    error = '';
    editing = { index: null, draft: toDraft(builtin ? blank(builtin.id, builtin.display_name) : blank()) };
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!editing) return;
    const { index, draft } = editing;
    const parsed = parseEnv(draft.env);
    if ('bad' in parsed) {
      error = `Environment: write ${parsed.bad} as NAME=value.`;
      return;
    }
    const id = draft.id.trim();
    const preset: Preset = {
      id, display_name: draft.display_name.trim() || id, command: draft.command.trim(),
      args: lines(draft.args), resume_args: lines(draft.resume_args),
      initial_prompt_args: lines(draft.initial_prompt_args), env: parsed.env,
      // Patterns keep inner spaces; only blank lines are dropped.
      prompt_patterns: draft.prompt_patterns.split(/\r?\n/u).filter((line) => line.trim()),
      enabled: draft.enabled,
    };
    const others = presets.filter((_, i) => i !== index);
    const bad = problem(preset, others);
    if (bad) {
      error = bad;
      return;
    }
    const next = index === null ? [...presets, preset] : presets.map((p, i) => i === index ? preset : p);
    if (await save(next)) editing = undefined;
  }

  function toggle(index: number, enabled: boolean) {
    void save(presets.map((p, i) => i === index ? { ...p, enabled } : p));
  }

  async function remove(index: number) {
    if (await save(presets.filter((_, i) => i !== index))) deleting = undefined;
  }

  function executable(preset: Preset): string {
    if (!preset.enabled) return 'Disabled';
    const agent = detected[preset.id];
    if (!agent) return 'Not checked yet';
    const text = agent.capabilityText ?? {};
    const detail = [text.detection, text.versionError].filter(Boolean).join(' · ');
    if (agent.supported === 'not_installed') return detail || 'Not found';
    if (agent.supported === 'degraded') return detail || 'Installed, --version fails';
    return detail || (agent.version ? `Found ${agent.version}` : 'Found');
  }

  function features(preset: Preset) {
    const out = [];
    if (preset.resume_args.length) out.push('Resume');
    if (preset.initial_prompt_args.length) out.push('Handoff prompt');
    if (preset.prompt_patterns.length) out.push(`${preset.prompt_patterns.length} prompt ${preset.prompt_patterns.length === 1 ? 'pattern' : 'patterns'}`);
    return out.join(', ') || '—';
  }
</script>

<section aria-labelledby="presets-heading" class="presets">
  <h2 id="presets-heading">Generic presets</h2>
  <p class="intro">Run any command line in a pane. Status comes from terminal signals and labelled heuristics only: no approvals and no quota.</p>
  <details class="more">
    <summary>How status is detected</summary>
    <p>Status comes from OSC 7501, OSC 9/777 and labelled heuristics only. Prompt patterns are regular expressions matched against the bottom six screen rows after 3 seconds of quiet. {restart}</p>
  </details>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if status}<p role="status">{status}</p>{/if}
  {#if loaded}
    {#if presets.length}
      <table>
        <caption class="visually-hidden">Generic presets</caption>
        <thead><tr><th scope="col">Name</th><th scope="col">Command</th><th scope="col">Executable</th>
          <th scope="col">Features</th><th scope="col">Enabled</th><th scope="col">Actions</th></tr></thead>
        <tbody>
          {#each presets as preset, index (preset.id)}
            <tr>
              <th scope="row">{preset.display_name || preset.id}</th>
              <td><code>{preset.command}</code></td>
              <td>{executable(preset)}</td>
              <td>{features(preset)}</td>
              <td><input type="checkbox" checked={preset.enabled} disabled={busy}
                aria-label={`Enable ${preset.display_name || preset.id}`}
                onchange={(event) => toggle(index, event.currentTarget.checked)} /></td>
              <td>
                <button type="button" disabled={busy} aria-label={`Edit ${preset.display_name || preset.id}`}
                  onclick={() => { error = ''; editing = { index, draft: toDraft(preset) }; }}>Edit</button>
                <button type="button" disabled={busy} aria-label={`Delete ${preset.display_name || preset.id}`}
                  onclick={() => deleting = index}>Delete</button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p>No presets yet.</p>
    {/if}
    {#if deleting !== undefined && presets[deleting]}
      <div role="group" aria-label="Confirm delete">
        <p>Delete the preset {presets[deleting].display_name || presets[deleting].id}? Sessions already started keep running.</p>
        <button type="button" disabled={busy} onclick={() => remove(deleting!)}>Delete preset</button>
        <button type="button" onclick={() => deleting = undefined}>Keep</button>
      </div>
    {/if}
    <div class="controls">
      <label>Start from
        <select bind:value={template}>
          <option value="">Empty preset</option>
          {#each offered as builtin (builtin.id)}<option value={builtin.id}>{builtin.display_name}</option>{/each}
        </select>
      </label>
      <button type="button" class="primary" disabled={busy} onclick={add}>Add preset</button>
      <button type="button" class="quiet" disabled={busy} onclick={refresh}>Check executables</button>
    </div>
  {/if}

  {#if editing}
    <form aria-label={editing.index === null ? 'New preset' : 'Edit preset'} onsubmit={submit}>
      <label>ID <input bind:value={editing.draft.id} required autocomplete="off" /></label>
      <label>Display name <input bind:value={editing.draft.display_name} autocomplete="off" /></label>
      <label>Command <input bind:value={editing.draft.command} required autocomplete="off" /></label>
      <label>Arguments (one per line) <textarea bind:value={editing.draft.args} rows="2"></textarea></label>
      <label>Resume arguments (one per line) <textarea bind:value={editing.draft.resume_args} rows="2"></textarea></label>
      <label>Initial prompt arguments (one per line) <textarea bind:value={editing.draft.initial_prompt_args} rows="2"></textarea></label>
      <label>Environment (NAME=value per line) <textarea bind:value={editing.draft.env} rows="2"></textarea></label>
      <label>Prompt patterns (one regex per line) <textarea bind:value={editing.draft.prompt_patterns} rows="2"></textarea></label>
      <label class="inline"><input type="checkbox" bind:checked={editing.draft.enabled} /> Enabled</label>
      <p class="hint">Resume arguments may use {'{agentSessionId}'}; initial prompt arguments must use {'{prompt}'}.
        Switchbay adds no flags of its own.</p>
      <button type="submit" disabled={busy}>Save preset</button>
      <button type="button" onclick={() => { editing = undefined; error = ''; }}>Cancel</button>
    </form>
  {/if}
</section>

<style>
  h2 { margin: 0; font-size: var(--sb-text-lg, 1.15rem); }
  .intro, .more p { margin: 2px 0 var(--sb-space-2); color: var(--sb-muted); font-size: var(--sb-text-sm); }
  .more { margin: 0 0 var(--sb-space-3); } .more summary { font-weight: 500; font-size: var(--sb-text-xs); color: var(--sb-muted); cursor: pointer; }
  table { margin-block: var(--sb-space-3); }
  code { word-break: break-all; }
  .controls { display: flex; flex-wrap: wrap; gap: .75rem; align-items: end; }
  form { display: grid; gap: var(--sb-space-3); max-width: 40rem; margin-block: var(--sb-space-4); padding: var(--sb-space-4); background: var(--sb-surface-2); border: 1px solid var(--sb-border); border-radius: var(--sb-radius); }
  form label { display: grid; gap: .2rem; }
  form label.inline { display: flex; align-items: center; gap: .4rem; }
  .visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
</style>
