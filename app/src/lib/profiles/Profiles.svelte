<script lang="ts">
  import { onMount } from 'svelte';
  import { rpc } from '../rpc';
  import type { AgentId, AuthStatus, Profile, ProfileAuthStatusResult, ProfileListResult, ProfileResult, SessionLaunchResult, SessionSummary } from '../protocol/generated';

  let { call = rpc, onlaunch, onchange }: {
    call?: typeof rpc;
    onlaunch: (session: SessionSummary) => void;
    onchange?: () => void;
  } = $props();

  const agents = [
    ['claude', 'Claude Code'], ['codex', 'Codex'], ['agy', 'Antigravity CLI'], ['gemini', 'Gemini CLI'],
  ] as const;
  let profiles = $state<Profile[]>([]);
  let editing = $state<Profile | 'new'>();
  let deleting = $state<Profile>();
  let name = $state('');
  let color = $state('#888888');
  let claudeConfigDir = $state('');
  let codexHome = $state('');
  let geminiCliHome = $state('');
  let agyAdcFile = $state('');
  let keep = $state('');
  let createDirs = $state(true);
  let cwd = $state('');
  let auth = $state<Record<string, AuthStatus[]>>({});
  let checking = $state('');
  let busy = $state(false);
  let error = $state('');

  onMount(() => {
    void call<ProfileListResult>('profile.list').then((result) => { profiles = result.profiles; })
      .catch(() => { error = 'Could not load profiles.'; });
  });

  function edit(profile: Profile | 'new') {
    editing = profile;
    const saved = profile === 'new' ? undefined : profile;
    name = saved?.name ?? '';
    color = saved?.color ?? '#888888';
    claudeConfigDir = saved?.claudeConfigDir ?? '';
    codexHome = saved?.codexHome ?? '';
    geminiCliHome = saved?.geminiCliHome ?? '';
    agyAdcFile = saved?.agyAdcFile ?? '';
    keep = saved?.keepEnv?.join(', ') ?? '';
    error = '';
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!editing || busy) return;
    const keepEnv = keep.split(/[\s,]+/).filter(Boolean);
    if (keepEnv.some((key) => !/^[A-Za-z_][A-Za-z0-9_]*$/.test(key))) {
      error = 'Enter variable names only, without values.';
      return;
    }
    busy = true;
    error = '';
    const params = {
      name: name.trim(), color, keepEnv,
      claudeConfigDir: claudeConfigDir.trim() || undefined,
      codexHome: codexHome.trim() || undefined,
      geminiCliHome: geminiCliHome.trim() || undefined,
      // An empty string clears the file on update; on create it means none.
      agyAdcFile: editing === 'new' ? agyAdcFile.trim() || undefined : agyAdcFile.trim(),
    };
    try {
      const { profile } = editing === 'new'
        ? await call<ProfileResult>('profile.create', { ...params, createDirs })
        : await call<ProfileResult>('profile.update', { ...params, profileId: editing.profileId });
      profiles = [...profiles.filter((previous) => previous.profileId !== profile.profileId), profile];
      editing = undefined;
      onchange?.();
    } catch (cause) {
      error = message(cause, 'Could not save the profile. Check the directory paths and profile name.');
    } finally { busy = false; }
  }

  function message(cause: unknown, fallback: string) {
    return cause && typeof cause === 'object' && 'message' in cause && typeof cause.message === 'string' ? cause.message : fallback;
  }

  async function remove() {
    if (!deleting || busy) return;
    busy = true;
    error = '';
    try {
      const { profileId } = deleting;
      await call('profile.delete', { profileId, deleteDirs: false });
      profiles = profiles.filter((profile) => profile.profileId !== profileId);
      deleting = undefined;
      onchange?.();
    } catch (cause) {
      error = message(cause, 'Could not delete the profile.');
    } finally { busy = false; }
  }

  const AUTH_LABEL = { signed_in: 'Signed in', signed_out: 'Not signed in', unknown: 'Unknown' } as const;

  async function checkAuth(profile: Profile) {
    if (checking) return;
    checking = profile.profileId;
    error = '';
    try {
      const result = await call<ProfileAuthStatusResult>('profile.authStatus', { profileId: profile.profileId });
      auth = { ...auth, [profile.profileId]: result.statuses };
    } catch (cause) {
      error = message(cause, 'Could not check sign-in status.');
    } finally { checking = ''; }
  }

  async function signIn(event: MouseEvent, profile: Profile, agent: AgentId) {
    if (!event.isTrusted || busy) return;
    if (!cwd.trim()) { error = 'Enter a working folder for the sign-in pane.'; return; }
    busy = true;
    error = '';
    try {
      const { session } = await call<SessionLaunchResult>('session.launch', {
        agent, profileId: profile.profileId, cwd: cwd.trim(), size: { cols: 120, rows: 30 },
      });
      onlaunch(session);
    } catch (cause) {
      error = message(cause, 'Could not open the sign-in pane.');
    } finally { busy = false; }
  }
</script>

<section aria-label="Profiles" class="page profiles">
  <header class="head">
    <div>
      <h1>Profiles</h1>
      <p>Use separate accounts you own, such as personal and work. Claude shares its Anthropic app data; Gemini shares workspace environment files and gcloud ADC.</p>
    </div>
    <button type="button" class="primary" onclick={() => edit('new')}>New profile</button>
  </header>
  {#if error}<p role="alert" class="bad">{error}</p>{/if}
  {#if editing}
    <form class="card" aria-label={editing === 'new' ? 'New profile' : 'Edit profile'} onsubmit={save}>
      <h2>{editing === 'new' ? 'New profile' : 'Edit profile'}</h2>
      <div class="two">
        <div class="field"><label>Profile name <input required maxlength="64" bind:value={name} /></label></div>
        <div class="field color"><label>Profile color <input type="color" bind:value={color} /></label></div>
      </div>
      <h3>Where each agent keeps its sign-in</h3>
      <div class="field"><label>Claude config directory <input bind:value={claudeConfigDir} placeholder="Leave empty to create one" /></label></div>
      <div class="field"><label>Codex home <input bind:value={codexHome} placeholder="Leave empty to create one" /></label></div>
      <div class="field"><label>Gemini CLI home (parent of .gemini) <input bind:value={geminiCliHome} placeholder="Leave empty to create one" /></label></div>
      <div class="field">
        <label>Antigravity CLI credentials file (Google Cloud ADC, optional) <input bind:value={agyAdcFile} /></label>
        <p class="hint">Gives Antigravity CLI its own account for this profile through documented Application Default Credentials. Create the file with <code>gcloud auth application-default login</code> or a service account key. Switchbay saves only the path and never opens the file. Works for Google Cloud and Gemini Enterprise sign-in, not the personal Google login.</p>
      </div>
      <h3>Environment</h3>
      <div class="field">
        <label>Credential environment variable names to keep <input bind:value={keep} /></label>
        <p class="hint">Inherited credential variables are stripped unless you list their names here. Switchbay saves the names.</p>
      </div>
      {#if editing === 'new'}
        <label class="check"><input type="checkbox" class="switch" bind:checked={createDirs} /> Create missing config directories</label>
      {/if}
      <footer>
        <button type="button" class="quiet" disabled={busy} onclick={() => editing = undefined}>Cancel</button>
        <button type="submit" class="primary" disabled={busy}>Save profile</button>
      </footer>
    </form>
  {/if}
  {#if deleting}
    <div class="card confirm" role="group" aria-label="Confirm profile deletion">
      <p>Delete {deleting.name}? Its CLI config directories and sign-in data will be kept.</p>
      <div class="actions">
        <button type="button" class="quiet" disabled={busy} onclick={() => deleting = undefined}>Cancel</button>
        <button type="button" class="danger" disabled={busy} onclick={remove}>Confirm delete</button>
      </div>
    </div>
  {/if}
  <div class="folder"><label>Working folder for sign-in panes <input bind:value={cwd} placeholder="Folder the sign-in terminal opens in" /></label></div>
  {#each profiles as profile (profile.profileId)}
    <article class="card" aria-label={profile.name}>
      <div class="p-head">
        <h2><span class="swatch" style:background={profile.color} aria-hidden="true"></span> {profile.name}{#if profile.isDefault} <span class="pill">Default</span>{/if}</h2>
        {#if !profile.isDefault}
          <span class="actions">
            <button type="button" class="quiet" aria-label={`Edit ${profile.name}`} onclick={() => edit(profile)}>Edit</button>
            <button type="button" class="quiet" aria-label={`Delete ${profile.name}`} onclick={() => deleting = profile}>Delete</button>
          </span>
        {/if}
      </div>
      {#if !profile.isDefault}
        <p class="note">{profile.agyAdcFile ? 'Antigravity CLI runs as its own account through this profile\'s credentials file.' : 'Antigravity CLI uses the default account.'}</p>
        {#if profile.claudeLoginStorage}<p class="note">Claude login storage: {profile.claudeLoginStorage}</p>{/if}
        {#if profile.geminiLoginStorage}<p class="note">Gemini login storage: {profile.geminiLoginStorage}</p>{/if}
      {/if}
      {#if auth[profile.profileId]}
        <ul class="status" aria-label={`Sign-in status for ${profile.name}`}>
          {#each auth[profile.profileId] as status (status.agent)}
            {#if status.agent !== 'agy' || profile.isDefault || profile.agyAdcFile}
              <li>
                <span class="who">{agents.find(([id]) => id === status.agent)?.[1] ?? status.agent}:</span>
                <strong data-state={status.state}>{AUTH_LABEL[status.state]}</strong>{status.method ? ` (${status.method})` : ''}
                {#if status.note}<small> {status.note}</small>{/if}
              </li>
            {/if}
          {/each}
        </ul>
      {/if}
      <div class="signin">
        <button type="button" class="quiet" disabled={!!checking} onclick={() => checkAuth(profile)}>
          {checking === profile.profileId ? 'Checking…' : 'Check sign-in status'}
        </button>
        <span class="sep" aria-hidden="true"></span>
        {#each agents as [agent, label] (agent)}
          {#if agent !== 'agy' || profile.isDefault}
            <button type="button" disabled={busy} onclick={(event) => signIn(event, profile, agent)}>Open {label} to sign in</button>
          {/if}
        {/each}
      </div>
    </article>
  {/each}
</section>

<style>
  .head { display: flex; align-items: start; justify-content: space-between; gap: var(--sb-space-5); }
  .head > div { display: grid; gap: 2px; }
  .head h1 { margin: 0; }
  .head p { margin: 0; color: var(--sb-muted); max-width: 42rem; }
  .bad { color: var(--sb-state-error); margin: 0; }
  form { display: grid; gap: var(--sb-space-4); }
  form h2, form h3 { margin: 0; }
  form h3 { margin-top: var(--sb-space-2); font-size: var(--sb-text-xs); letter-spacing: .08em; text-transform: uppercase; color: var(--sb-muted); }
  .two { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--sb-space-4); align-items: end; }
  .field { display: grid; gap: var(--sb-space-1); }
  label { display: grid; gap: var(--sb-space-1); font-size: var(--sb-text-sm); color: var(--sb-muted); font-weight: 600; }
  label.check { display: flex; }
  input:not([type='checkbox'], [type='color']) { min-inline-size: 0; }
  .hint { margin: 0; color: var(--sb-muted); font-size: var(--sb-text-xs); max-width: 46rem; }
  footer { display: flex; justify-content: flex-end; gap: var(--sb-space-2); padding-top: var(--sb-space-3); border-top: 1px solid var(--sb-border); }
  .confirm { display: flex; align-items: center; justify-content: space-between; gap: var(--sb-space-4); border-color: color-mix(in srgb, var(--sb-state-error) 50%, var(--sb-border)); }
  .confirm p { margin: 0; }
  .actions { display: inline-flex; gap: var(--sb-space-2); }
  .folder { max-width: 36rem; }
  .p-head { display: flex; align-items: center; justify-content: space-between; gap: var(--sb-space-3); }
  .p-head h2 { display: flex; align-items: center; gap: .55rem; margin: 0; font-size: var(--sb-text-lg, 1.15rem); }
  .note { margin: var(--sb-space-1) 0 0; color: var(--sb-muted); font-size: var(--sb-text-sm); }
  .status { list-style: none; margin: var(--sb-space-3) 0 0; padding: 0; display: grid; gap: 2px; font-size: var(--sb-text-sm); }
  .status .who { color: var(--sb-muted); }
  .signin { display: flex; flex-wrap: wrap; align-items: center; gap: var(--sb-space-2); margin-top: var(--sb-space-4); padding-top: var(--sb-space-3); border-top: 1px solid var(--sb-border); }
  .sep { inline-size: 1px; block-size: 1.2rem; background: var(--sb-border-strong); margin-inline: var(--sb-space-1); }
  .profiles { display: grid; gap: var(--sb-space-4); }
  .swatch { display: inline-block; inline-size: 0.8em; block-size: 0.8em; border-radius: 50%; box-shadow: 0 0 0 2px var(--sb-surface), 0 0 0 3px var(--sb-border-strong); }
</style>
