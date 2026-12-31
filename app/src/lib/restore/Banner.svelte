<script lang="ts">
  import type { Readable } from 'svelte/store';
  import type { SessionLaunchResult, SessionSummary } from '../protocol/generated';
  import { gestureAt } from '../inbox/gesture';
  import { rpc } from '../rpc';

  let { sessions, onresume, call = rpc }: {
    sessions: Readable<Record<string, SessionSummary>>; onresume: (session: SessionSummary) => void; call?: typeof rpc;
  } = $props();
  let dismissed = $state<string[]>([]);
  let busy = $state(false);
  let resuming = $state<string>();
  let failures = $state<Record<string, string>>({});
  const key = (session: SessionSummary) => `${session.sessionId}:${session.currentRunId ?? session.exit?.at}`;
  const lost = $derived(Object.values($sessions).filter((session) =>
    !session.live && session.exit?.reason === 'daemon_lost' && !dismissed.includes(key(session))));

  async function resume(event: MouseEvent, selection: SessionSummary[]) {
    if (event.type !== 'click' || gestureAt(event) === undefined || busy) return;
    busy = true;
    try {
      for (const session of selection) {
        const current = $sessions[session.sessionId];
        if (!current?.resumable || current.live || current.exit?.reason !== 'daemon_lost'
          || key(current) !== key(session) || dismissed.includes(key(session))) continue;
        resuming = session.sessionId;
        delete failures[key(session)];
        try {
          const result = await call<SessionLaunchResult>('session.resume', {
            sessionId: session.sessionId, size: { cols: 120, rows: 30 },
          });
          dismissed = [...dismissed, key(session)];
          onresume(result.session);
        } catch {
          failures[key(session)] = `Could not resume ${session.name}.`;
        }
      }
    } finally {
      resuming = undefined;
      busy = false;
    }
  }
</script>

{#if lost.length}
  <section class="notice restore" aria-labelledby="restore-heading">
    <div class="notice-main">
      <h2 id="restore-heading">Restore sessions</h2>
      <p>{lost.length === 1 ? 'One session was' : `${lost.length} sessions were`} running when Switchbay stopped.</p>
    </div>
    <div class="notice-actions">
      {#if lost.some((session) => session.resumable)}
        <button type="button" class="primary" disabled={busy} onclick={(event) => resume(event, lost)}>Resume all</button>
      {/if}
      <button type="button" class="quiet" disabled={busy} onclick={() => dismissed = [...dismissed, ...lost.map(key)]}>Dismiss</button>
    </div>
    <details open={lost.length <= 3}>
      <summary>{lost.length === 1 ? 'Show session' : `Show ${lost.length} sessions`}</summary>
      <ul>
        {#each lost as session (key(session))}
          <li>
            <span>{session.name}</span>
            {#if session.resumable}
              <button type="button" disabled={busy} aria-label={`Resume ${session.name}`}
                onclick={(event) => resume(event, [session])}>{resuming === session.sessionId ? 'Resuming…' : 'Resume'}</button>
            {:else}
              <span class="muted">Native resume unavailable</span>
            {/if}
            {#if failures[key(session)]}<span role="alert">{failures[key(session)]}</span>{/if}
          </li>
        {/each}
      </ul>
    </details>
  </section>
{/if}
