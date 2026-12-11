<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import Main from './routes/Main.svelte';
  import { createLayoutStore } from './lib/layout/layout';
  import { rpc } from './lib/rpc';

  // Layout is persisted with `ui.state.set {key:"layout"}` (09 §3, 03 §6.25).
  const layout = createLayoutStore((key, value) =>
    rpc('ui.state.set', { key, value }).catch(() => {}),
  );

  onMount(() => {
    rpc<{ value: unknown }>('ui.state.get', { key: 'layout' })
      .then((r) => {
        if (r.value !== null) layout.restore(r.value);
      })
      .catch(() => {});
    // The focused session gets no toast while the window is in the foreground (09 §9, U-10).
    return layout.subscribe((s) => {
      const sessionId = s.mode === 'focus' ? s.focused : null;
      invoke('notify_set_focus', { sessionId }).catch(() => {});
    });
  });
</script>

<Main {layout} />
