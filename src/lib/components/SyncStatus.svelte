<script lang="ts">
  import { onMount } from 'svelte'
  import { call, listen } from '../api'
  import { store } from '../store.svelte'
  import { syncAsk } from '../syncAsk.svelte'
  import type { SyncStatusInfo as SyncState } from '../syncQuestion'
  import Icon from './Icon.svelte'

  let status = $state<SyncState>({ state: 'off', message: null, lastSync: null })

  onMount(() => {
    call<SyncState>('sync_status')
      .then((s) => (status = s))
      .catch(() => {})
    let off: (() => void) | undefined
    listen<SyncState>('sync-status', (s) => (status = s)).then((u) => (off = u))
    return () => off?.()
  })

  const label = $derived(
    {
      off: 'Sync off',
      idle: 'Synced',
      syncing: 'Syncing…',
      offline: 'Offline',
      error: 'Sync error',
      waiting: 'Needs your answer',
    }[status.state],
  )

  const icon = $derived(status.state === 'off' || status.state === 'offline' ? 'cloud-off' : status.state === 'syncing' ? 'sync' : 'cloud')

  const title = $derived(
    status.message ??
      (status.lastSync ? `Last synced ${new Date(status.lastSync).toLocaleTimeString()}` : 'Set up sync in Settings'),
  )

  function click() {
    if (status.question) {
      // "Sync wants to delete N notes": answer it.
      syncAsk.open = true
    } else if (status.state === 'error' || status.state === 'off' || status.state === 'offline') {
      store.settingsOpen = true
      if (status.state === 'error' && status.message) store.notify(status.message)
    } else {
      call('sync_now').catch((e) => store.showError(e))
    }
  }
</script>

<button class="status {status.state}" onclick={click} {title} aria-label="{label}. {title}">
  <span class="glyph" class:spin={status.state === 'syncing'}><Icon name={icon} size={16} /></span>
  <span>{label}</span>
</button>

<style>
  .status {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--text-muted);
    font: inherit;
    font-size: 0.8rem;
    cursor: pointer;
  }

  .status:hover {
    background: var(--hover);
  }

  .status.error,
  .status.waiting {
    color: var(--danger);
  }

  .status.idle .glyph {
    color: var(--accent);
  }

  .glyph {
    display: inline-flex;
  }

  .spin {
    animation: spin 1.1s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
</style>
