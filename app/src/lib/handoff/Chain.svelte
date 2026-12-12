<script lang="ts">
  // Chain view (08 §8, FR-607): sessions linked by handoffs, e.g. Claude → Codex → Claude.
  import type { HandoffChainResult, HandoffReason } from '../protocol/generated';
  import { AGENT_LABEL } from '../layout/quota';
  import { STATE_LABEL } from '../layout/states';
  import { rpc } from '../rpc';

  let { sessionId, call = rpc, onjump }: {
    sessionId: string; call?: typeof rpc; onjump?: (sessionId: string) => void;
  } = $props();

  const REASON: Record<HandoffReason, string> = {
    manual: 'manual', limit_hit: 'limit hit', task_done: 'task done', resume_back: 'resume back',
  };
  let chain = $state<HandoffChainResult>();
  let error = $state('');

  $effect(() => {
    const id = sessionId;
    let current = true;
    error = '';
    call<HandoffChainResult>('handoff.chain', { sessionId: id })
      .then((result) => { if (current) chain = result; })
      .catch(() => { if (current) error = 'Could not load the handoff chain.'; });
    return () => { current = false; };
  });
</script>

<section class="chain" aria-label="Handoff chain">
  {#if error}
    <p role="alert">{error}</p>
  {:else if chain}
    <ol>
      {#each chain.nodes as node, index (index)}
        {#if index > 0 && chain.edges[index - 1]}
          {@const edge = chain.edges[index - 1]}
          <li class="edge" aria-label={`handed off, ${REASON[edge.reason]}`}>→ <small>{REASON[edge.reason]}</small></li>
        {/if}
        <li class="node">
          {#if onjump}
            <button type="button" onclick={() => onjump?.(node.sessionId)}>
              {AGENT_LABEL[node.agent]} ({node.name})
            </button>
          {:else}
            <span>{AGENT_LABEL[node.agent]} ({node.name})</span>
          {/if}
          <small class="chip">{STATE_LABEL[node.state.state]}</small>
        </li>
      {/each}
    </ol>
  {:else}
    <p>Loading chain…</p>
  {/if}
</section>

<style>
  ol {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .node {
    align-items: center;
    border: 1px solid currentColor;
    border-radius: 0.25rem;
    display: inline-flex;
    gap: 0.375rem;
    padding: 0.25rem 0.5rem;
  }
  .chip {
    opacity: 0.8;
  }
</style>
