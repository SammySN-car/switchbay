<script lang="ts">
  // Main window (09 §2): title bar, quota strip, sidebar + workspace, status bar (U-04).
  import { stores as appStores, type Stores } from '../lib/stores';
  import { layout as appLayout, type LayoutStore } from '../lib/layout/layout';
  import { daemonStatus, type DaemonStatus } from '../lib/layout/status';
  import type { Readable } from 'svelte/store';
  import TitleBar from '../lib/layout/TitleBar.svelte';
  import QuotaStrip from '../lib/layout/QuotaStrip.svelte';
  import Sidebar from '../lib/layout/Sidebar.svelte';
  import Workspace from '../lib/layout/Workspace.svelte';
  import StatusBar from '../lib/layout/StatusBar.svelte';
  import LaunchDialog from '../lib/launch/Dialog.svelte';
  import Inbox from '../lib/inbox/Inbox.svelte';
  import type { SessionSummary } from '../lib/protocol/generated';
  import { rpc } from '../lib/rpc';
  import pkg from '../../package.json';

  let {
    stores = appStores,
    layout = appLayout,
    daemon = daemonStatus,
    version = pkg.version,
  }: {
    stores?: Stores;
    layout?: LayoutStore;
    daemon?: Readable<DaemonStatus>;
    version?: string;
  } = $props();

  let notices = $derived(stores.notices);
  let sessions = $derived(stores.sessions);
  let showLaunch = $state(false);
  const recentFolders = $derived([...new Set(Object.values($sessions)
    .sort((a, b) => b.lastActivityAt - a.lastActivityAt)
    .map((session) => session.repoRoot ?? session.cwd))].slice(0, 12));
  let consumerNotice = $derived($notices.filter((notice) => notice.code === 'gemini_consumer_login').at(-1));

  function dismissConsumerNotice() {
    notices.update((current) => current.filter((notice) => notice.code !== 'gemini_consumer_login'));
  }

  function shortcuts(event: KeyboardEvent) {
    if (event.defaultPrevented || event.repeat || !event.ctrlKey || !event.shiftKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === 'n') {
      event.preventDefault();
      showLaunch = true;
    } else if (key === 'i' && !showLaunch) {
      event.preventDefault();
      layout.setScreen('inbox');
    }
  }

  function sessionLaunched(session: SessionSummary) {
    stores.sessions.update((current) => ({ ...current, [session.sessionId]: current[session.sessionId] ?? session }));
    layout.focusSession(session.sessionId);
    showLaunch = false;
  }

  function answerInPane(sessionId: string) {
    layout.focusSession(sessionId);
    void rpc('session.markSeen', { sessionId }).catch(() => {});
  }

  const screenTitle: Record<string, string> = {
    handoffs: 'Handoffs',
    inventory: 'Inventory',
    profiles: 'Profiles',
  };
</script>

<svelte:window onkeydown={shortcuts} />

<div class="app-shell">
  <TitleBar {layout} pendingApprovals={stores.pendingApprovals} onnew={() => showLaunch = true} />
  <QuotaStrip quota={stores.quota} />
  {#if consumerNotice}
    <aside class="consumer-notice" aria-label="Gemini CLI account notice">
      <span aria-live="polite">{consumerNotice.message}</span>
      <button type="button" onclick={dismissConsumerNotice}>Dismiss</button>
    </aside>
  {/if}
  <div class="body">
    <Sidebar sessions={stores.sessions} {layout} />
    {#if $layout.screen === 'fleet'}
      <Workspace sessions={stores.sessions} lastClaims={stores.lastClaims}
        quotas={stores.quota} timelines={stores.timelines} {layout} />
    {:else if $layout.screen === 'inbox'}
      <main class="workspace"><Inbox {stores} onjump={answerInPane} /></main>
    {:else}
      <main class="workspace">
        <h1>{screenTitle[$layout.screen]}</h1>
      </main>
    {/if}
  </div>
  <StatusBar {daemon} sessions={stores.sessions} footprint={stores.footprint} {version} />
</div>

{#if showLaunch}
  <LaunchDialog agents={stores.agents} {recentFolders} onlaunch={sessionLaunched} onclose={() => showLaunch = false} />
{/if}

<style>
  .consumer-notice {
    align-items: center;
    border-bottom: 1px solid currentColor;
    display: flex;
    gap: 1rem;
    justify-content: space-between;
    padding: 0.5rem 0.875rem;
  }
</style>
