<script lang="ts">
  // Settings → Sync on Android: syncing while Notter is closed (background_sync.rs).
  import { onMount } from 'svelte'
  import { api, type BackgroundSyncStatus } from '../api'
  import { store } from '../store.svelte'

  let status = $state<BackgroundSyncStatus | null>(null)
  let busy = $state(false)

  function check() {
    const asked = api.backgroundSyncStatus()
    asked.then((s) => (status = s)).catch(() => {})
  }

  onMount(() => {
    check()
    // Back from Android's settings.
    const onVisible = () => document.visibilityState === 'visible' && check()
    document.addEventListener('visibilitychange', onVisible)
    return () => document.removeEventListener('visibilitychange', onVisible)
  })

  /** "today at 2:31 PM", "yesterday at 9:05 AM", "7 Dec at 6:00 PM". */
  function lastRunText(ms: number, now = new Date()): string {
    const d = new Date(ms)
    const time = d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
    const yesterday = new Date(now)
    yesterday.setDate(now.getDate() - 1)
    if (d.toDateString() === now.toDateString()) return `today at ${time}`
    if (d.toDateString() === yesterday.toDateString()) return `yesterday at ${time}`
    return `${d.toLocaleDateString([], { day: 'numeric', month: 'short' })} at ${time}`
  }

  async function allow() {
    busy = true
    try {
      status = await api.allowBackgroundSync()
    } catch (e) {
      store.showError(e)
    } finally {
      busy = false
    }
  }
</script>

{#if status?.supported}
  <section>
    <h3>While Notter is closed</h3>
    <p class="muted">
      Your phone syncs about every 30 minutes, so notes and reminders from your other devices arrive without opening
      Notter. Android picks the exact times.
    </p>
    <p class="last" role="status">
      Last background sync:
      {#if status.lastRun}
        {lastRunText(status.lastRun)}, {status.ran ? status.message : `it didn't sync (${status.message})`}
      {:else}
        not yet
      {/if}
    </p>
    {#if !status.scheduled}
      <p class="error">It isn't set up on this phone yet: tap <b>Save &amp; Sync</b> above.</p>
    {/if}
    {#if status.unrestricted}
      <p class="muted">Android lets it run (battery use: Unrestricted).</p>
    {:else}
      <p class="error">Android may hold it back for hours to save battery.</p>
      <div class="row">
        <button class="secondary small" onclick={allow} disabled={busy}>Allow Background Sync</button>
      </div>
    {/if}
  </section>
{/if}

<style>
  section {
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
  }

  h3 {
    margin: 0 0 8px;
    font-size: 0.95rem;
  }

  .muted,
  .last,
  .error {
    margin: 8px 0 0;
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .muted {
    color: var(--text-muted);
  }

  .error {
    color: var(--danger);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }
</style>
