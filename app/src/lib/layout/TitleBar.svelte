<script lang="ts">
  // 09 §2 title bar: app name and screen tabs (Inbox shows the pending count).
  import type { Readable } from 'svelte/store';
  import type { Approval } from '../protocol/generated';
  import type { LayoutStore, Screen } from './layout';

  let { layout, pendingApprovals, onnew, onpalette }: {
    layout: LayoutStore;
    pendingApprovals: Readable<Approval[]>;
    onnew?: () => void;
    onpalette?: () => void;
  } = $props();

  const tabs: { screen: Screen; label: string }[] = [
    { screen: 'fleet', label: 'Fleet' },
    { screen: 'inbox', label: 'Inbox' },
    { screen: 'handoffs', label: 'Handoffs' },
    { screen: 'inventory', label: 'Inventory' },
    { screen: 'profiles', label: 'Profiles' },
  ];
</script>

<header class="titlebar">
  <span class="app-name">Switchbay</span>
  <nav aria-label="Screens">
    {#each tabs as tab (tab.screen)}
      <button
        type="button"
        aria-current={$layout.screen === tab.screen ? 'page' : undefined}
        aria-keyshortcuts={tab.screen === 'inbox' ? 'Control+Shift+I' : undefined}
        onclick={() => layout.setScreen(tab.screen)}
      >
        {tab.label}{#if tab.screen === 'inbox' && $pendingApprovals.length > 0}
          <span class="count" aria-hidden="true">{$pendingApprovals.length}</span>
          <span class="visually-hidden">, {$pendingApprovals.length} pending</span>
        {/if}
      </button>
    {/each}
  </nav>
  <div class="actions">
    {#if onpalette}<button type="button" class="quiet" aria-keyshortcuts="Control+K" onclick={onpalette}>Commands</button>{/if}
    <button type="button" class="quiet" onclick={() => layout.setScreen('settings')}>Settings</button>
    <button type="button" class="quiet" onclick={() => layout.setScreen('diagnostics')}>About</button>
    {#if onnew}
      <button type="button" class="primary" aria-keyshortcuts="Control+Shift+N" onclick={onnew}>New session</button>
    {/if}
  </div>
</header>
