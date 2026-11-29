<script lang="ts">
  // Settings → Add-ons: Formulas (KaTeX) and Diagrams (Mermaid), downloaded
  // only when turned on so the app itself stays small (see addons.ts).
  import { onMount } from 'svelte'
  import { api, type AddonStatus } from '../api'
  import { store } from '../store.svelte'
  import Icon from './Icon.svelte'

  const INFO: Record<AddonStatus['id'], { icon: string; text: string; example: string }> = {
    katex: {
      icon: 'sigma',
      text: 'Shows LaTeX formulas as real math: $x^2$ in a line, or $$ … $$ for a formula on its own lines.',
      example: 'Try /formula in a note.',
    },
    mermaid: {
      icon: 'diagram',
      text: 'Draws flowcharts, timelines and other diagrams from Mermaid code blocks (```mermaid).',
      example: 'Try /diagram in a note.',
    },
  }

  let busy = $state<string | null>(null)
  let msg = $state<{ ok: boolean; text: string } | null>(null)
  const list = $derived(store.addons)

  onMount(() => {
    void api
      .addonsStatus()
      .then((st) => (store.addons = st))
      .catch((e) => (msg = { ok: false, text: String(e) }))
  })

  const size = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)} MB` : `${Math.round(n / 1000)} KB`)

  async function run(a: AddonStatus, install: boolean) {
    busy = a.id
    msg = null
    try {
      store.addons = install ? await api.addonInstall(a.id) : await api.addonRemove(a.id)
      msg = { ok: true, text: install ? `${a.name} are on. Open a note to see them.` : `${a.name} removed.` }
    } catch (e) {
      msg = { ok: false, text: e instanceof Error ? e.message : String(e) }
    } finally {
      busy = null
    }
  }
</script>

<section>
  <h3>Formulas and diagrams</h3>
  <p class="muted">
    Optional add-ons that draw formulas and diagrams in your notes. They're downloaded only if you turn them on, so
    the app stays small. Your notes keep the plain text either way, so other apps can still read them.
  </p>
  {#if !list}
    <p class="muted">Checking…</p>
  {:else}
    {#each list as a (a.id)}
      <div class="card">
        <span class="badge-icon"><Icon name={INFO[a.id]?.icon ?? 'puzzle'} size={20} /></span>
        <div class="card-text">
          <b>{a.name}</b>
          <span class="muted small">{INFO[a.id]?.text}</span>
          <span class="muted small">
            {#if a.busy}Downloading… {size(a.done)} of {size(a.size)}
            {:else if a.installed}On · {INFO[a.id]?.example}
            {:else}Off · {size(a.size)} download{/if}
          </span>
          {#if a.busy}
            <div class="bar-track"><div class="bar-fill" style:width="{Math.round((100 * a.done) / Math.max(1, a.size))}%"></div></div>
          {/if}
        </div>
        {#if a.installed}
          <button class="secondary small" disabled={!!busy || a.busy} onclick={() => run(a, false)}>{busy === a.id ? 'Removing…' : 'Remove'}</button>
        {:else}
          <button class="primary small" disabled={!!busy || a.busy} onclick={() => run(a, true)}>{a.busy || busy === a.id ? 'Downloading…' : 'Install'}</button>
        {/if}
      </div>
      {#if a.error && !a.busy}<p class="err">{a.error}</p>{/if}
    {/each}
  {/if}
  {#if msg}<p class={msg.ok ? 'ok' : 'err'} role="status">{msg.text}</p>{/if}
  <p class="muted fine">
    Formulas use KaTeX {list?.find((a) => a.id === 'katex')?.version ?? ''}, diagrams use Mermaid
    {list?.find((a) => a.id === 'mermaid')?.version ?? ''} (both MIT licence). Each file is checked against a
    fingerprint built into Notter before it's used.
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

  .small {
    margin: 0;
    font-size: 0.8rem;
  }

  .fine {
    margin-top: 14px;
    font-size: 0.78rem;
  }

  .card {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 8px;
    padding: 12px;
    border-radius: 12px;
    background: var(--field);
  }

  .badge-icon {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent);
    flex-shrink: 0;
  }

  .card-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 0.9rem;
  }

  .bar-track {
    height: 4px;
    margin-top: 6px;
    border-radius: 2px;
    background: var(--surface);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
    transition: width 300ms ease;
  }

  .ok,
  .err {
    margin: 8px 0 0;
    font-size: 0.85rem;
  }

  .ok {
    color: var(--text-muted);
  }

  .err {
    color: var(--danger);
    user-select: text;
  }
</style>
