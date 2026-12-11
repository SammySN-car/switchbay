<script lang="ts">
  // 09 §2 quota strip placeholder (Q-02 replaces it with bars and reset times).
  import type { Writable } from 'svelte/store';
  import type { QuotaEntry } from '../protocol/generated';
  import { quotaLabel } from './quota';

  let { quota }: { quota: Writable<Record<string, QuotaEntry>> } = $props();
  const labels = $derived(Object.values($quota).map(quotaLabel).sort());
</script>

<div class="quota-strip" role="status" aria-label="Quota">
  Quota:
  {#if labels.length === 0}
    <span class="muted">no data yet</span>
  {:else}
    {labels.join('   ')}
  {/if}
</div>
