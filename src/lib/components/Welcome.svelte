<script lang="ts">
  import { api } from '../api'
  import { store } from '../store.svelte'

  let folder = $state(store.defaultFolder)
  let busy = $state(false)
  let error = $state<string | null>(null)

  async function choose() {
    try {
      // The folder picker remembers the choice for "Start Writing".
      const picked = await api.pickNotesFolder()
      if (picked) folder = picked
    } catch (e) {
      error = String(e)
    }
  }

  async function start() {
    busy = true
    error = null
    try {
      await store.chooseFolder()
    } catch (e) {
      error = String(e)
    } finally {
      busy = false
    }
  }
</script>

<main class="welcome">
  <div class="card">
    <img src="/icon.svg" alt="" width="72" height="72" />
    <h1>Welcome to {store.info?.name ?? 'Notes'}</h1>
    <p>
      Your notes are saved as plain Markdown files in a folder on this computer, so you can always open,
      back up or move them with any other app.
    </p>
    {#if store.info?.canChooseFolder}
      <div class="folder">
        <span class="label">Notes folder</span>
        <code title={folder}>{folder}</code>
        <button class="link-btn" onclick={choose}>Change…</button>
      </div>
    {/if}
    {#if error}<p class="error">{error}</p>{/if}
    <button class="primary big" onclick={start} disabled={busy || !folder}>
      {busy ? 'Opening…' : 'Start Writing'}
    </button>
  </div>
</main>

<style>
  .welcome {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--bg);
  }

  .card {
    width: min(460px, 100%);
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 12px;
    animation: rise 320ms ease-out;
  }

  h1 {
    margin: 8px 0 0;
    font-size: 1.6rem;
    letter-spacing: -0.01em;
  }

  p {
    margin: 0;
    color: var(--text-muted);
    line-height: 1.55;
  }

  .folder {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 12px 0 4px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--field);
    font-size: 0.85rem;
  }

  .label {
    color: var(--text-muted);
    white-space: nowrap;
  }

  code {
    flex: 1;
    min-width: 0;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
  }

  .error {
    color: var(--danger);
  }

  .big {
    margin-top: 10px;
    height: 42px;
    padding: 0 28px;
    font-size: 1rem;
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .card {
      animation: none;
    }
  }
</style>
