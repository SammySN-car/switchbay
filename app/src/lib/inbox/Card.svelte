<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { AGENT_LABEL } from '../layout/quota';
  import type { Approval, ApprovalOption, ApprovalRespondParams, SessionSummary } from '../protocol/generated';
  import { gestureAt } from './gesture';

  let { approval, session, profileName, now, onrespond, onjump }: {
    approval: Approval;
    session?: SessionSummary;
    profileName?: string;
    now: number;
    onrespond: (params: ApprovalRespondParams) => Promise<void>;
    onjump: (sessionId: string) => void;
  } = $props();

  const options: { option: ApprovalOption; key: string; label: string }[] = [
    { option: 'allow_once', key: 'A', label: 'Allow once' },
    { option: 'allow_session', key: 'S', label: 'Allow for session' },
    { option: 'deny', key: 'D', label: 'Deny' },
    { option: 'deny_with_message', key: 'M', label: 'Deny with message…' },
    { option: 'cancel_turn', key: 'X', label: 'Cancel turn' },
  ];
  type Rule = { toolName?: unknown; ruleContent?: unknown };
  type Suggestion = { type?: unknown; behavior?: unknown; rules?: unknown };

  let card: HTMLElement;
  let messageInput = $state<HTMLTextAreaElement>();
  let armed = $state(false);
  let sending = $state(false);
  let showInput = $state(false);
  let reviewedRule = $state('');
  let composing = $state(false);
  let message = $state('');
  let error = $state('');
  const expired = $derived(approval.status === 'timeout_native'
    || (approval.expiresAt !== undefined && approval.expiresAt <= now));
  const alertOnly = $derived(approval.channel === 'alert_only');
  const pending = $derived(approval.status === 'pending' && !alertOnly && !expired);
  const offered = $derived(options.filter(({ option }) => approval.options?.includes(option)));
  const agent = $derived(AGENT_LABEL[approval.agent] ?? 'Agent');
  const name = $derived(session?.name ?? approval.sessionId ?? 'Session');
  const title = $derived([name, agent, profileName, approval.toolName ?? approval.kind].filter(Boolean).join(' · '));
  const sessionRule = $derived.by(() => {
    const allowed = (approval.suggestions ?? []).find((value) => {
      const s = value as Suggestion | null;
      return s?.type === 'addRules' && s.behavior === 'allow' && Array.isArray(s.rules);
    }) as { rules: Rule[] } | undefined;
    return allowed?.rules.map((item) => {
      const tool = typeof item?.toolName === 'string' ? item.toolName : '';
      const content = typeof item?.ruleContent === 'string' ? item.ruleContent : '';
      return content ? `${tool}(${content})` : tool;
    }).filter(Boolean).join(', ') ?? '';
  });
  const reviewRequired = $derived(sessionRule.includes('*') && reviewedRule !== sessionRule);
  const allowEdits = $derived(approval.channel === 'claude_hook' && !sessionRule
    && ['Edit', 'Write', 'MultiEdit', 'NotebookEdit'].includes(approval.toolName ?? ''));
  const inputSummary = $derived.by(() => {
    if (typeof approval.input !== 'object' || approval.input === null) return '';
    const fields = approval.input as Record<string, unknown>;
    const text = [fields.command, fields.description, fields.file_path, fields.url]
      .filter((field): field is string => typeof field === 'string').join(' · ');
    return text.length > 400 ? `${text.slice(0, 400)}…` : text;
  });
  const expandedInput = $derived.by(() => {
    if (!showInput || approval.input === undefined) return;
    const bytes = new TextEncoder().encode(JSON.stringify(approval.input, null, 2));
    return { text: new TextDecoder().decode(bytes.slice(0, 64 * 1024)), truncated: bytes.length > 64 * 1024 };
  });
  const seconds = $derived(Math.max(0, Math.floor((now - approval.createdAt) / 1000)));

  onMount(() => {
    const timer = window.setTimeout(() => { armed = true; }, 400);
    return () => window.clearTimeout(timer);
  });

  function jump() {
    onjump(approval.sessionId);
  }

  async function act(event: MouseEvent | KeyboardEvent, option: ApprovalOption) {
    const at = gestureAt(event);
    if (at === undefined || !armed || sending || !pending || !approval.options.includes(option)
      || (approval.expiresAt !== undefined && at >= approval.expiresAt)) return;
    if (option === 'allow_session' && reviewRequired) {
      reviewedRule = sessionRule;
      return;
    }
    if (option === 'deny_with_message' && !composing) {
      composing = true;
      await tick();
      messageInput?.focus();
      return;
    }
    const response: ApprovalRespondParams = { approvalId: approval.approvalId, option, gestureAt: at };
    if (option === 'deny_with_message') {
      if ([...message].length > 1000) return;
      response.message = message;
    }
    sending = true;
    error = '';
    try {
      await onrespond(response);
    } catch {
      error = 'Switchbay could not send the decision. Check the request in its pane.';
    } finally {
      sending = false;
    }
  }

  function keys(event: KeyboardEvent) {
    if (event.defaultPrevented || event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
        !(event.target instanceof HTMLElement) || !card.contains(event.target) || !card.contains(document.activeElement) ||
        event.target.matches('textarea,input,select,[contenteditable]')) return;
    const key = event.key.toUpperCase();
    if (key === 'ARROWUP' || key === 'ARROWDOWN') {
      const focusable = Array.from(card.closest('[data-inbox-list]')?.querySelectorAll<HTMLButtonElement>('[data-card-focus]') ?? []);
      const focus = card.querySelector<HTMLButtonElement>('[data-card-focus]');
      const index = focus ? focusable.indexOf(focus) : -1;
      const next = focusable[index + (key === 'ARROWUP' ? -1 : 1)];
      event.preventDefault();
      next?.focus();
      return;
    }
    if (key === 'J') {
      event.preventDefault();
      jump();
    } else if (key === 'E' && approval.input !== undefined && !alertOnly && !expired) {
      event.preventDefault();
      showInput = !showInput;
    } else {
      const action = offered.find((candidate) => candidate.key === key);
      if (action && pending) {
        event.preventDefault();
        void act(event, action.option);
      }
    }
  }
</script>

<svelte:window onkeydown={keys} />

<article bind:this={card} aria-label={title}>
  <header>
    <h3><button type="button" data-card-focus onclick={jump} aria-label={title}>{title}</button></h3>
    <span>{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</span>
  </header>
  {#if expired}
    <p>Switchbay timed out; answer in the pane</p>
    <button type="button" onclick={jump}>Answer in pane</button>
  {:else if alertOnly}
    <p>{agent} is waiting for input in its pane.</p>
    <button type="button" onclick={jump}>Answer in pane</button>
  {:else if pending}
    {#if inputSummary}<p class="summary">{inputSummary}</p>{/if}
    {#if approval.reason}<p>{approval.reason}</p>{/if}
    {#if approval.cwd || session?.worktree || session?.branch}
      <p class="muted">{[approval.cwd ?? session?.worktree?.path, session?.branch].filter(Boolean).join(' · ')}</p>
    {/if}
    {#if approval.expiresAt !== undefined}
      <progress aria-label="Time remaining" max={Math.max(1, approval.expiresAt - approval.createdAt)}
        value={Math.max(0, approval.expiresAt - now)}></progress>
    {/if}
    {#if approval.input !== undefined}
      <button type="button" aria-expanded={showInput} aria-keyshortcuts="E" onclick={() => showInput = !showInput}>
        {showInput ? 'Hide JSON input' : 'Show JSON input'}
      </button>
      {#if expandedInput}
        <pre>{expandedInput.text}</pre>
        {#if expandedInput.truncated}<p>JSON display truncated at 64 KiB.</p>{/if}
      {/if}
    {/if}
    {#if sessionRule && approval.options.includes('allow_session')}
      <p>Session rule <strong>{sessionRule}</strong></p>
      {#if reviewRequired}
        <button type="button" disabled={!armed || sending} onclick={() => reviewedRule = sessionRule}>Review session rule</button>
      {/if}
    {/if}
    <div class="actions">
      {#each offered as action (action.option)}
        {#if action.option !== 'deny_with_message' || !composing}
          <button type="button" aria-keyshortcuts={action.key}
            class:primary={action.option === 'allow_once'}
            class:danger={action.option === 'deny' || action.option === 'deny_with_message' || action.option === 'cancel_turn'}
            disabled={!armed || sending || (action.option === 'allow_session' && reviewRequired)}
            onclick={(event) => act(event, action.option)}>
            {action.option === 'allow_session' && allowEdits ? 'Accept edits for this session' : action.label}
          </button>
        {/if}
      {/each}
      <button type="button" aria-keyshortcuts="J" onclick={jump}>Jump to pane</button>
    </div>
    {#if composing}
      <label>Deny message<textarea bind:this={messageInput} bind:value={message} maxlength="1000"></textarea></label>
      <button type="button" disabled={!armed || sending} onclick={(event) => act(event, 'deny_with_message')}>Send denial</button>
      <button type="button" onclick={() => composing = false}>Cancel message</button>
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
  {/if}
</article>

<style>
  article {
    background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius-lg);
    padding: var(--sb-space-4); overflow-wrap: anywhere; box-shadow: var(--sb-shadow);
  }
  article:focus-within { border-color: var(--sb-accent); outline: 2px solid var(--sb-focus, Highlight); outline-offset: 1px; }
  header, .actions { display: flex; align-items: baseline; gap: var(--sb-space-2); flex-wrap: wrap; }
  header { justify-content: space-between; margin-bottom: var(--sb-space-2); }
  header > span { font-family: var(--sb-mono); color: var(--sb-state-needs); font-size: var(--sb-text-sm); }
  h3 { font-size: var(--sb-text-lg); margin: 0; }
  h3 button { background: transparent; border-color: transparent; padding: 0; min-height: 0; font: inherit; font-weight: 650; text-align: start; }
  h3 button:hover:not(:disabled) { background: transparent; color: var(--sb-accent); }
  p { margin: var(--sb-space-2) 0; }
  .summary { font-family: var(--sb-mono); font-size: var(--sb-text-sm); padding: var(--sb-space-2) var(--sb-space-3); background: var(--sb-bg); border: 1px solid var(--sb-border); border-radius: var(--sb-radius-sm); }
  progress { width: 100%; margin-block: var(--sb-space-2); }
  .actions { margin-top: var(--sb-space-3); }
  label { display: grid; margin: var(--sb-space-2) 0; }
  .muted { color: var(--sb-muted); font-size: var(--sb-text-sm); }
</style>
