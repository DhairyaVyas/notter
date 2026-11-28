<script lang="ts">
  import { appInfo, type AppInfo } from './lib/api'

  let info = $state<AppInfo | null>(null)
  let error = $state<string | null>(null)

  appInfo()
    .then((i) => {
      info = i
      document.title = i.name
    })
    .catch((e) => (error = String(e)))
</script>

<main>
  <div class="mark" aria-hidden="true"></div>
  <h1>{info?.name ?? 'Notes'}</h1>
  {#if info}
    <p class="muted">Version {info.version} · core {info.coreVersion} · {info.platform}</p>
  {:else if error}
    <p class="muted">Could not reach the app core: {error}</p>
  {/if}
</main>

<style>
  main {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.25rem;
    animation: fade-in 240ms ease-out;
  }

  .mark {
    width: 44px;
    height: 44px;
    border-radius: 12px;
    background: var(--accent);
    margin-bottom: 0.75rem;
  }

  h1 {
    margin: 0;
    font-size: 1.6rem;
    font-weight: 700;
    letter-spacing: -0.01em;
  }

  .muted {
    margin: 0;
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  @keyframes fade-in {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    main {
      animation: none;
    }
  }
</style>
