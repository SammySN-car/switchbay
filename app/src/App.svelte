<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import Main from './routes/Main.svelte';
  import { createLayoutStore } from './lib/layout/layout';
  import { rpc } from './lib/rpc';
  import { loadKeyboard } from './lib/commands/preferences';
  import { setConfig } from './lib/settings/config';
  import type { ConfigResult } from './lib/protocol/generated';
  import { installTheme } from './styles/theme';

  // Layout is persisted with `ui.state.set {key:"layout"}` (09 §3, 03 §6.25).
  const layout = createLayoutStore((key, value) =>
    rpc('ui.state.set', { key, value }).catch(() => {}),
  );

  onMount(() => {
    const stopTheme = installTheme();
    loadKeyboard();
    if (isTauri()) void rpc<ConfigResult>('config.get').then(({ config }) => setConfig(config)).catch(() => {});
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
    return () => { unsubscribe(); stopTheme(); };
  });
</script>

<Main {layout} />
