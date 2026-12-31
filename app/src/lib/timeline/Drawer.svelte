<script lang="ts">
  import { SOURCE_LABEL } from '../fleet/chip';
  import type { TimelineEvent, TimelineEventKind, SessionTimelineResult } from '../protocol/generated';
  import { rpc } from '../rpc';
  let { sessionId, name, onclose, call = rpc }: {
    sessionId: string; name: string; onclose: () => void; call?: typeof rpc;
  } = $props();
  const kinds: TimelineEventKind[] = [
    'session_start', 'session_end', 'prompt', 'tool_request', 'tool_done', 'tool_failed',
    'approval_requested', 'approval_resolved', 'stop', 'stop_failure', 'notification',
    'state', 'quota', 'handoff', 'osc', 'process', 'note',
  ];
  const label = (kind: string) => kind.replaceAll('_', ' ');
  let selected = $state('');
  let search = $state('');
  let query = $state('');
  let rows = $state<TimelineEvent[]>([]);
  let more = $state(false);
  let loading = $state(false);
  let failed = $state(false);
  let cursor: number | undefined;
  let generation = 0;

  async function load(id: string, kind: string, text: string, append: boolean) {
    const token = ++generation;
    loading = true;
    failed = false;
    if (!append) {
      rows = [];
      cursor = undefined;
      more = false;
    }
    try {
      const result = await call<SessionTimelineResult>('session.timeline', {
        sessionId: id, limit: 100,
        ...(kind ? { kinds: [kind] } : {}),
        ...(text ? { text } : {}),
        ...(append && cursor !== undefined ? { beforeEventId: cursor } : {}),
      });
      if (token !== generation) return;
      const seen = new Set(rows.map((row) => row.eventId));
      rows = [...rows, ...result.events.filter((row) => !seen.has(row.eventId))];
      cursor = result.events.at(-1)?.eventId;
      more = result.hasMore && cursor !== undefined;
    } catch {
      if (token === generation) failed = true;
    } finally {
      if (token === generation) loading = false;
    }
  }

  $effect(() => {
    void load(sessionId, selected, query, false);
    return () => { generation += 1; };
  });
</script>

<aside aria-label="Session timeline">
  <header><h2>Timeline · {name}</h2><button type="button" class="quiet" onclick={onclose}>Close timeline</button></header>
  <form onsubmit={(event) => { event.preventDefault(); query = search.trim(); }}>
    <label>Event kind
      <select bind:value={selected}>
        <option value="">All events</option>
        {#each kinds as kind}<option value={kind}>{label(kind)}</option>{/each}
      </select>
    </label>
    <label>Search summaries <input type="search" bind:value={search} /></label>
    <button type="submit">Search</button>
    <button type="button" disabled={loading} onclick={() => load(sessionId, selected, query, false)}>Refresh</button>
  </form>
  {#if failed}<p role="alert">Could not load the timeline.</p>{/if}
  {#if rows.length}
    <ol aria-label="Timeline events">
      {#each rows as event (event.eventId)}
        <li>
          <time datetime={new Date(event.at).toISOString()}>{new Date(event.at).toLocaleTimeString()}</time>
          <span>{label(event.kind)}</span>
          <details>
            <summary title={`Source: ${SOURCE_LABEL[event.source]}`}>{SOURCE_LABEL[event.source]}</summary>
            <span>Source: {SOURCE_LABEL[event.source]}</span>
          </details>
          <p>{event.summary}</p>
        </li>
      {/each}
    </ol>
  {:else if !failed}<p role="status">{loading ? 'Loading timeline…' : 'No matching events.'}</p>{/if}
  {#if more}
    <button type="button" disabled={loading} onclick={() => load(sessionId, selected, query, true)}>Load older events</button>
  {/if}
</aside>

<style>
  aside { display: grid; gap: var(--sb-space-3); padding: var(--sb-space-4) var(--sb-space-5); border-top: 1px solid var(--sb-border); background: var(--sb-surface); }
  header, form { display: flex; align-items: end; gap: var(--sb-space-3); flex-wrap: wrap; }
  header { align-items: center; }
  h2 { font-size: var(--sb-text); margin: 0 auto 0 0; }
  form label { display: grid; gap: var(--sb-space-1); font-size: var(--sb-text-xs); color: var(--sb-muted); font-weight: 600; }
  ol { list-style: none; margin: 0; padding: 0; max-height: 45vh; overflow: auto; border: 1px solid var(--sb-border); border-radius: var(--sb-radius); background: var(--sb-bg); }
  li { display: grid; grid-template-columns: 5.5rem 9rem auto 1fr; align-items: baseline; gap: var(--sb-space-1) var(--sb-space-3); padding: var(--sb-space-2) var(--sb-space-3); border-bottom: 1px solid var(--sb-border); font-size: var(--sb-text-sm); }
  li:last-child { border-bottom: 0; }
  time { color: var(--sb-muted); font-family: var(--sb-mono); font-size: var(--sb-text-xs); }
  li > span { font-weight: 600; }
  details { display: inline-block; }
  details > summary { font-weight: 400; color: var(--sb-muted); font-size: var(--sb-text-xs); }
  p { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; color: var(--sb-fg); }
</style>
