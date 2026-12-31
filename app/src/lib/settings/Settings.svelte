<script lang="ts">
  import { onMount } from 'svelte';
  import { defaultBindings } from '../commands/commands';
  import { keyboard, saveKeyboard } from '../commands/preferences';
  import type { ConfigResult } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { setConfig } from './config';
  import Presets from './Presets.svelte';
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
        error = `${key} needs a number.`;
        return;
      }
      if (typeof value === 'number') parsed = Number(edit);
      if (typeof value === 'object' && typeof edit === 'string') {
        try { parsed = JSON.parse(edit); } catch {
          error = `${key} needs valid JSON.`;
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

<section aria-labelledby="settings-heading">
  <h1 id="settings-heading">Settings</h1>
  <label>Appearance
    <select value={$preference} onchange={(event) => chooseTheme(event.currentTarget.value as Theme)}>
      <option value="system">Follow Windows</option>
      <option value="light">Light</option><option value="dark">Dark</option><option value="contrast">High contrast</option>
    </select>
  </label>
  <label><input type="checkbox" checked={$screenReaderMode} onchange={(event) => chooseScreenReader(event.currentTarget.checked)} /> Screen reader mode in terminals</label>
  {#if path}<p>{path}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if status}<p role="status">{status}</p>{/if}
  <form onsubmit={save}>
    {#each groups as group (group.name)}
      <details open={group.name === 'terminal'}>
        <summary>{group.name.replace(/^./, (letter) => letter.toUpperCase())}</summary>
        {#each group.fields as field (field.key)}
          <label>{field.key}
            {#if typeof field.value === 'boolean'}
              <input type="checkbox" checked={edits[field.key] === true}
                onchange={(event) => edits[field.key] = event.currentTarget.checked} />
            {:else if typeof field.value === 'object'}
              <textarea value={String(edits[field.key])}
                oninput={(event) => edits[field.key] = event.currentTarget.value}></textarea>
            {:else}
              <input inputmode={typeof field.value === 'number' ? 'decimal' : 'text'} value={String(edits[field.key])}
                oninput={(event) => edits[field.key] = event.currentTarget.value} />
            {/if}
          </label>
        {/each}
      </details>
    {/each}
    <button type="submit" disabled={busy || !groups.length}>Save settings</button>
  </form>
  <Presets {call} />
  <details>
    <summary>Keyboard</summary>
    <label><input type="checkbox" checked={$keyboard.globalJump}
      onchange={(event) => saveKeyboard(event.currentTarget.checked, $keyboard.bindings)} /> Global shortcut for Jump to next waiting</label>
    {#each Object.entries(defaultBindings) as [action, chord] (action)}
      <label>{action.replaceAll('-', ' ')}
        <input value={$keyboard.bindings[action] ?? chord} onchange={(event) => rebind(action, event.currentTarget.value)} />
      </label>
    {/each}
  </details>
</section>
<style>
  label { display: flex; justify-content: space-between; align-items: start; gap: var(--sb-space-4); padding-block: var(--sb-space-1); overflow-wrap: anywhere; color: var(--sb-fg); }
  input, textarea { max-width: 55%; }
  details { margin-block: var(--sb-space-2); padding: var(--sb-space-2) var(--sb-space-4); background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius); }
  summary { cursor: pointer; padding-block: var(--sb-space-1); }
</style>
