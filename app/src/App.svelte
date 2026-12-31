<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Main from './routes/Main.svelte';
  import { createLayoutStore, type Screen } from './lib/layout/layout';
  import { rpc } from './lib/rpc';
  import { loadKeyboard } from './lib/commands/preferences';
  import { setConfig } from './lib/settings/config';
  import type { ConfigResult, JsonRpcNotification, SessionListResult } from './lib/protocol/generated';
  import { installTheme } from './styles/theme';
  import { stores } from './lib/stores';
  import { handleNotification } from './lib/stores/dispatch';
  import { daemonStatus } from './lib/layout/status';

  // Layout is persisted with `ui.state.set {key:"layout"}` (09 §3, 03 §6.25).
  const layout = createLayoutStore((key, value) =>
    rpc('ui.state.set', { key, value }).catch(() => {}),
  );
  let daemonVersion = $state<string>();

  function connectFleet() {
    let disposed = false;
    let syncing = false;
    let pid: number | undefined;
    let changes: Set<string> | undefined;
    let timer: ReturnType<typeof setInterval> | undefined;

    async function refresh() {
      if (disposed || syncing) return;
      syncing = true;
      try {
        const connection = await rpc<{ pid: number; version: string }>('daemon.ping');
        if (disposed) return;
        daemonVersion = connection.version;
        if (connection.pid !== pid) {
          const changed = new Set<string>();
          changes = changed;
          const fleet = await rpc<SessionListResult>('session.list');
          if (disposed) return;
          stores.sessions.update((current) => {
            const snapshot = Object.fromEntries(fleet.sessions.map((session) => [session.sessionId, session]));
            for (const id of changed) {
              if (current[id]) snapshot[id] = current[id];
              else delete snapshot[id];
            }
            return snapshot;
          });
          pid = connection.pid;
          void rpc<ConfigResult>('config.get').then(({ config }) => { if (!disposed) setConfig(config); }).catch(() => {});
        }
        daemonStatus.set('ok');
      } catch {
        if (!disposed) {
          pid = undefined;
          daemonVersion = undefined;
          daemonStatus.set('lost');
        }
      } finally {
        changes = undefined;
        syncing = false;
      }
    }

    const notifications = listen<Pick<JsonRpcNotification, 'method' | 'params'>>('sb://notify', ({ payload }) => {
      if (disposed) return;
      if (changes && payload.method.startsWith('session.')) {
        const update = payload.params as { sessionId?: string; session?: { sessionId?: string } } | undefined;
        const id = update?.sessionId ?? update?.session?.sessionId;
        if (id) changes.add(id);
      }
      handleNotification(payload);
    });
    const focus = listen<{ sessionId: string }>('sb://focus-session', ({ payload }) => {
      if (!disposed) layout.focusSession(payload.sessionId);
    });
    void notifications.then(() => {
      if (disposed) return;
      void refresh();
      timer = setInterval(() => void refresh(), 2000);
    }).catch(() => { if (!disposed) daemonStatus.set('lost'); });
    void focus.catch(() => {});
    return () => {
      disposed = true;
      clearInterval(timer);
      for (const listener of [notifications, focus]) void listener.then((unlisten) => unlisten()).catch(() => {});
    };
  }

  onMount(() => {
    const stopTheme = installTheme();
    loadKeyboard();
    const disconnect = isTauri() ? connectFleet() : undefined;
    if (import.meta.env.DEV) {
      // Design preview only (see src/dev): jump straight to a screen or a session.
      const q = new URLSearchParams(location.search);
      if (q.get('screen')) layout.setScreen(q.get('screen') as Screen);
      if (q.get('focus')) layout.focusSession(q.get('focus')!);
      else if (q.get('mode')) layout.setMode(q.get('mode') as 'focus' | 'split' | 'grid');
    }
    rpc<{ value: unknown }>('ui.state.get', { key: 'layout' })
      .then((r) => {
        if (r.value !== null) layout.restore(r.value);
      })
      .catch(() => {});
    // The focused session gets no toast while the window is in the foreground (09 §9, U-10).
    const unsubscribe = layout.subscribe((s) => {
      const sessionId = s.mode === 'focus' ? s.focused : null;
      invoke('notify_set_focus', { sessionId }).catch(() => {});
    });
    return () => { unsubscribe(); stopTheme(); disconnect?.(); };
  });
</script>

<Main {layout} {daemonVersion} />
