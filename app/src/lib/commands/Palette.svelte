<script lang="ts">
  import { onMount } from 'svelte';
  import { matchesCommand, type Command } from './commands';
  let { items, onclose }: { items: Command[]; onclose: () => void } = $props();
  let dialog: HTMLDialogElement;
  let search: HTMLInputElement;
  let query = $state('');
  const results = $derived(items.filter((item) => matchesCommand(item.label, query)));
  onMount(() => {
    const previous = document.activeElement;
    if (typeof dialog.showModal === 'function') dialog.showModal();
    else dialog.open = true;
    search.focus();
    return () => { if (previous instanceof HTMLElement) previous.focus(); };
  });
  function run(command: Command) {
    onclose();
    command.run();
  }
  function keys(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      onclose();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      const buttons = [...dialog.querySelectorAll<HTMLButtonElement>('li button')];
      const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
      event.preventDefault();
      const offset = event.key === 'ArrowDown' ? 1 : -1;
      buttons[index + offset]?.focus();
      if (index === 0 && offset === -1) search.focus();
    } else if (event.key === 'Enter' && event.target === search && results[0]) {
      event.preventDefault();
      run(results[0]);
    }
  }
</script>
<dialog bind:this={dialog} aria-label="Command palette" onkeydown={keys} oncancel={onclose}>
  <label class="q"><span class="visually-hidden">Search commands and sessions</span>
    <input bind:this={search} bind:value={query} placeholder="Search commands and sessions…" autocomplete="off" /></label>
  <ul>
    {#each results as item (item.id)}
      <li><button type="button" onclick={() => run(item)}>{item.label}</button></li>
    {:else}
      <li class="none">No matching commands or sessions.</li>
    {/each}
  </ul>
  <footer><span>↑ ↓ to move · Enter to run · Esc to close</span><button type="button" class="quiet" onclick={onclose}>Close</button></footer>
</dialog>
<style>
  dialog { width: min(34rem, 92vw); padding: 0; overflow: hidden; }
  .q { display: block; padding: var(--sb-space-3); border-bottom: 1px solid var(--sb-border); }
  .q input { width: 100%; min-height: 2.4rem; font-size: var(--sb-text-lg, 1.1rem); background: transparent; border-color: transparent; padding-inline: var(--sb-space-2); }
  .q input:focus-visible { outline: none; box-shadow: none; }
  ul { max-height: 50vh; overflow: auto; list-style: none; margin: 0; padding: var(--sb-space-2); display: grid; gap: 1px; }
  li button {
    width: 100%; text-align: start; justify-content: flex-start; background: transparent; border-color: transparent;
    min-height: 2.1rem; font-weight: 500; border-radius: var(--sb-radius-sm);
  }
  li button:hover:not(:disabled), li button:focus-visible { background: var(--sb-surface-3); border-color: transparent; }
  li button:focus-visible { box-shadow: inset 3px 0 0 var(--sb-accent); outline: none; }
  .none { padding: var(--sb-space-4); color: var(--sb-muted); text-align: center; }
  footer { display: flex; align-items: center; justify-content: space-between; padding: var(--sb-space-2) var(--sb-space-3); border-top: 1px solid var(--sb-border); color: var(--sb-muted); font-size: var(--sb-text-xs); }
</style>
