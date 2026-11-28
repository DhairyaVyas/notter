<script lang="ts">
  // Settings → Locked Notes.
  import { onMount } from 'svelte'
  import { api } from '../api'
  import { store } from '../store.svelte'

  onMount(() => {
    void api
      .lockStatus()
      .then((s) => (store.lockStatus = s))
      .catch(() => {})
  })

  const st = $derived(store.lockStatus)
  const isMac = $derived(store.info?.platform === 'macos')
</script>

<section>
  <h3>Locked notes</h3>
  <p class="muted">
    Lock a note from its ••• menu (or {isMac ? '⌘/' : 'Ctrl+/'} → Lock Note). Its text is encrypted on disk and in sync, so
    other programs, AI apps and anyone with your files see only the title. One password opens all locked notes.
  </p>

  {#if !st?.hasPassword}
    <p class="muted">No password yet. You'll create one the first time you lock a note.</p>
  {:else}
    <div class="status">
      <span class="dot" class:open={st.unlocked}></span>
      {st.unlocked ? 'Unlocked: locked notes open without the password right now.' : 'Locked: the password is needed to open locked notes.'}
    </div>
    <p class="muted">Locked notes lock again by themselves after 15 minutes without use, and when the app closes.</p>
    <div class="row">
      {#if st.unlocked}<button class="secondary small" onclick={() => store.lockNow()}>Lock Now</button>{/if}
      <button class="secondary small" onclick={() => store.changeLockPassword()}>Change Password…</button>
    </div>
  {/if}

  <p class="warn">
    There is no way to recover a forgotten password: not by us, not from a backup. Use a hint, or keep the password in a
    password manager.
  </p>
</section>

<style>
  section {
    padding: 14px 0;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 0.95rem;
  }

  .muted {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 0 8px;
    font-size: 0.9rem;
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-muted);
  }

  .dot.open {
    background: var(--accent);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }

  .warn {
    margin: 8px 0 0;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--accent-soft);
    font-size: 0.83rem;
    line-height: 1.5;
  }
</style>
