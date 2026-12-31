<script lang="ts">
  import { onMount } from 'svelte';
  import { defaultBindings } from '../commands/commands';
  import { keyboard, saveKeyboard } from '../commands/preferences';
  import type { ConfigResult } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { setConfig } from './config';
  import Presets from './Presets.svelte';
  import { ADVANCED, AGENT_NAMES, AGENT_ORDER, GROUP_TITLES, META, SECTIONS, metaFor, type Meta } from './fields';
  import { chooseScreenReader, chooseTheme, preference, screenReaderMode, type Theme } from '../../styles/theme';

  let { call = rpc }: { call?: typeof rpc } = $props();
  type Field = { key: string; path: string[]; value: unknown };
  type Group = { name: string; fields: Field[] };
  let groups = $state<Group[]>([]);
  let edits = $state<Record<string, string | boolean>>({});
  let path = $state('');
  let busy = $state(true);
  let error = $state('');
  let status = $state('');
  const pretty = (value: unknown) => typeof value === 'string' ? value : JSON.stringify(value);

  function load(config: Record<string, unknown>) {
    const fields = (scope: string[], value: Record<string, unknown>): Field[] =>
      Object.entries(value).flatMap(([name, entry]) => {
        const path = [...scope, name];
        return scope[0] === 'agents' && scope.length === 1 && entry && typeof entry === 'object' && !Array.isArray(entry)
          ? fields(path, entry as Record<string, unknown>)
          : [{ path, key: path.join('.'), value: entry }];
      });
    // Generic presets have their own editor (Presets.svelte, G-01).
    groups = Object.entries(config)
      .filter(([name, data]) => name !== 'generic' && data && typeof data === 'object' && !Array.isArray(data))
      .map(([name, data]) => ({ name, fields: fields([name], data as Record<string, unknown>) }));
    edits = Object.fromEntries(groups.flatMap((group) => group.fields.map(({ key, value }) =>
      [key, typeof value === 'boolean' ? value : pretty(value)])));
    setConfig(config);
  }

  const idOf = (key: string) => `cfg-${key.replaceAll('.', '-')}`;
  const original = (field: Field) => typeof field.value === 'boolean' ? field.value : pretty(field.value);
  const isChanged = (field: Field) => edits[field.key] !== original(field);
  const allFields = $derived(groups.flatMap((group) => group.fields));
  const dirty = $derived(allFields.filter(isChanged).length);
  const order = Object.keys(META);
  const ordered = (fields: Field[]) => [...fields].sort((a, b) => {
    const ia = order.indexOf(a.key), ib = order.indexOf(b.key);
    return (ia < 0 ? 1e6 : ia) - (ib < 0 ? 1e6 : ib);
  });
  const groupFields = (name: string) => ordered(groups.find((group) => group.name === name)?.fields ?? []);
  const sectionFields = (names: string[]) => names.flatMap(groupFields);
  const agentIds = $derived([...new Set([...AGENT_ORDER, ...groupFields('agents').map((field) => field.path[1])])]
    .filter((id) => groupFields('agents').some((field) => field.path[1] === id)));
  const agentRows = (id: string) => groupFields('agents').filter((field) => field.path[1] === id);
  const knownGroups = new Set([...SECTIONS.flatMap((section) => section.groups), ...ADVANCED.groups, 'agents']);
  const otherGroups = $derived(groups.filter((group) => !knownGroups.has(group.name)));
  const ACTION_TITLES: Record<string, string> = {
    waiting: 'Jump to the next waiting session', handoff: 'Hand off the current session', new: 'New session',
    inbox: 'Open the approval inbox', palette: 'Open the command palette', fleet: 'Show the fleet grid',
    next: 'Next session', previous: 'Previous session', stop: 'Stop the current session', seen: 'Mark as seen',
    timeline: 'Show the timeline', fullscreen: 'Full screen',
  };
  const actionTitle = (action: string) => ACTION_TITLES[action]
    ?? (/^session-(\d)$/.test(action) ? `Go to session ${action.slice(-1)}` : action.replaceAll('-', ' '));

  function discard() {
    edits = Object.fromEntries(allFields.map((field) => [field.key, original(field)]));
    error = '';
    status = '';
  }

  onMount(() => {
    void call<ConfigResult>('config.get').then((result) => {
      path = result.path ?? '';
      load(result.config);
    }).catch(() => { error = 'Could not load settings.'; }).finally(() => { busy = false; });
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    error = '';
    status = '';
    const patch: Record<string, unknown> = Object.create(null);
    for (const { key, value, path } of groups.flatMap((group) => group.fields)) {
      const edit = edits[key];
      if (edit === (typeof value === 'boolean' ? value : pretty(value))) continue;
      let parsed: unknown = edit;
      if (typeof value === 'number' && (typeof edit !== 'string' || !edit.trim() || !Number.isFinite(Number(edit)))) {
        error = `${metaFor(key, value).title} needs a number (${key}).`;
        return;
      }
      if (typeof value === 'number') parsed = Number(edit);
      if (typeof value === 'object' && typeof edit === 'string') {
        try { parsed = JSON.parse(edit); } catch {
          error = `${metaFor(key, value).title} needs valid JSON (${key}).`;
          return;
        }
      }
      let branch = patch;
      for (const name of path.slice(0, -1)) {
        branch = (branch[name] ??= Object.create(null)) as Record<string, unknown>;
      }
      branch[path.at(-1)!] = parsed;
    }
    if (!Object.keys(patch).length) return;
    busy = true;
    try {
      const result = await call<ConfigResult>('config.set', { patch });
      load(result.config);
      status = 'Saved. Daemon settings take effect after it restarts.';
    } catch (err) {
      error = typeof err === 'string' ? err : err instanceof Error ? err.message : 'The daemon rejected the settings.';
    } finally {
      busy = false;
    }
  }

  function rebind(action: string, chord: string) {
    const clean = chord.trim();
    if (clean && !/^(?:Ctrl\+(?:Shift\+)?(?:[A-Z0-9]|Tab)|F11)$/.test(clean)) {
      error = 'Use a Ctrl chord, Ctrl+Shift chord, or F11.';
      return;
    }
    const bindings = { ...$keyboard.bindings };
    if (clean) bindings[action] = clean;
    else delete bindings[action];
    const effective = { ...defaultBindings, ...bindings };
    if (new Set(Object.values(effective)).size !== Object.keys(effective).length) {
      error = 'That chord is already assigned.';
      return;
    }
    error = '';
    saveKeyboard($keyboard.globalJump, bindings);
  }
</script>

{#snippet control(field: Field, meta: Meta)}
  {@const id = idOf(field.key)}
  {#if meta.kind === 'bool'}
    <input {id} type="checkbox" class="switch" aria-describedby="{id}-d" checked={edits[field.key] === true}
      onchange={(event) => edits[field.key] = event.currentTarget.checked} />
  {:else if meta.kind === 'choice' && meta.choices?.length}
    <select {id} aria-describedby="{id}-d" value={String(edits[field.key])}
      onchange={(event) => edits[field.key] = event.currentTarget.value}>
      {#each meta.choices as [value, label] (value)}<option {value}>{label}</option>{/each}
      {#if !meta.choices.some(([value]) => value === String(edits[field.key]))}
        <option value={String(edits[field.key])}>{String(edits[field.key])}</option>
      {/if}
    </select>
  {:else if meta.kind === 'long' || meta.kind === 'json' || meta.kind === 'list'}
    <textarea {id} aria-describedby="{id}-d" rows={meta.kind === 'long' ? 4 : 2} class:mono={meta.kind !== 'long'}
      value={String(edits[field.key])} oninput={(event) => edits[field.key] = event.currentTarget.value}></textarea>
  {:else}
    <input {id} aria-describedby="{id}-d" class:short={meta.kind === 'number'} inputmode={meta.kind === 'number' ? 'decimal' : 'text'}
      value={String(edits[field.key])} oninput={(event) => edits[field.key] = event.currentTarget.value} />
    {#if meta.unit}<span class="unit">{meta.unit}</span>{/if}
  {/if}
{/snippet}

{#snippet row(field: Field, titleOverride?: string)}
  {@const meta = metaFor(field.key, field.value)}
  {@const id = idOf(field.key)}
  <div class="row" class:changed={isChanged(field)} class:wide={meta.wide || meta.kind === 'long'}>
    <div class="what">
      <label for={id}>{titleOverride ?? meta.title}</label>
      <p id="{id}-d" class="hint">{#if meta.hint}{meta.hint} {/if}<code>{field.key}</code></p>
    </div>
    <div class="ctl">{@render control(field, meta)}</div>
  </div>
{/snippet}

<section class="page settings" aria-labelledby="settings-heading">
  <header>
    <h1 id="settings-heading">Settings</h1>
    <p>Appearance changes apply at once. Everything else applies when you save; the background service picks it up after it restarts.</p>
  </header>

  <form id="settings-form" class="savebar" class:dirty={dirty > 0} onsubmit={save}>
    <div class="msg">
      {#if error}<p role="alert" class="bad">{error}</p>
      {:else if status && !dirty}<p role="status" class="good">{status}</p>
      {:else if dirty}<p>{dirty} unsaved {dirty === 1 ? 'change' : 'changes'}</p>
      {:else}<p class="muted">All changes saved</p>{/if}
    </div>
    {#if dirty}<button type="button" class="quiet" onclick={discard}>Discard</button>{/if}
    <button type="submit" class="primary" disabled={busy || !groups.length || !dirty}>Save settings</button>
  </form>

  <div class="card section">
    <h2>Appearance</h2>
    <div class="row">
      <div class="what"><label for="cfg-theme">Theme</label><p class="hint">Follow Windows switches with your system setting.</p></div>
      <div class="ctl">
        <select id="cfg-theme" value={$preference} onchange={(event) => chooseTheme(event.currentTarget.value as Theme)}>
          <option value="system">Follow Windows</option>
          <option value="light">Light</option><option value="dark">Dark</option><option value="contrast">High contrast</option>
        </select>
      </div>
    </div>
    <div class="row">
      <div class="what"><label for="cfg-sr">Screen reader mode in terminals</label><p class="hint">Makes terminal output readable by screen readers.</p></div>
      <div class="ctl"><input id="cfg-sr" type="checkbox" class="switch" checked={$screenReaderMode} onchange={(event) => chooseScreenReader(event.currentTarget.checked)} /></div>
    </div>
    {#if path}
      <div class="row wide">
        <div class="what"><span class="lbl">Settings file</span><p class="hint">Edit it by hand if you prefer; Switchbay reads it on restart.</p></div>
        <div class="ctl"><code class="path">{path}</code></div>
      </div>
    {/if}
  </div>

  {#each SECTIONS as section (section.id)}
    {@const fields = sectionFields(section.groups)}
    {#if fields.length}
      <div class="card section" id={section.id}>
        <h2>{section.title}</h2>
        <p class="blurb">{section.blurb}</p>
        {#each fields as field (field.key)}{@render row(field)}{/each}
      </div>
    {/if}
  {/each}

  {#if agentIds.length}
    <div class="card section" id="agents">
      <h2>Agents</h2>
      <p class="blurb">Which agents Switchbay offers, and where their programs are.</p>
      {#each agentIds as id (id)}
        {@const rows = agentRows(id)}
        {@const enabled = rows.find((field) => field.path[2] === 'enabled')}
        <div class="agent">
          <div class="agent-head">
            <strong>{AGENT_NAMES[id] ?? id}</strong>
            {#if enabled}
              {@const eid = idOf(enabled.key)}
              <label class="check" for={eid}>Use {AGENT_NAMES[id] ?? id}
                <input id={eid} type="checkbox" class="switch" checked={edits[enabled.key] === true}
                  onchange={(event) => edits[enabled.key] = event.currentTarget.checked} />
              </label>
            {/if}
          </div>
          <details>
            <summary>Options for {AGENT_NAMES[id] ?? id}</summary>
            {#each rows.filter((field) => field.path[2] !== 'enabled') as field (field.key)}{@render row(field)}{/each}
          </details>
        </div>
      {/each}
    </div>
  {/if}

  <div class="card section" id="keyboard">
    <h2>Keyboard</h2>
    <p class="blurb">Ctrl, Ctrl+Shift or F11 shortcuts. Leave a box empty to go back to the default.</p>
    <div class="row">
      <div class="what"><label for="cfg-gj">Global shortcut for “Jump to next waiting”</label><p class="hint">Also works when Switchbay is in the background.</p></div>
      <div class="ctl"><input id="cfg-gj" type="checkbox" class="switch" checked={$keyboard.globalJump}
        onchange={(event) => saveKeyboard(event.currentTarget.checked, $keyboard.bindings)} /></div>
    </div>
    <details>
      <summary>All shortcuts</summary>
      {#each Object.entries(defaultBindings) as [action, chord] (action)}
        <div class="row">
          <div class="what"><label for="kb-{action}">{actionTitle(action)}</label></div>
          <div class="ctl"><input id="kb-{action}" class="short mono" value={$keyboard.bindings[action] ?? chord}
            onchange={(event) => rebind(action, event.currentTarget.value)} /></div>
        </div>
      {/each}
    </details>
  </div>

  <div class="card section"><Presets {call} /></div>

  <details class="card section advanced">
    <summary><span class="adv-title">{ADVANCED.title}</span><span class="blurb">{ADVANCED.blurb}</span></summary>
    {#each [...ADVANCED.groups.map((name) => ({ name, title: GROUP_TITLES[name] ?? name })), ...otherGroups.map((group) => ({ name: group.name, title: group.name.replace(/^./, (c) => c.toUpperCase()) }))] as group (group.name)}
      {@const fields = groupFields(group.name)}
      {#if fields.length}
        <h3>{group.title}</h3>
        {#each fields as field (field.key)}{@render row(field)}{/each}
      {/if}
    {/each}
  </details>
</section>

<style>
  .savebar {
    position: sticky; top: calc(var(--sb-space-5) * -1); z-index: 3; display: flex; align-items: center; gap: var(--sb-space-3);
    margin-block-start: calc(var(--sb-space-2) * -1); padding: var(--sb-space-2) var(--sb-space-4);
    background: color-mix(in srgb, var(--sb-bg) 92%, transparent); backdrop-filter: blur(6px);
    border: 1px solid var(--sb-border); border-radius: var(--sb-radius-lg);
  }
  .savebar.dirty { border-color: color-mix(in srgb, var(--sb-accent) 55%, var(--sb-border)); box-shadow: 0 0 0 1px var(--sb-gold-soft); }
  .msg { flex: 1; min-width: 0; }
  .msg p { margin: 0; font-size: var(--sb-text-sm); }
  .bad { color: var(--sb-state-error); }
  .good { color: var(--sb-state-done); }
  .section h2 { margin: 0; font-size: var(--sb-text-lg, 1.15rem); }
  .blurb { margin: 2px 0 var(--sb-space-3); color: var(--sb-muted); font-size: var(--sb-text-sm); }
  .section > h2 + .row { margin-top: var(--sb-space-3); }
  .row {
    display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 22rem); gap: var(--sb-space-2) var(--sb-space-6, 2rem); align-items: center;
    padding: var(--sb-space-3) 0; border-top: 1px solid var(--sb-border);
  }
  .row:first-of-type { border-top: 0; }
  .row.changed { box-shadow: inset 3px 0 0 var(--sb-accent); padding-inline-start: var(--sb-space-3); }
  .row.wide { grid-template-columns: minmax(0, 1fr); }
  .what { display: grid; gap: 2px; min-width: 0; }
  .what label, .lbl { color: var(--sb-fg); font-size: var(--sb-text); font-weight: 600; }
  .hint { margin: 0; color: var(--sb-muted); font-size: var(--sb-text-xs); overflow-wrap: anywhere; }
  .hint code { display: block; margin-top: 1px; }
  .hint code, .path { font-family: var(--sb-mono); font-size: var(--sb-text-xs); color: var(--sb-muted); opacity: .75; }
  .ctl { display: flex; align-items: center; gap: var(--sb-space-2); justify-content: flex-end; min-width: 0; }
  .row.wide .ctl { justify-content: stretch; }
  .ctl > input:not(.switch), .ctl > select, .ctl > textarea { flex: 1; min-width: 0; width: 100%; max-width: none; }
  .ctl > input.short { flex: 0 1 9rem; }
  .ctl .unit { color: var(--sb-muted); font-size: var(--sb-text-sm); white-space: nowrap; }
  textarea.mono, input.mono { font-family: var(--sb-mono); font-size: var(--sb-text-sm); }
  .agent { padding: var(--sb-space-3) 0; border-top: 1px solid var(--sb-border); }
  .agent-head { display: flex; align-items: center; justify-content: space-between; gap: var(--sb-space-3); }
  .agent-head label.check { flex-direction: row-reverse; gap: var(--sb-space-3); font-size: var(--sb-text-sm); color: var(--sb-muted); }
  details { margin-block: var(--sb-space-2) 0; padding: 0; background: transparent; border: 0; }
  summary { cursor: pointer; padding-block: var(--sb-space-1); color: var(--sb-fg); font-weight: 600; font-size: var(--sb-text-sm); }
  .agent details { margin-block-start: var(--sb-space-1); }
  .advanced { padding: var(--sb-space-4) var(--sb-space-5); background: var(--sb-surface); border: 1px solid var(--sb-border); }
  .advanced > summary { display: grid; gap: 2px; font-size: var(--sb-text-lg, 1.15rem); }
  .advanced > summary .blurb { margin: 0; font-weight: 400; }
  .advanced h3 { margin: var(--sb-space-5) 0 var(--sb-space-1); font-size: var(--sb-text-xs); letter-spacing: .08em; text-transform: uppercase; color: var(--sb-muted); }
</style>
