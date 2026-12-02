<script lang="ts">
  // Password prompts for locked notes: create the password, enter it, or change it.
  // Stays open with the error shown until the action succeeds or is cancelled.
  import { tick } from 'svelte'
  import { store } from '../store.svelte'
  import { MIN_PASSWORD, passwordStrength } from '../locked'
  import Icon from './Icon.svelte'

  const req = $derived(store.passwordDialog)
  let password = $state('')
  let newPassword = $state('')
  let confirmPw = $state('')
  let hint = $state('')
  let error = $state<string | null>(null)
  let busy = $state(false)
  let showHint = $state(false)
  let first: HTMLInputElement | undefined = $state()

  // How hard the new password is to guess (creating or changing it).
  const fresh = $derived(req?.mode === 'create' ? password : req?.mode === 'change' ? newPassword : '')
  const strength = $derived(passwordStrength(fresh))

  $effect(() => {
    if (!req) return
    password = ''
    newPassword = ''
    confirmPw = ''
    hint = ''
    error = null
    showHint = false
    void tick().then(() => first?.focus())
  })

  function cancel() {
    const r = store.passwordDialog
    store.passwordDialog = null
    r?.resolve(false)
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault()
    const r = req
    if (!r || busy) return
    error = null
    if (r.mode === 'create') {
      if ([...password].length < MIN_PASSWORD) return void (error = `Use at least ${MIN_PASSWORD} characters.`)
      if (password !== confirmPw) return void (error = "The passwords don't match.")
    }
    if (r.mode === 'change') {
      if ([...newPassword].length < MIN_PASSWORD)
        return void (error = `Use at least ${MIN_PASSWORD} characters for the new password.`)
      if (newPassword !== confirmPw) return void (error = "The new passwords don't match.")
    }
    busy = true
    try {
      const err = await r.submit({ password, newPassword, hint: hint.trim() })
      if (err) {
        error = err
        void tick().then(() => first?.select())
      } else {
        store.passwordDialog = null
        r.resolve(true)
      }
    } catch (e2) {
      error = String(e2)
    } finally {
      busy = false
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && req && cancel()} />

{#snippet meter()}
  {#if fresh}
    <div class="meter" aria-live="polite">
      <div class="bars" aria-hidden="true">
        {#each [1, 2, 3] as i (i)}<span class:on={strength.score >= i} class="s{strength.score}"></span>{/each}
      </div>
      <span class="label">{strength.label}</span>
    </div>
  {/if}
{/snippet}

{#if req}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={cancel}></div>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="pw-title">
    <form onsubmit={submit}>
      <div class="lock-icon"><Icon name="lock" size={22} /></div>
      <h3 id="pw-title">{req.title}</h3>
      {#if req.message}<p class="msg">{req.message}</p>{/if}

      {#if req.mode === 'create'}
        <input bind:this={first} type="password" bind:value={password} placeholder="Password (at least {MIN_PASSWORD} characters)" aria-label="Password" autocomplete="new-password" />
        {@render meter()}
        <input type="password" bind:value={confirmPw} placeholder="Repeat password" aria-label="Repeat password" autocomplete="new-password" />
        <input type="text" bind:value={hint} placeholder="Hint (optional, shown when you forget)" aria-label="Hint" />
        <p class="warn">If you forget this password, your locked notes can't be opened. Nobody can recover them, not even with a backup.</p>
      {:else if req.mode === 'change'}
        <input bind:this={first} type="password" bind:value={password} placeholder="Current password" aria-label="Current password" autocomplete="current-password" />
        <input type="password" bind:value={newPassword} placeholder="New password (at least {MIN_PASSWORD} characters)" aria-label="New password" autocomplete="new-password" />
        {@render meter()}
        <input type="password" bind:value={confirmPw} placeholder="Repeat new password" aria-label="Repeat new password" autocomplete="new-password" />
        <input type="text" bind:value={hint} placeholder="Hint (optional)" aria-label="Hint" />
      {:else}
        <input bind:this={first} type="password" bind:value={password} placeholder="Password" aria-label="Password" autocomplete="current-password" />
        {#if req.hint}
          {#if showHint}
            <p class="hint">Hint: {req.hint}</p>
          {:else}
            <button type="button" class="link-btn hint-btn" onclick={() => (showHint = true)}>Show hint</button>
          {/if}
        {/if}
      {/if}

      {#if error}<p class="err" role="alert">{error}</p>{/if}

      <div class="actions">
        <button type="button" class="secondary" onclick={cancel}>Cancel</button>
        <button type="submit" class="primary" disabled={busy}>{busy ? 'Please wait…' : req.confirm}</button>
      </div>
    </form>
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
    width: min(380px, calc(100vw - 32px));
    padding: 22px 22px 18px;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
  }

  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .lock-icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    margin: 0 auto 4px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
  }

  h3 {
    margin: 0;
    text-align: center;
    font-size: 1.05rem;
  }

  .msg {
    margin: 0 0 4px;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.86rem;
    line-height: 1.45;
  }

  input {
    width: 100%;
  }

  .warn {
    margin: 2px 0 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--accent-soft);
    font-size: 0.8rem;
    line-height: 1.45;
  }

  .hint {
    margin: 0;
    font-size: 0.85rem;
    color: var(--text-muted);
  }

  .hint-btn {
    align-self: flex-start;
    font-size: 0.82rem;
  }

  .err {
    margin: 0;
    color: var(--danger);
    font-size: 0.85rem;
  }

  .meter {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: -2px 0 2px;
    font-size: 0.8rem;
    color: var(--text-muted);
  }

  .bars {
    display: flex;
    gap: 3px;
    flex: none;
  }

  .bars span {
    width: 22px;
    height: 4px;
    border-radius: 2px;
    background: var(--border);
  }

  .bars span.on.s1 {
    background: var(--danger);
  }

  .bars span.on.s2 {
    background: #d9a400;
  }

  .bars span.on.s3 {
    background: var(--accent);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 8px;
  }
</style>
