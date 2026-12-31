<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  // Main window (09 §2): title bar, quota strip, sidebar + workspace, status bar (U-04).
  import { stores as appStores, type Stores } from '../lib/stores';
  import { layout as appLayout, type LayoutStore } from '../lib/layout/layout';
  import { daemonStatus, type DaemonStatus } from '../lib/layout/status';
  import type { Readable } from 'svelte/store';
  import TitleBar from '../lib/layout/TitleBar.svelte';
  import QuotaStrip from '../lib/quota/Strip.svelte';
  import Sidebar from '../lib/layout/Sidebar.svelte';
  import Workspace from '../lib/layout/Workspace.svelte';
  import StatusBar from '../lib/layout/StatusBar.svelte';
  import LaunchDialog from '../lib/launch/Dialog.svelte';
  import Inbox from '../lib/inbox/Inbox.svelte';
  import type { SessionSummary } from '../lib/protocol/generated';
  import { rpc } from '../lib/rpc';
  import { copyProjectForChat, copyScreenForChat, openChatgptChat, openClaudeChat } from '../lib/chat/claudeChat';
  import Palette from '../lib/commands/Palette.svelte';
  import { nextWaiting, shortcut, type Command } from '../lib/commands/commands';
  import { groupSessions, sidebarOrder } from '../lib/layout/sidebar';
  import { keyboard } from '../lib/commands/preferences';
  import TimelineDrawer from '../lib/timeline/Drawer.svelte';
  import HandoffDialog from '../lib/handoff/Dialog.svelte';
  import HandoffBoard from '../lib/handoff/Board.svelte';
  import FootprintPanel from '../lib/footprint/Panel.svelte';
  import Inventory from '../lib/inventory/Inventory.svelte';
  import type { HandoffReason } from '../lib/protocol/generated';
  import Settings from '../lib/settings/Settings.svelte';
  import Diagnostics from '../lib/settings/Diagnostics.svelte';
  import { STATE_LABEL } from '../lib/layout/states';
  import RestoreBanner from '../lib/restore/Banner.svelte';
  import UpdateBanner from '../lib/settings/UpdateBanner.svelte';
  import Profiles from '../lib/profiles/Profiles.svelte';
  import { refreshProfiles } from '../lib/profiles/state';
  import pkg from '../../package.json';

  let {
    stores = appStores,
    layout = appLayout,
    daemon = daemonStatus,
    version = pkg.version,
    daemonVersion,
  }: {
    stores?: Stores;
    layout?: LayoutStore;
    daemon?: Readable<DaemonStatus>;
    version?: string;
    daemonVersion?: string;
  } = $props();

  let notices = $derived(stores.notices);
  let sessions = $derived(stores.sessions);
  let quota = $derived(stores.quota);
  let pendingApprovals = $derived(stores.pendingApprovals);
  let showLaunch = $state(false);
  let launchPreset = $state<{ agent: string; folder: string }>();
  let showPalette = $state(false);
  let timelineId = $state<string>();
  let handoffId = $state<string>();
  let handoffReason = $state<HandoffReason>('manual');
  let mru = $state<string[]>([]);
  let cycling = false;
  const terminals: Record<string, string> = {
    'copy-or-interrupt': 'Copy selection or interrupt', copy: 'Copy selection', paste: 'Paste into terminal',
    find: 'Find in scrollback', 'font-increase': 'Increase terminal font',
    'font-decrease': 'Decrease terminal font', 'font-reset': 'Reset terminal font',
  };
  const fleet = $derived(Object.values($sessions));
  const sidebar = $derived(sidebarOrder(groupSessions(fleet), new Set($layout.collapsed)));
  let liveAnnouncement = $state('');
  let chatCopyNotice = $state('');
  // Clearing first lets screen readers repeat an identical message (09 §10).
  function announce(message: string) {
    liveAnnouncement = '';
    window.setTimeout(() => { liveAnnouncement = message; }, 50);
  }
  // 09 §10: inbox count changes are announced on every screen, not only on the Inbox.
  let knownPending = 0;
  $effect(() => {
    const pending = $pendingApprovals.length;
    if (pending > knownPending) announce(`Inbox: ${pending} pending`);
    knownPending = pending;
  });
  let knownStates = new Map<string, string>();
  const announcedAt = new Map<string, number>();
  let announcements: number[] = [];
  $effect(() => {
    const now = Date.now();
    announcements = announcements.filter((at) => now - at < 60_000);
    for (const session of fleet) {
      const current = session.state.state;
      if (knownStates.has(session.sessionId) && knownStates.get(session.sessionId) !== current
        && ['needsYou', 'error', 'done'].includes(current)
        && now - (announcedAt.get(session.sessionId) ?? -Infinity) >= 10_000
        && announcements.length < 5) {
        announce(`${session.name} · ${STATE_LABEL[current]}`);
        announcedAt.set(session.sessionId, now);
        announcements.push(now);
      }
    }
    knownStates = new Map(fleet.map((session) => [session.sessionId, session.state.state]));
  });
  const recentFolders = $derived([...new Set(Object.values($sessions)
    .sort((a, b) => b.lastActivityAt - a.lastActivityAt)
    .map((session) => session.repoRoot ?? session.cwd))].slice(0, 12));
  let consumerNotice = $derived($notices.filter((notice) => notice.code === 'gemini_consumer_login').at(-1));
  const quotaOffers = $derived($notices.filter((notice) => notice.code === 'handoff_limit_hit'
    && notice.sessionId !== undefined && $sessions[notice.sessionId]));

  function dismissConsumerNotice() {
    notices.update((current) => current.filter((notice) => notice.code !== 'gemini_consumer_login'));
  }

  onMount(() => {
    if (isTauri()) void refreshProfiles();
    const unsubscribe = layout.subscribe(({ focused }) => {
      if (focused && !cycling) mru = [focused, ...mru.filter((id) => id !== focused)];
    });
    const cleanup = isTauri() ? listen<{ action: string }>('sb://tray', ({ payload }) => {
      if (payload.action === 'tray.jump_next') jumpWaiting();
    }) : undefined;
    return () => { unsubscribe(); void cleanup?.then((unlisten) => unlisten()).catch(() => {}); };
  });

  function jumpWaiting() {
    const id = nextWaiting(fleet, $layout.focused);
    if (id) layout.focusSession(id);
  }

  function handoff(id: string, reason: HandoffReason = 'manual') {
    handoffReason = reason;
    handoffId = id;
  }

  $effect(() => {
    if (!isTauri() || !$keyboard.globalJump) return;
    const chord = ($keyboard.bindings.waiting || 'Ctrl+Shift+J').replace('Ctrl+', 'CommandOrControl+');
    let disposed = false;
    const registered = import('@tauri-apps/plugin-global-shortcut').then(async ({ register, unregister }) => {
      if (disposed) return;
      await register(chord, (event) => {
        if (!disposed && event.state === 'Pressed' &&
          !(document.hasFocus() && document.activeElement?.closest('[data-terminal-pane], dialog'))) jumpWaiting();
      });
      return () => unregister(chord);
    }).catch(() => undefined);
    return () => { disposed = true; void registered.then((remove) => remove?.()).catch(() => {}); };
  });

  function cycle(delta: number) {
    const ids = [...new Set([...mru, ...sidebar])].filter((id) => $sessions[id]);
    if (!ids.length) return;
    cycling = true;
    const current = ids.indexOf($layout.focused ?? '');
    layout.focusSession(ids[(current + delta + ids.length) % ids.length]);
  }

  function finishCycle(event: KeyboardEvent) {
    if (event.key !== 'Control' || !cycling) return;
    cycling = false;
    const focused = $layout.focused;
    if (focused) mru = [focused, ...mru.filter((id) => id !== focused)];
  }

  function terminal(action: string) {
    const panes = [...document.querySelectorAll<HTMLElement>('[data-terminal-pane]')];
    panes.find((pane) => pane.dataset.sessionId === $layout.focused)
      ?.dispatchEvent(new CustomEvent('switchbay:terminal-command', { detail: action }));
  }

  function shortcuts(event: KeyboardEvent) {
    if (showLaunch || showPalette || handoffId) return;
    const action = shortcut(event, event.target, $keyboard.passthrough, $keyboard.bindings);
    const command = actions.find((item) => item.id === action);
    // xterm handles the native copy, paste and find chords before events reach this listener.
    if (action && command && (!Object.hasOwn(terminals, action) || action.startsWith('font-'))) {
      event.preventDefault();
      command.run();
    }
  }

  const actions = $derived.by((): Command[] => {
    const focused = $layout.focused;
    const active: Command[] = [
      { id: 'waiting', label: 'Jump to next waiting', run: jumpWaiting },
      { id: 'new', label: 'New session', run: () => showLaunch = true },
      { id: 'inbox', label: 'Open inbox', run: () => layout.setScreen('inbox') },
      { id: 'palette', label: 'Open command palette', run: () => showPalette = true },
      { id: 'settings', label: 'Open settings', run: () => layout.setScreen('settings') },
      { id: 'diagnostics', label: 'About and diagnostics', run: () => layout.setScreen('diagnostics') },
      { id: 'fleet', label: 'Fleet grid', run: () => layout.setMode('grid') },
      ...(isTauri() ? [
        { id: 'claude-chat', label: 'Open Claude chat', run: () => void openClaudeChat().catch(() => {}) },
        { id: 'chatgpt-chat', label: 'Open ChatGPT chat', run: () => void openChatgptChat().catch(() => {}) },
      ] : []),
      { id: 'next', label: 'Next session', run: () => cycle(1) },
      { id: 'previous', label: 'Previous session', run: () => cycle(-1) },
      { id: 'fullscreen', label: 'Toggle full screen', run: () => {
        if (isTauri()) void import('@tauri-apps/api/window').then(async ({ getCurrentWindow }) => {
          const window = getCurrentWindow();
          await window.setFullscreen(!await window.isFullscreen());
        }).catch(() => {});
      } },
    ];
    if (focused && $sessions[focused]) active.push(
      { id: 'timeline', label: 'Toggle timeline drawer', run: () => timelineId = timelineId === focused ? undefined : focused },
      { id: 'handoff', label: 'Hand off focused session', run: () => handoff(focused) },
      ...(isTauri() && $sessions[focused]?.cwd ? ([
        ['copy-project', 'Copy project context for chat (about 15k tokens)', 'standard'],
        ['copy-project-small', 'Copy project context for chat, small (about 4k tokens)', 'small'],
        ['copy-project-large', 'Copy project context for chat, large (about 60k tokens)', 'large'],
      ] as const).map(([id, label, size]) => ({ id, label, run: () => {
        void copyProjectForChat($sessions[focused]!.cwd, size).then((b) => {
          chatCopyNotice = `Copied ${b.project}: ${b.filesIncluded} files, about ${b.approxTokens.toLocaleString()} tokens${b.truncated ? ' (trimmed to fit)' : ''}. Paste it into the chat.`;
        }).catch((error) => { chatCopyNotice = String(error); });
      } })) : []),
      { id: 'copy-screen', label: 'Copy focused screen for chat', run: () => void copyScreenForChat(focused).catch(() => {}) },
      { id: 'seen', label: 'Mark seen', run: () => void rpc('session.markSeen', { sessionId: focused }).catch(() => {}) },
      ...Object.entries(terminals).map(([id, label]) => ({ id, label, run: () => terminal(id) })),
    );
    if (focused && $sessions[focused]?.live) active.push({
      id: 'stop', label: 'Stop focused session', run: () => {
        if (window.confirm(`Stop ${$sessions[focused]?.name}?`)) {
          void rpc('session.stop', { sessionId: focused }).catch(() => {});
        }
      },
    });
    return [...active, ...sidebar.map((id, index) => ({
      id: `session-${index + 1}`, label: $sessions[id].name, run: () => layout.focusSession(id),
    })), ...fleet.filter((item) => !sidebar.includes(item.sessionId)).map((item) => ({
      id: item.sessionId, label: item.name, run: () => layout.focusSession(item.sessionId),
    }))];
  });

  function newInAnotherProfile(sessionId: string) {
    const source = $sessions[sessionId];
    if (!source) return;
    launchPreset = { agent: source.agent, folder: source.cwd };
    showLaunch = true;
  }

  function sessionLaunched(session: SessionSummary) {
    stores.sessions.update((current) => ({ ...current, [session.sessionId]: current[session.sessionId] ?? session }));
    layout.focusSession(session.sessionId);
    showLaunch = false;
    launchPreset = undefined;
  }

  function answerInPane(sessionId: string) {
    layout.focusSession(sessionId);
    void rpc('session.markSeen', { sessionId }).catch(() => {});
  }

  if (import.meta.env.DEV) {
    const open = new URLSearchParams(location.search).get('open');
    if (open === 'launch') showLaunch = true;
    else if (open === 'palette') showPalette = true;
    else if (open === 'timeline') timelineId = 'ses_01';
    else if (open === 'handoff') handoffId = 'ses_01';
  }

  const screenTitle: Record<string, string> = {
    profiles: 'Profiles',
  };
</script>

<svelte:window onkeydown={shortcuts} onkeyup={finishCycle} />

<div class="app-shell">
  <a class="skip-link" href="#main-content" onclick={(event) => { event.preventDefault(); document.getElementById('main-content')?.focus(); }}>Skip to content</a>
  <span class="visually-hidden" aria-live="polite">{liveAnnouncement}</span>
  <TitleBar {layout} pendingApprovals={stores.pendingApprovals} onnew={() => showLaunch = true} onpalette={() => showPalette = true} />
  <QuotaStrip quota={stores.quota} {sessions} />
  <div class="body">
    <Sidebar sessions={stores.sessions} {layout} />
    <div class="content" id="main-content" tabindex="-1">
      <div class="notices">
        {#each quotaOffers as notice (notice.seq)}
          <aside class="notice warn" aria-label="Quota handoff offer">
            <div class="notice-main"><span aria-live="polite">{notice.message}</span></div>
            <div class="notice-actions">
              <button type="button" class="primary" onclick={(event) => {
                if (event.isTrusted && notice.sessionId) handoff(notice.sessionId, 'limit_hit');
              }}>Hand off…</button>
              <button type="button" class="quiet" onclick={() => notices.update((current) => current.filter((entry) => entry.seq !== notice.seq))}>Dismiss</button>
            </div>
          </aside>
        {/each}
        <RestoreBanner {sessions} onresume={(session) => layout.focusSession(session.sessionId)} />
        <UpdateBanner {sessions} {version} {daemonVersion} onresume={(session) => layout.focusSession(session.sessionId)} />
        {#if chatCopyNotice}
          <aside class="notice" aria-label="Chat context copied">
            <div class="notice-main"><span role="status">{chatCopyNotice}</span></div>
            <div class="notice-actions"><button type="button" class="quiet" onclick={() => chatCopyNotice = ''}>Dismiss</button></div>
          </aside>
        {/if}
        {#if consumerNotice}
          <aside class="notice" aria-label="Gemini CLI account notice">
            <div class="notice-main"><span aria-live="polite">{consumerNotice.message}</span></div>
            <div class="notice-actions"><button type="button" class="quiet" onclick={dismissConsumerNotice}>Dismiss</button></div>
          </aside>
        {/if}
      </div>
      {#if $layout.screen === 'fleet'}
        <Workspace sessions={stores.sessions} lastClaims={stores.lastClaims}
          quotas={stores.quota} timelines={stores.timelines} {layout}
          ontimeline={(id) => timelineId = id} onhandoff={handoff} onnewprofile={newInAnotherProfile} />
      {:else if $layout.screen === 'handoffs'}
        <main class="workspace"><HandoffBoard handoffs={stores.handoffs} {sessions}
          onjump={(id) => layout.focusSession(id)} onresume={(session) => sessionLaunched(session)} /></main>
      {:else if $layout.screen === 'inventory'}
        <main class="workspace"><Inventory inventory={stores.inventory} {sessions} /></main>
      {:else if $layout.screen === 'inbox'}
        <main class="workspace"><Inbox {stores} onjump={answerInPane} /></main>
      {:else if $layout.screen === 'profiles'}
        <main class="workspace"><Profiles onlaunch={sessionLaunched} onchange={refreshProfiles} /></main>
      {:else if $layout.screen === 'settings'}
        <main class="workspace"><Settings /></main>
      {:else if $layout.screen === 'diagnostics'}
        <main class="workspace"><Diagnostics {sessions} /><FootprintPanel footprint={stores.footprint} /></main>
      {:else}
        <main class="workspace">
          <h1>{screenTitle[$layout.screen]}</h1>
        </main>
      {/if}
    </div>
    {#if timelineId && $sessions[timelineId]}
      {#key timelineId}
        <TimelineDrawer sessionId={timelineId} name={$sessions[timelineId].name} onclose={() => timelineId = undefined} />
      {/key}
    {/if}
  </div>
  <StatusBar {daemon} sessions={stores.sessions} footprint={stores.footprint} {version} />
</div>

{#if showLaunch}
  <LaunchDialog agents={stores.agents} {recentFolders} preset={launchPreset} onlaunch={sessionLaunched}
    onclose={() => { showLaunch = false; launchPreset = undefined; }} />
{/if}
{#if showPalette}
  <Palette items={actions.filter((item) => item.id !== 'palette')} onclose={() => showPalette = false} />
{/if}
{#if handoffId && $sessions[handoffId]}
  {#key handoffId}
    <HandoffDialog source={$sessions[handoffId]} reason={handoffReason} quota={$quota} onclose={() => handoffId = undefined}
      onlaunch={(session) => { sessionLaunched(session); handoffId = undefined; }} />
  {/key}
{/if}
