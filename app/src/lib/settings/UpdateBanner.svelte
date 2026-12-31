<script lang="ts">
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import type { Readable } from 'svelte/store';
  import type { SessionLaunchResult, SessionSummary } from '../protocol/generated';
  import { rpc } from '../rpc';
  import { configState } from './config';

  type CheckResult = { status: 'disabled' | 'unconfigured' | 'current' }
    | { status: 'available'; version: string; notes?: string };
  let { sessions, version, daemonVersion, onresume }: {
    sessions: Readable<Record<string, SessionSummary>>;
    version: string;
    daemonVersion?: string;
    onresume: (session: SessionSummary) => void;
  } = $props();

  const checkEnabled = $derived(($configState.updates as { check?: boolean } | undefined)?.check === true);
  const liveSessions = $derived(Object.values($sessions).filter((session) => session.live));
  const oldDaemon = $derived(daemonVersion !== undefined && daemonVersion !== version);
  let checked = $state(false);
  let attemptedDaemon = $state<string>();
  let available = $state<Extract<CheckResult, { status: 'available' }>>();
  let updateError = $state('');
  let daemonError = $state('');
  let installing = $state(false);
  let restarting = $state(false);
  let confirming = $state(false);
  let resume = $state<SessionSummary[]>([]);
  let infoDismissed = $state(false);

  $effect(() => {
    if (isTauri() && !checked && checkEnabled) {
      checked = true;
      void invoke<CheckResult>('update_check').then((result) => {
        if (result.status === 'available') available = result;
      }).catch(() => { updateError = 'Switchbay found no update information on GitHub Releases. This is normal if no release has been published yet.'; });
    }
  });

  $effect(() => {
    if (isTauri() && oldDaemon && daemonVersion !== attemptedDaemon
      && !restarting && liveSessions.length === 0) {
      attemptedDaemon = daemonVersion;
      void restart();
    } else if (liveSessions.length) {
      attemptedDaemon = undefined;
    }
  });

  async function install(event: MouseEvent) {
    if (!event.isTrusted || !available || !checkEnabled || installing) return;
    installing = true;
    updateError = '';
    try {
      await invoke('update_install', { version: available.version });
    } catch {
      updateError = 'Switchbay could not install the signed update. Existing sessions are still running.';
      available = undefined;
    } finally {
      installing = false;
    }
  }

  async function restart(stop: SessionSummary[] = []) {
    if (restarting) return;
    restarting = true;
    confirming = false;
    daemonError = '';
    try {
      for (const session of stop) {
        await rpc('session.stop', { sessionId: session.sessionId });
        if (session.capabilities.resume) resume = [...resume, session];
      }
      await invoke('daemon_upgrade');
    } catch {
      daemonError = 'Switchbay could not restart the daemon.';
    } finally {
      restarting = false;
    }
  }

  async function resumeStopped(event: MouseEvent) {
    if (!event.isTrusted || oldDaemon || restarting) return;
    restarting = true;
    daemonError = '';
    try {
      for (const session of resume) {
        const result = await rpc<SessionLaunchResult>('session.resume', {
          sessionId: session.sessionId, size: { cols: 120, rows: 30 },
        });
        resume = resume.filter((item) => item.sessionId !== session.sessionId);
        onresume(result.session);
      }
    } catch {
      daemonError = 'Switchbay could not resume every session. You can retry the remaining sessions.';
    } finally {
      restarting = false;
    }
  }
</script>

{#if checkEnabled && (available || (updateError && !infoDismissed))}
  <section class="notice {available ? 'update' : 'info'}" aria-label="Switchbay update">
    {#if available}
      <div class="notice-main">
        <h2>Switchbay {available.version} is available</h2>
        {#if available.notes}<details><summary>Release notes</summary><p>{available.notes}</p></details>{/if}
      </div>
      <div class="notice-actions">
        <button type="button" class="primary" disabled={installing} onclick={install}>{installing ? 'Installing…' : 'Install update'}</button>
      </div>
    {/if}
    {#if updateError}
      <div class="notice-main"><p role="status">{updateError}</p></div>
      <div class="notice-actions"><button type="button" class="quiet" onclick={() => infoDismissed = true}>Dismiss</button></div>
    {/if}
  </section>
{/if}
{#if oldDaemon || resume.length || daemonError}
  <section class="notice update" aria-label="Daemon update">
    {#if oldDaemon}
      <div class="notice-main">
        <h2>Daemon update pending</h2>
        <p>{liveSessions.length} live {liveSessions.length === 1 ? 'session' : 'sessions'} running.</p>
        {#if confirming}
          <p>Stop these sessions before restarting the daemon?</p>
          <ul>{#each liveSessions as session (session.sessionId)}<li>{session.name}</li>{/each}</ul>
        {/if}
      </div>
      <div class="notice-actions">
        {#if confirming}
          <button type="button" class="primary" onclick={(event) => { if (event.isTrusted) void restart([...liveSessions]); }}>Stop sessions and restart</button>
          <button type="button" class="quiet" onclick={() => confirming = false}>Cancel</button>
        {:else}
          <button type="button" class="primary" disabled={restarting} onclick={(event) => {
            if (!event.isTrusted) return;
            if (liveSessions.length) confirming = true;
            else void restart();
          }}>Restart daemon now</button>
        {/if}
      </div>
    {:else if daemonVersion && resume.length}
      <div class="notice-main"><h2>Sessions stopped for the update</h2></div>
      <div class="notice-actions"><button type="button" class="primary" disabled={restarting} onclick={resumeStopped}>Resume all</button></div>
    {/if}
    {#if daemonError}<div class="notice-main"><p role="status">{daemonError}</p></div>{/if}
  </section>
{/if}
