<script lang="ts">
  // "Sync wants to delete N notes. Delete them / Keep my notes": shown when one
  // sync would delete many notes here (see notter-core sync/mod.rs). Until the
  // answer, those notes stay as they are and everything else keeps syncing.
  // Closing it (Esc, a click outside) decides nothing: the sync button then
  // says "Needs your answer" and opens it again.
  import { onMount, tick } from 'svelte'
  import { call, listen } from '../api'
  import { store } from '../store.svelte'
  import { syncAsk } from '../syncAsk.svelte'
  import { questionText, type DeleteQuestion, type SyncStatusInfo } from '../syncQuestion'
  import Icon from './Icon.svelte'

  let question = $state<DeleteQuestion | null>(null)
  let busy = $state(false)
  let keepEl: HTMLButtonElement | undefined = $state()
  /** Questions already answered or put aside here (by token). */
  const seen = new Set<string>()
  const text = $derived(question ? questionText(question) : null)

  function update(s: SyncStatusInfo) {
    question = s.question ?? null
    if (!question) syncAsk.open = false
    else if (!seen.has(question.token)) syncAsk.open = true
  }

  onMount(() => {
    call<SyncStatusInfo>('sync_status')
      .then(update)
      .catch(() => {})
    let off: (() => void) | undefined
    listen<SyncStatusInfo>('sync-status', update).then((u) => (off = u))
    return () => off?.()
  })

  $effect(() => {
    if (syncAsk.open && question) void tick().then(() => keepEl?.focus())
  })

  function later() {
    if (question) seen.add(question.token)
    syncAsk.open = false
  }

  async function answer(remove: boolean) {
    const q = question
    if (!q || busy) return
    busy = true
    try {
      seen.add(q.token)
      const taken = await call<boolean>('sync_answer', { token: q.token, delete: remove })
      syncAsk.open = false
      if (taken) store.notify(remove ? 'Deleting them…' : 'Keeping your notes…')
    } catch (e) {
      store.showError(e)
    } finally {
      busy = false
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && syncAsk.open && later()} />

{#if syncAsk.open && question && text}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={later}></div>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="sync-q-title" aria-describedby="sync-q-why">
    <div class="icon"><Icon name="cloud" size={22} /></div>
    <h3 id="sync-q-title">{text.title}</h3>
    <p id="sync-q-why" class="msg">{text.why}</p>
    {#if text.examples}<p class="msg examples">{text.examples}</p>{/if}
    <dl>
      <dt>Keep my notes</dt>
      <dd>{text.keep}</dd>
      <dt>Delete them</dt>
      <dd>{text.remove}</dd>
    </dl>
    <div class="actions">
      <button class="danger" onclick={() => answer(true)} disabled={busy}>Delete them</button>
      <button class="primary" bind:this={keepEl} onclick={() => answer(false)} disabled={busy}>Keep my notes</button>
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgba(0, 0, 0, 0.3);
  }

  .dialog {
    position: fixed;
    z-index: 61;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(400px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow-y: auto;
    padding: 22px 22px 18px;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
  }

  .icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    margin: 0 auto 8px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
  }

  h3 {
    margin: 0 0 6px;
    text-align: center;
    font-size: 1.05rem;
  }

  .msg {
    margin: 0 0 8px;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.88rem;
    line-height: 1.45;
  }

  .examples {
    overflow-wrap: anywhere;
  }

  dl {
    margin: 10px 0 14px;
    font-size: 0.86rem;
    line-height: 1.4;
  }

  dt {
    font-weight: 600;
  }

  dd {
    margin: 0 0 8px;
    color: var(--text-muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
