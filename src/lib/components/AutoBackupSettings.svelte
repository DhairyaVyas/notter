<script lang="ts">
  // Settings → Backup → "Back up every day": a zip of every note once a day in
  // a folder picked with the system's own picker, the newest 10 kept
  // (src-tauri/src/autobackup.rs).
  import { onMount } from 'svelte'
  import { api, listen, type BackupStatus } from '../api'
  import { store } from '../store.svelte'

  let st = $state<BackupStatus | null>(null)
  let busy = $state(false)
  const phone = store.info?.platform === 'android'

  onMount(() => {
    void api.backupStatus().then((s) => (st = s)).catch(() => {})
    let stop: (() => void) | undefined
    void listen<BackupStatus>('backup-status', (s) => (st = s)).then((u) => (stop = u))
    return () => stop?.()
  })

  async function choose() {
    try {
      st = await api.backupChooseFolder()
    } catch (e) {
      store.showError(e)
    }
  }

  async function now() {
    if (busy) return
    busy = true
    try {
      st = await api.backupNow()
      store.notify('Backed up.')
    } catch (e) {
      st = await api.backupStatus().catch(() => st)
      store.showError(e)
    } finally {
      busy = false
    }
  }

  async function toggle(on: boolean) {
    await store.updateSettings({ autoBackup: on })
    if (on && !st?.folder) await choose()
    st = await api.backupStatus().catch(() => st)
  }

  function when(ms: number): string {
    const d = new Date(ms)
    const today = new Date()
    const time = d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
    return d.toDateString() === today.toDateString() ? `today at ${time}` : `${d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' })} at ${time}`
  }
</script>

{#if st?.supported}
  <label class="toggle">
    <input type="checkbox" checked={store.settings?.autoBackup ?? false} onchange={(e) => toggle(e.currentTarget.checked)} />
    <span>Back up every day</span>
  </label>
  <p class="muted">
    A .zip of every note, once a day, in a folder you choose (for example one your cloud drive copies); the newest 10 are
    kept. {phone ? 'On a phone it happens when you open Notter.' : 'It happens while Notter runs, also in the tray.'}
  </p>
  {#if store.settings?.autoBackup || st.folder}
    <p class="muted">
      Folder: <b>{st.folder || 'not chosen yet'}</b>
      {#if st.last}<br />Last backup: {when(st.last)} ({st.file}){/if}
    </p>
    {#if st.error}<p class="error" role="alert">{st.error}</p>{/if}
    <div class="row">
      <button class="secondary small" onclick={choose}>Choose Folder…</button>
      {#if st.folder}<button class="secondary small" disabled={busy} onclick={now}>{busy ? 'Backing up…' : 'Back Up Now'}</button>{/if}
    </div>
  {/if}
{/if}

<style>
  .toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 12px 0 4px;
  }
  .muted {
    margin: 0 0 8px;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }
  .error {
    margin: 0 0 8px;
    color: var(--danger, #d6453d);
    font-size: 0.85rem;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
