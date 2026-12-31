<script lang="ts">
  import { onMount } from 'svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import type { Writable } from 'svelte/store';
  import type { AgentInfo, AgentsListResult, Profile, ProfileListResult, SessionLaunchParams, SessionLaunchResult, SessionSummary, WorktreeEntry, WorktreeListResult, WorktreeSpec } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { promptError, validateExtra } from './validation';

  async function pickFolder() {
    return open({ directory: true, multiple: false, title: 'Select the session folder' });
  }

  let {
    agents, recentFolders, onclose, onlaunch, call = rpc, chooseFolder = pickFolder, preset,
  }: {
    agents: Writable<AgentInfo[]>;
    recentFolders: string[];
    onclose: () => void;
    onlaunch: (session: SessionSummary) => void;
    call?: typeof rpc;
    chooseFolder?: () => Promise<string | null>;
    /** Start from another session: same agent and folder, pick a different profile. */
    preset?: { agent: string; folder: string };
  } = $props();

  const DEFAULT = 'prf_default';
  const order = ['claude', 'codex', 'agy', 'gemini', 'generic'];
  const supportText = { yes: 'Supported', degraded: 'Limited support', no: 'Unavailable', not_installed: 'Not installed' };
  const idOf = (agent: AgentInfo) => agent.presetId ? `generic:${agent.presetId}` : agent.agent;
  const available = (agent?: AgentInfo) => agent?.supported === 'yes' || agent?.supported === 'degraded';

  let dialog: HTMLDialogElement;
  // The preset only seeds the form once; later edits are the user's.
  // svelte-ignore state_referenced_locally
  let agentId = $state(preset?.agent ?? '');
  // svelte-ignore state_referenced_locally
  let folder = $state(preset?.folder ?? '');
  let mode = $state<WorktreeSpec['mode']>('none');
  let worktreeName = $state('');
  let existingPath = $state('');
  let profile = $state(DEFAULT);
  let profiles = $state<Profile[]>([]);
  let trees = $state<WorktreeEntry[]>([]);
  let name = $state('');
  let model = $state('');
  let prompt = $state('');
  let rawArgs = $state('');
  let launching = $state(false);
  let agentLoadError = $state(false);
  let profileLoadError = $state(false);
  let treeLoadError = $state(false);
  let error = $state('');

  const ordered = $derived([...$agents].sort((a, b) => order.indexOf(a.agent) - order.indexOf(b.agent)));
  const selectedId = $derived(agentId || (ordered.find(available) ? idOf(ordered.find(available)!) : ''));
  const selected = $derived(ordered.find((agent) => idOf(agent) === selectedId));
  const agy = $derived(selected?.agent === 'agy');
  // Antigravity CLI runs as its own account only under a profile with a credentials file (11 §4.5).
  const agyProfiles = $derived(profiles.filter((p) => p.profileId !== DEFAULT && p.agyAdcFile));
  const newAllowed = $derived(Boolean(selected && !agy && selected.agent !== 'generic'));
  const validWorktreeName = $derived(!worktreeName.trim() || (
    /^[a-z0-9][a-z0-9._-]{0,62}$/.test(worktreeName.trim())
    && !worktreeName.includes('..') && !/\.(?:lock)?$/.test(worktreeName.trim())
  ));
  const args = $derived(rawArgs.split(/\r?\n/u).map((arg) => arg.trim()).filter(Boolean));
  const invalidArg = $derived(selected ? validateExtra(selected.agent, args) : null);
  const invalidPrompt = $derived(promptError(selected, prompt));
  const invalidModel = $derived(model.trim().startsWith('-') || model.includes('\0'));
  const canLaunch = $derived(
    available(selected) && folder.trim() !== '' && !launching
    && (mode !== 'new' || (newAllowed && validWorktreeName)) && (mode !== 'existing' || trees.some((tree) => tree.path === existingPath))
    && invalidArg === null && !invalidPrompt && !invalidModel,
  );

  onMount(() => {
    if (typeof dialog.showModal === 'function') dialog.showModal();
    else dialog.setAttribute('open', '');
    let mounted = true;
    call<AgentsListResult>('agents.list').then(({ agents: detected }) => {
      if (mounted) agents.set(detected);
    }).catch(() => { if (mounted) agentLoadError = true; });
    call<ProfileListResult>('profile.list').then((result) => {
      if (mounted) profiles = result.profiles;
    }).catch(() => { if (mounted) profileLoadError = true; });
    return () => { mounted = false; };
  });

  $effect(() => {
    const repoPath = folder.trim();
    if (mode !== 'existing' || !repoPath) return;
    let current = true;
    trees = [];
    existingPath = '';
    treeLoadError = false;
    // Avoid starting Git on every keystroke in a pasted or typed path.
    const delay = window.setTimeout(() => {
      call<WorktreeListResult>('worktree.list', { repoPath }).then(({ worktrees }) => {
        if (current) trees = worktrees.filter((entry) => !entry.prunable);
      }).catch(() => { if (current) treeLoadError = true; });
    }, 180);
    return () => { current = false; window.clearTimeout(delay); };
  });

  function changeAgent(event: Event & { currentTarget: HTMLSelectElement }) {
    agentId = event.currentTarget.value;
    const agent = ordered.find((item) => idOf(item) === agentId)?.agent;
    if (mode === 'new' && (agent === 'agy' || agent === 'generic')) mode = 'none';
    if (agent === 'agy' && !agyProfiles.some((p) => p.profileId === profile)) profile = DEFAULT;
  }

  async function browse() {
    error = '';
    try {
      const selected = await chooseFolder();
      if (selected) folder = selected;
    } catch {
      error = 'The folder picker could not open.';
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!canLaunch || !selected) return;
    launching = true;
    error = '';
    const worktree: WorktreeSpec = mode === 'existing' ? { mode, path: existingPath }
      : mode === 'new' ? { mode, name: worktreeName.trim() || undefined } : { mode };
    const params: SessionLaunchParams = {
      agent: selected.agent, presetId: selected.presetId, cwd: folder.trim(), worktree,
      profileId: agy && !agyProfiles.some((p) => p.profileId === profile) ? DEFAULT : profile, name: name.trim() || undefined, model: model.trim() || undefined,
      initialPrompt: prompt || undefined, extraArgs: args.length ? args : undefined,
      size: { cols: 120, rows: 30 },
    };
    try {
      const result = await call<SessionLaunchResult>('session.launch', params);
      onlaunch(result.session);
    } catch (err) {
      error = typeof err === 'string' ? err : typeof err === 'object' && err && 'message' in err
        ? String(err.message) : 'The session could not start.';
    } finally {
      launching = false;
    }
  }
</script>

<dialog bind:this={dialog} aria-labelledby="launch-title" oncancel={(event) => {
  event.preventDefault();
  if (!launching) onclose();
}}>
  <form onsubmit={submit}>
    <header class="dlg-head"><h2 id="launch-title">New session</h2><p>Start an agent in a folder. The terminal stays a normal terminal.</p></header>
    <label>Agent
      <select value={selectedId} onchange={changeAgent}>
        {#if !selectedId}<option value="" disabled>Select an agent</option>{/if}
        {#each ordered as entry (idOf(entry))}
          <option value={idOf(entry)} disabled={!available(entry)}>
            {entry.displayName}{entry.version ? ` ${entry.version}` : ''} · {supportText[entry.supported]}
          </option>
        {/each}
      </select>
    </label>
    {#if agentLoadError && !$agents.length}<p role="status">Agent detection is unavailable.</p>{/if}
    {#if selected?.agent === 'gemini'}
      <aside>Google stopped serving Gemini CLI for personal Google accounts on 18 June 2026. Use Antigravity CLI, or sign Gemini CLI in with a Gemini API key (pick Use Gemini API Key in the pane) or a Code Assist Standard/Enterprise licence. Free API keys have a daily limit that resets at midnight Pacific time.</aside>
    {/if}
    <div class="folder">
      <label>Folder
        <input bind:value={folder} list="switchbay-recent-folders" required />
      </label>
      <button type="button" onclick={browse}>Browse…</button>
    </div>
    <datalist id="switchbay-recent-folders">
      {#each recentFolders as path (path)}<option value={path}></option>{/each}
    </datalist>
    <div class="row">
      <label>Profile
        <select bind:value={profile} disabled={agy && agyProfiles.length === 0}>
          <option value={DEFAULT}>Default</option>
          {#each agy ? agyProfiles : profiles.filter((p) => p.profileId !== DEFAULT) as entry (entry.profileId)}
            <option value={entry.profileId}>{entry.name}</option>
          {/each}
        </select>
      </label>
      <label>Session name<input bind:value={name} placeholder="Auto-generated" /></label>
    </div>
    <label>Initial prompt<textarea rows="3" bind:value={prompt} aria-invalid={!!invalidPrompt}></textarea></label>
    {#if invalidPrompt}<p class="validation" role="status">{invalidPrompt}</p>{/if}
    <details class="advanced" open={mode !== 'none' || invalidModel || invalidArg !== null || !!model || !!rawArgs}>
      <summary>Advanced</summary>
    <div class="adv-body">
    <label>Worktree
      <select bind:value={mode}>
        <option value="none">Use folder as is</option>
        <option value="new" disabled={!newAllowed} title={agy ? 'Antigravity CLI has no worktree flag; pick an existing worktree' : undefined}>New worktree</option>
        <option value="existing">Existing worktree</option>
      </select>
    </label>
    {#if agy}<p class="hint">Antigravity CLI has no worktree flag. Pick an existing worktree. It uses the default account unless the profile has an Antigravity credentials file.</p>{/if}
    {#if profileLoadError && !agy}<p role="status">Could not load saved profiles.</p>{/if}
    {#if mode === 'new'}
      <label>Worktree name<input bind:value={worktreeName} placeholder="Auto-generated"
        aria-invalid={!validWorktreeName} aria-describedby={!validWorktreeName ? 'worktree-name-error' : undefined} /></label>
      {#if !validWorktreeName}<p id="worktree-name-error" class="validation">Enter a Git branch name with up to 63 lowercase letters, digits, dots, underscores or hyphens.</p>{/if}
    {:else if mode === 'existing'}
      <label>Existing worktree
        <select bind:value={existingPath}>
          <option value="" disabled>Select a worktree</option>
          {#each trees as tree (tree.path)}
            <option value={tree.path}>{tree.branch || 'Detached'}{tree.isMain ? ' (main)' : ''}{tree.locked ? ' (locked)' : ''} · {tree.path}</option>
          {/each}
        </select>
      </label>
      {#if treeLoadError}<p role="status">Could not list worktrees for this folder.</p>{/if}
    {/if}
    <label>Model<input bind:value={model} placeholder="Agent default" aria-invalid={invalidModel} /></label>
    {#if invalidModel}<p class="validation">Enter a model name without a leading dash.</p>{/if}
    <label>Extra arguments
      <textarea rows="2" bind:value={rawArgs} aria-invalid={invalidArg !== null} aria-describedby="launch-args-help"></textarea>
    </label>
    <small id="launch-args-help">One argument per line. Put each flag and its value on separate lines.</small>
    {#if invalidArg !== null}<p class="validation" role="status">Argument not allowed: {invalidArg}</p>{/if}
    </div>
    </details>
    {#if error}<p class="validation" role="alert">{error}</p>{/if}
    <footer>
      <button type="button" class="quiet" onclick={onclose} disabled={launching}>Cancel</button>
      <button type="submit" class="primary" disabled={!canLaunch}>{launching ? 'Starting…' : 'Launch session'}</button>
    </footer>
  </form>
</dialog>

<style>
  dialog { width: min(36rem, 92vw); max-height: 92vh; }
  form { display: grid; gap: var(--sb-space-4); }
  form > label, .adv-body > label { display: grid; gap: var(--sb-space-1); }
  .dlg-head { display: grid; gap: 2px; padding-block-end: var(--sb-space-3); border-bottom: 1px solid var(--sb-border); }
  .dlg-head h2 { margin: 0; font-size: var(--sb-text-lg, 1.2rem); }
  .dlg-head p { margin: 0; color: var(--sb-muted); font-size: var(--sb-text-sm); }
  label { font-size: var(--sb-text-sm); color: var(--sb-muted); font-weight: 600; }
  input, select, textarea { min-width: 0; font-weight: 400; color: var(--sb-fg); }
  p { margin: 0; }
  .row { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--sb-space-4); }
  .row > label { display: grid; gap: var(--sb-space-1); }
  .folder { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: end; gap: var(--sb-space-2); }
  .folder label { display: grid; gap: var(--sb-space-1); }
  aside { border-inline-start: 3px solid var(--sb-state-needs); background: var(--sb-surface); padding: var(--sb-space-3) var(--sb-space-4); border-radius: var(--sb-radius-sm); font-size: var(--sb-text-sm); }
  .hint, small { color: var(--sb-muted); font-size: var(--sb-text-xs); }
  .validation { color: var(--sb-state-error); font-size: var(--sb-text-sm); }
  .advanced { border: 1px solid var(--sb-border); border-radius: var(--sb-radius); background: var(--sb-surface); }
  .advanced > summary { padding: var(--sb-space-2) var(--sb-space-4); color: var(--sb-fg); font-weight: 600; cursor: pointer; }
  .adv-body { display: grid; gap: var(--sb-space-3); padding: var(--sb-space-1) var(--sb-space-4) var(--sb-space-4); }
  footer { display: flex; justify-content: flex-end; gap: var(--sb-space-2); padding-block-start: var(--sb-space-3); border-top: 1px solid var(--sb-border); }
</style>
