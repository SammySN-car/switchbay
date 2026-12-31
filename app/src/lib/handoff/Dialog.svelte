<script lang="ts">
  import { onMount } from 'svelte';
  import type { AgentInfo, AgentsListResult, Handoff, HandoffGetResult, HandoffLaunchResult, HandoffPreviewResult, HandoffReason, HandoffResult, Profile, ProfileListResult, SessionSummary } from '../protocol/generated';
  import { rpc } from '../rpc';

  let { source, reason = 'manual', quota = {}, onclose, onlaunch, call = rpc }: {
    source: SessionSummary; reason?: HandoffReason; onclose: () => void;
    quota?: Record<string, import('../protocol/generated').QuotaEntry>;
    onlaunch: (session: SessionSummary) => void; call?: typeof rpc;
  } = $props();
  const order = ['claude', 'codex', 'agy', 'gemini', 'generic'];
  const idOf = (agent: AgentInfo) => agent.presetId ? `${agent.agent}:${agent.presetId}` : agent.agent;
  let dialog: HTMLDialogElement;
  let targets = $state<AgentInfo[]>([]);
  let profiles = $state<Profile[]>([]);
  let selection = $state('');
  let profile = $state('prf_default');
  let handoff = $state<Handoff>();
  let preview = $state('');
  let prompt = $state('');
  let note = $state('');
  let confirmDirty = $state(false);
  let askSummary = $state(false);
  let summaryPrompt = $state('Please write a handoff summary for another coding agent who will continue this task: the goal, what is done, what is left, the next concrete step, and any decisions or pitfalls. Reply with the summary only.');
  let summaryText = $state('');
  let includeSummary = $state(true);
  let busy = $state(false);
  let error = $state('');
  let alive = true;
  let launched = false;
  let ownedId: string | undefined;
  const target = $derived(targets.find((entry) => idOf(entry) === selection));
  const manualSummary = $derived(source.capabilities.handoffLastMessage === 'none');
  const awaiting = $derived(handoff?.status === 'awaiting_summary');
  const punctuation = " .,:;/\\-_()[]'?!@#+=*~";
  const validPrompt = $derived(prompt.trim() !== '' && !prompt.trimStart().startsWith('-') &&
    [...prompt].length <= 1000 && [...prompt].every((c) => /^[\p{L}\p{N}]$/u.test(c) || punctuation.includes(c)));

  function cancelDraft(id: string) {
    return call('handoff.cancel', { handoffId: id });
  }

  async function prepare() {
    if (!target) return;
    busy = true;
    error = '';
    confirmDirty = false;
    try {
      if (ownedId) {
        await cancelDraft(ownedId);
        ownedId = undefined;
        handoff = undefined;
      }
      const result = await call<HandoffPreviewResult>('handoff.prepare', {
        sourceSessionId: source.sessionId, targetAgent: target.agent, targetPresetId: target.presetId,
        targetProfileId: target.agent === 'agy' ? 'prf_default' : profile, reason,
      });
      if (!alive) { await cancelDraft(result.handoff.handoffId); return; }
      ownedId = result.handoff.handoffId;
      handoff = result.handoff;
      prompt = handoff.launchPrompt;
      preview = result.preview;
    } catch {
      error = 'Could not prepare the handoff.';
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    const previous = document.activeElement;
    if (typeof dialog.showModal === 'function') dialog.showModal();
    else dialog.open = true;
    busy = true;
    void Promise.all([call<AgentsListResult>('agents.list'), call<ProfileListResult>('profile.list')])
      .then(([agents, result]) => {
        if (!alive) return;
        profiles = result.profiles;
        const usage = (agent: AgentInfo) => {
          const windows = quota[`${agent.agent}:prf_default`]?.windows;
          return windows?.length ? Math.max(...windows.map((window) => window.usedPercent)) : 80;
        };
        targets = agents.agents.filter((entry) => entry.supported === 'yes' || entry.supported === 'degraded')
          .sort((a, b) => Number(a.agent === source.agent) - Number(b.agent === source.agent)
            || (reason === 'limit_hit' ? usage(a) - usage(b) : 0)
            || order.indexOf(a.agent) - order.indexOf(b.agent));
        selection = targets[0] ? idOf(targets[0]) : '';
        return prepare();
      }).catch(() => { error = 'Could not load handoff choices.'; }).finally(() => { busy = false; });
    return () => {
      alive = false;
      if (ownedId && !launched) void cancelDraft(ownedId).catch(() => {});
      if (previous instanceof HTMLElement) previous.focus();
    };
  });

  async function update() {
    if (!handoff || !validPrompt) return false;
    const result = await call<HandoffPreviewResult>('handoff.update', {
      handoffId: handoff.handoffId, launchPrompt: prompt, userNote: note, includeSummary,
      ...(manualSummary && askSummary ? { summaryText } : {}),
    });
    handoff = result.handoff;
    preview = result.preview;
    return true;
  }

  async function refresh() {
    busy = true;
    try {
      const current = await call<HandoffGetResult>('handoff.get', { handoffId: ownedId });
      handoff = current.handoff;
      if (!awaiting) await update();
    } catch {
      error = 'Could not refresh the handoff preview.';
    } finally {
      busy = false;
    }
  }

  $effect(() => {
    if (!awaiting || busy) return;
    const timer = window.setTimeout(() => void refresh(), 1500);
    return () => window.clearTimeout(timer);
  });

  async function requestSummary(event: MouseEvent) {
    if (!event.isTrusted || event.type !== 'click' || !handoff || busy || awaiting || !summaryPrompt.trim()) return;
    busy = true;
    try {
      const result = await call<HandoffResult>('handoff.requestSummary', { handoffId: handoff.handoffId, promptText: summaryPrompt });
      handoff = result.handoff;
    } catch {
      error = 'Could not send the summary request to the source pane.';
    } finally {
      busy = false;
    }
  }

  async function launch(event: MouseEvent) {
    if (!event.isTrusted || event.type !== 'click' || !handoff || busy || awaiting || !validPrompt ||
        (handoff.dirtyCount > 0 && !confirmDirty)) return;
    busy = true;
    error = '';
    try {
      if (!await update()) return;
      const result = await call<HandoffLaunchResult>('handoff.launch', {
        handoffId: handoff.handoffId, confirmDirty, size: { cols: 120, rows: 30 },
      });
      launched = true;
      onlaunch(result.targetSession);
    } catch {
      confirmDirty = false;
      await refresh();
      error = 'Could not launch the handoff. Review the current draft and worktree changes.';
    } finally {
      busy = false;
    }
  }

  async function cancel() {
    if (busy) return;
    busy = true;
    try {
      if (ownedId) await cancelDraft(ownedId);
      ownedId = undefined;
      onclose();
    } catch {
      error = 'Could not cancel the draft. Retry when the daemon is connected.';
    } finally {
      busy = false;
    }
  }
</script>

<dialog bind:this={dialog} aria-labelledby="handoff-title" oncancel={(event) => { event.preventDefault(); void cancel(); }}>
  <header class="dlg-head"><h2 id="handoff-title">Hand off {source.name}</h2><p>Pick where the work continues. Nothing is sent until you launch.</p></header>
  <div class="row">
  <label>Target agent
    <select bind:value={selection} onchange={prepare} disabled={busy || awaiting}>
      {#each targets as entry (idOf(entry))}<option value={idOf(entry)}>{entry.displayName} {entry.version ?? ''}</option>{/each}
    </select>
  </label>
  <label>Target profile
    <select bind:value={profile} onchange={prepare} disabled={busy || awaiting || target?.agent === 'agy'}>
      <option value="prf_default">Default</option>
      {#if target?.agent !== 'agy'}
        {#each profiles.filter((item) => item.profileId !== 'prf_default') as item (item.profileId)}
          <option value={item.profileId}>{item.name}</option>
        {/each}
      {/if}
    </select>
  </label>
  </div>
  {#if handoff}
    <p class="where">{handoff.worktreePath}{handoff.branch ? ` · ${handoff.branch}` : ''}</p>
    {#if handoff.dirtyCount > 0}
      <label class="check"><input type="checkbox" bind:checked={confirmDirty} /> {handoff.dirtyCount} uncommitted changes will be visible to {target?.displayName} as-is</label>
    {/if}
    <label class="check"><input type="checkbox" bind:checked={askSummary} /> Ask the source agent to write a summary first</label>
    {#if askSummary}
      <label>Summary request<textarea bind:value={summaryPrompt} maxlength="8000"></textarea></label>
      <button type="button" onclick={requestSummary} disabled={busy || awaiting || !source.live}>Send summary request</button>
      {#if manualSummary}
        <label>Copy the agent’s reply into this box<textarea bind:value={summaryText}></textarea></label>
      {/if}
      <label class="check"><input type="checkbox" bind:checked={includeSummary} /> Include summary</label>
    {/if}
    {#if awaiting}<p role="status">Waiting for the source agent’s summary…</p>{/if}
    {#if handoff.error}<p role="status">{handoff.error}</p>{/if}
    <label>Note for the next agent<textarea bind:value={note} maxlength="2048"></textarea></label>
    <label>Launch prompt<textarea bind:value={prompt} aria-invalid={!validPrompt}></textarea></label>
    {#if !validPrompt}<p role="status">Use 1–1000 characters with letters, numbers, spaces and safe punctuation. Start with text.</p>{/if}
    <button type="button" disabled={busy || awaiting || !validPrompt} onclick={refresh}>Refresh preview</button>
    <textarea class="preview" aria-label="Handoff preview" readonly rows="8" value={preview}></textarea>
  {/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <footer>
    <button type="button" class="quiet" disabled={busy} onclick={cancel}>Cancel</button>
    <button type="button" class="primary" disabled={!handoff || busy || awaiting || !validPrompt || (handoff.dirtyCount > 0 && !confirmDirty)} onclick={launch}>Launch handoff</button>
  </footer>
</dialog>

<style>
  dialog { width: min(40rem, 92vw); max-height: 92vh; }
  dialog[open] { display: grid; gap: var(--sb-space-4); }
  .dlg-head { display: grid; gap: 2px; padding-block-end: var(--sb-space-3); border-bottom: 1px solid var(--sb-border); }
  .dlg-head h2 { margin: 0; font-size: 1.2rem; }
  .dlg-head p { margin: 0; color: var(--sb-muted); font-size: var(--sb-text-sm); }
  .row { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--sb-space-4); }
  label { display: grid; gap: var(--sb-space-1); margin: 0; font-size: var(--sb-text-sm); color: var(--sb-muted); font-weight: 600; }
  label.check { display: flex; align-items: center; gap: var(--sb-space-2); color: var(--sb-fg); font-weight: 400; }
  textarea { display: block; width: 100%; color: var(--sb-fg); }
  p { margin: 0; }
  .where { font-family: var(--sb-mono); font-size: var(--sb-text-xs); color: var(--sb-muted); padding: var(--sb-space-2) var(--sb-space-3); background: var(--sb-surface); border: 1px solid var(--sb-border); border-radius: var(--sb-radius-sm); overflow-wrap: anywhere; }
  .preview { display: block; inline-size: 100%; max-block-size: 14rem; font-family: var(--sb-mono); font-size: var(--sb-text-xs); }
  footer { display: flex; justify-content: flex-end; gap: var(--sb-space-2); padding-block-start: var(--sb-space-3); border-top: 1px solid var(--sb-border); }
</style>
