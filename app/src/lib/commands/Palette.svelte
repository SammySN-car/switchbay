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
  <label>Search commands and sessions <input bind:this={search} bind:value={query} /></label>
  <ul>
    {#each results as item (item.id)}
      <li><button type="button" onclick={() => run(item)}>{item.label}</button></li>
    {:else}
      <li>No matching commands or sessions.</li>
    {/each}
  </ul>
  <button type="button" onclick={onclose}>Close</button>
</dialog>
<style>
  dialog { width: min(30rem, 90vw); }
  label { display: grid; gap: .3rem; }
  ul { max-height: 45vh; overflow: auto; list-style: none; padding: 0; }
  li button { width: 100%; text-align: start; }
</style>
