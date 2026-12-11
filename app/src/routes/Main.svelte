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

  const screenTitle: Record<string, string> = {
    inbox: 'Approval inbox',
    handoffs: 'Handoffs',
    inventory: 'Inventory',
    profiles: 'Profiles',
  };
</script>

<div class="app-shell">
  <TitleBar {layout} pendingApprovals={stores.pendingApprovals} />
  <QuotaStrip quota={stores.quota} />
  <div class="body">
    <Sidebar sessions={stores.sessions} {layout} />
    {#if $layout.screen === 'fleet'}
      <Workspace sessions={stores.sessions} lastClaims={stores.lastClaims}
        quotas={stores.quota} timelines={stores.timelines} {layout} />
    {:else}
      <main class="workspace">
        <h1>{screenTitle[$layout.screen]}</h1>
      </main>
    {/if}
  </div>
  <StatusBar {daemon} sessions={stores.sessions} footprint={stores.footprint} {version} />
</div>
