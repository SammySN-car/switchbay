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

<section aria-label="Profiles" class="profiles">
  <h1>Profiles</h1>
  <p>Use separate accounts you own, such as personal and work.</p>
  <button type="button" onclick={() => edit('new')}>New profile</button>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if editing}
    <form aria-label={editing === 'new' ? 'New profile' : 'Edit profile'} onsubmit={save}>
      <label>Profile name <input required maxlength="64" bind:value={name} /></label>
      <label>Profile color <input type="color" bind:value={color} /></label>
      <label>Claude config directory <input bind:value={claudeConfigDir} /></label>
      <label>Codex home <input bind:value={codexHome} /></label>
      <label>Gemini CLI home (parent of .gemini) <input bind:value={geminiCliHome} /></label>
      <label>Antigravity CLI credentials file (Google Cloud ADC, optional) <input bind:value={agyAdcFile} /></label>
      <p>Gives Antigravity CLI its own account for this profile through documented Application Default Credentials. Create the file with <code>gcloud auth application-default login</code> or a service account key. Switchbay saves only the path and never opens the file. Works for Google Cloud and Gemini Enterprise sign-in, not the personal Google login.</p>
      <label>Credential environment variable names to keep <input bind:value={keep} /></label>
      <p>Inherited credential variables are stripped unless you list their names here. Switchbay saves the names.</p>
      {#if editing === 'new'}
        <label><input type="checkbox" bind:checked={createDirs} /> Create missing config directories</label>
      {/if}
      <div><button type="submit" disabled={busy}>Save profile</button>
      <button type="button" disabled={busy} onclick={() => editing = undefined}>Cancel</button></div>
    </form>
  {/if}
  {#if deleting}
    <div role="group" aria-label="Confirm profile deletion">
      <p>Delete {deleting.name}? Its CLI config directories and sign-in data will be kept.</p>
      <button type="button" disabled={busy} onclick={remove}>Confirm delete</button>
      <button type="button" disabled={busy} onclick={() => deleting = undefined}>Cancel</button>
    </div>
  {/if}
  <label>Working folder for sign-in panes <input bind:value={cwd} /></label>
  {#each profiles as profile (profile.profileId)}
    <article aria-label={profile.name}>
      <h2><span class="swatch" style:background={profile.color} aria-hidden="true"></span> {profile.name}</h2>
      {#if !profile.isDefault}
        <button type="button" aria-label={`Edit ${profile.name}`} onclick={() => edit(profile)}>Edit</button>
        <button type="button" aria-label={`Delete ${profile.name}`} onclick={() => deleting = profile}>Delete</button>
        <p>{profile.agyAdcFile ? 'Antigravity CLI runs as its own account through this profile\'s credentials file.' : 'Antigravity CLI uses the default account.'}</p>
        <p>Claude shares its Anthropic app data. Gemini shares workspace environment files and gcloud ADC.</p>
        {#if profile.claudeLoginStorage}<p>Claude login storage: {profile.claudeLoginStorage}</p>{/if}
        {#if profile.geminiLoginStorage}<p>Gemini login storage: {profile.geminiLoginStorage}</p>{/if}
      {/if}
      <button type="button" disabled={!!checking} onclick={() => checkAuth(profile)}>
        {checking === profile.profileId ? 'Checking…' : 'Check sign-in status'}
      </button>
      {#if auth[profile.profileId]}
        <ul aria-label={`Sign-in status for ${profile.name}`}>
          {#each auth[profile.profileId] as status (status.agent)}
            {#if status.agent !== 'agy' || profile.isDefault || profile.agyAdcFile}
              <li>
                {agents.find(([id]) => id === status.agent)?.[1] ?? status.agent}:
                <strong data-state={status.state}>{AUTH_LABEL[status.state]}</strong>{status.method ? ` (${status.method})` : ''}
                {#if status.note}<small> {status.note}</small>{/if}
              </li>
            {/if}
          {/each}
        </ul>
      {/if}
      {#each agents as [agent, label] (agent)}
        {#if agent !== 'agy' || profile.isDefault}
          <button type="button" disabled={busy} onclick={(event) => signIn(event, profile, agent)}>Open {label} to sign in</button>
        {/if}
      {/each}
    </article>
  {/each}
</section>

<style>
  .profiles { max-inline-size: 56rem; }
  form, article {
    display: flex; flex-wrap: wrap; align-items: center; gap: var(--sb-space-2); margin-block: var(--sb-space-3);
    padding: var(--sb-space-4); background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius-lg);
  }
  form > *, article > h2, article > p, article > ul { flex: 1 1 100%; }
  article > ul { margin: 0; padding-inline-start: 1.1rem; color: var(--sb-muted); font-size: var(--sb-text-sm); }
  article > h2 { display: flex; align-items: center; gap: .55rem; }
  label { display: flex; gap: var(--sb-space-3); align-items: center; }
  input:not([type='checkbox'], [type='color']) { flex: 1; min-inline-size: 4rem; }
  .swatch { display: inline-block; inline-size: 0.8em; block-size: 0.8em; border-radius: 50%; box-shadow: 0 0 0 2px var(--sb-surface), 0 0 0 3px var(--sb-border-strong); }
</style>
