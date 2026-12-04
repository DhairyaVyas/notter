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
    Lock a note from its ••• menu ({store.info?.platform === 'android' ? 'or press and hold it in the list' : `or ${isMac ? '⌘/' : 'Ctrl+/'} → Lock Note`}). Its text, pictures and files are encrypted on
    disk and in sync, so other programs, AI apps and anyone with your files see only a short title (just “Locked note” for
    a note of one line). One password opens all locked notes.
  </p>

  {#if !st?.hasPassword}
    <p class="muted">No password yet. You'll create one the first time you lock a note.</p>
  {:else}
    <div class="status">
      <span class="dot" class:open={st.unlocked}></span>
      {st.unlocked ? 'Unlocked: locked notes open without the password right now.' : 'Locked: the password is needed to open locked notes.'}
    </div>
    <p class="muted">Locked notes lock again by themselves after 15 minutes without use, and when the app closes.</p>
    {#if st.unlocked && st.otherPassword}
      <p class="suggest" role="note">
        Some locked notes use a different password, maybe one changed on another device. They stay locked until you
        enter that password. To make it this device's password too, choose Lock Now and unlock with it.
      </p>
    {/if}
    {#if st.shortPassword}
      <p class="suggest" role="note">
        Your password is shorter than 8 characters, which makes it easier to guess. It keeps working, but a longer one is
        safer: choose Change Password… below.
      </p>
    {/if}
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

  .suggest {
    margin: 0 0 10px;
    padding: 8px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    font-size: 0.85rem;
    line-height: 1.5;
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
