<script lang="ts">
  // 09 §2 sidebar: sessions grouped by repo, glyph + text state, click opens focus layout.
  import type { Writable } from 'svelte/store';
  import type { SessionSummary } from '../protocol/generated';
  import type { LayoutStore } from './layout';
  import { groupSessions } from './sidebar';
  import { NEEDS_YOU_LABEL, STATE_GLYPH, STATE_LABEL } from './states';

  let {
    sessions,
    layout,
    onNewSession = () => {},
  }: {
    sessions: Writable<Record<string, SessionSummary>>;
    layout: LayoutStore;
    onNewSession?: () => void;
  } = $props();

  const groups = $derived(groupSessions(Object.values($sessions)));

  function stateText(s: SessionSummary): string {
    const kind = s.state.needsYouKind ? `: ${NEEDS_YOU_LABEL[s.state.needsYouKind]}` : '';
    return `${STATE_LABEL[s.state.state]}${kind}`;
  }
</script>

<aside class="sidebar" aria-label="Sessions">
  <div class="sidebar-head">
    <h2>Sessions</h2>
    <button type="button" aria-label="New session" onclick={onNewSession}>+</button>
  </div>
  {#if groups.length === 0}
    <p class="muted">No sessions yet.</p>
  {/if}
  {#each groups as group (group.key)}
    {@const open = !$layout.collapsed.includes(group.key)}
    <section>
      <button
        type="button"
        class="group"
        aria-expanded={open}
        onclick={() => layout.toggleGroup(group.key)}
      >
        <span aria-hidden="true">{open ? '▾' : '▸'}</span>
        {group.label}
      </button>
      {#if open}
        <ul>
          {#each group.sessions as s (s.sessionId)}
            <li>
              <button
                type="button"
                class="session state-{s.state.state}"
                aria-current={$layout.mode === 'focus' && $layout.focused === s.sessionId
                  ? 'true'
                  : undefined}
                aria-label="{s.name}, {stateText(s)}"
                title={s.name}
                onclick={() => layout.focusSession(s.sessionId)}
              >
                <span class="glyph" aria-hidden="true">{STATE_GLYPH[s.state.state]}</span>
                <span class="name">{s.name}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/each}
</aside>
