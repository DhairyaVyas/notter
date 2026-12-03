<script lang="ts">
  // Context menu, dialogs, the "Move to" picker and toasts. One instance lives in App.
  import { tick } from 'svelte'
  import { store, folderName, type FolderNode } from '../store.svelte'
  import Icon from './Icon.svelte'
  import { installsItself, updateLater, updateNow } from '../updates.svelte'

  // ---- context menu -------------------------------------------------------
  let menuEl: HTMLDivElement | undefined = $state()
  let menuPos = $state({ x: 0, y: 0 })

  $effect(() => {
    const m = store.menu
    if (!m) return
    menuPos = { x: m.x, y: m.y }
    void tick().then(() => {
      if (!menuEl) return
      const r = menuEl.getBoundingClientRect()
      menuPos = {
        x: Math.min(m.x, window.innerWidth - r.width - 8),
        y: Math.max(8, Math.min(m.above ? m.y - r.height : m.y, window.innerHeight - r.height - 8)),
      }
      ;(menuEl.querySelector('button:not([disabled])') as HTMLElement | null)?.focus()
    })
  })

  function menuKey(e: KeyboardEvent) {
    const buttons = [...(menuEl?.querySelectorAll('button:not([disabled])') ?? [])] as HTMLElement[]
    const i = buttons.indexOf(document.activeElement as HTMLElement)
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      buttons[(i + 1) % buttons.length]?.focus()
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      buttons[(i - 1 + buttons.length) % buttons.length]?.focus()
    } else if (e.key === 'Escape') {
      store.menu = null
    }
  }

  // ---- dialog ---------------------------------------------------------------
  let value = $state('')
  let inputEl: HTMLInputElement | undefined = $state()
  let confirmEl: HTMLButtonElement | undefined = $state()

  $effect(() => {
    const d = store.dialog
    if (!d) return
    value = d.input ?? ''
    void tick().then(() => {
      if (inputEl) {
        inputEl.focus()
        inputEl.select()
      } else confirmEl?.focus()
    })
  })

  function finish(ok: boolean) {
    const d = store.dialog
    if (!d) return
    store.dialog = null
    d.resolve(ok ? (d.input !== undefined ? value : '') : null)
  }

  // ---- move picker -------------------------------------------------------------
  const movingIds = $derived(store.moveTarget === null ? [] : Array.isArray(store.moveTarget) ? store.moveTarget : [store.moveTarget])
  const moving = $derived(movingIds.length ? (store.notes.get(movingIds[0]) ?? null) : null)
  const movingTitle = $derived(movingIds.length > 1 ? `${movingIds.length} notes` : `“${moving?.title || 'New Note'}”`)

  function flat(nodes: FolderNode[], out: FolderNode[] = []): FolderNode[] {
    for (const n of nodes) {
      out.push(n)
      flat(n.children, out)
    }
    return out
  }

  function moveTo(folder: string) {
    const ids = movingIds
    store.moveTarget = null
    if (ids.length) void store.moveNotes(ids, folder)
    // Phones: the ticked notes have gone where they were sent.
    if (store.selecting) store.clearMulti()
  }

  // ---- folder move picker ----------------------------------------------------------
  const folderMoving = $derived(store.folderMoveTarget)
  const folderParent = $derived(folderMoving?.includes('/') ? folderMoving.slice(0, folderMoving.lastIndexOf('/')) : '')
  /** Folders it can go into: not itself or anything inside it. */
  const folderTargets = $derived(
    folderMoving ? flat(store.tree).filter((f) => f.path !== folderMoving && !f.path.startsWith(folderMoving + '/')) : [],
  )

  function moveFolderTo(parent: string) {
    // Read before the picker closes: closing it empties `folderParent`.
    const path = store.folderMoveTarget
    const from = folderParent
    store.folderMoveTarget = null
    if (path && parent !== from) void store.moveFolder(path, parent)
  }

  // ---- toast --------------------------------------------------------------------
  let toastVisible = $state(false)
  let toastTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => {
    if (!store.toast) return
    void store.toast.seq
    toastVisible = true
    clearTimeout(toastTimer)
    toastTimer = setTimeout(() => (toastVisible = false), 3200)
  })
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === 'Escape') {
      if (store.dialog) finish(false)
      else if (store.moveTarget) store.moveTarget = null
      else if (store.folderMoveTarget) store.folderMoveTarget = null
    }
  }}
/>

{#if store.menu}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim clear" onclick={() => (store.menu = null)} oncontextmenu={(e) => { e.preventDefault(); store.menu = null }}></div>
  <div class="menu" bind:this={menuEl} style:left="{menuPos.x}px" style:top="{menuPos.y}px" role="menu" tabindex="-1" onkeydown={menuKey}>
    {#each store.menu.items as item, i (i)}
      {#if item.separator}
        <div class="menu-sep" role="separator"></div>
      {:else}
      <button
        role="menuitem"
        class:danger={item.danger}
        disabled={item.disabled}
        onclick={() => {
          store.menu = null
          item.action()
        }}
      >
        {#if item.color}<span class="dot" style:background={item.color}></span>{:else if item.icon}<Icon name={item.icon} size={16} />{/if}
        <span>{item.label}</span>
      </button>
      {/if}
    {/each}
  </div>
{/if}

{#if store.dialog}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={() => finish(false)}></div>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="dialog-title">
  <form
    onsubmit={(e) => {
      e.preventDefault()
      finish(true)
    }}
  >
    <h3 id="dialog-title">{store.dialog.title}</h3>
    {#if store.dialog.message}<p>{store.dialog.message}</p>{/if}
    {#if store.dialog.input !== undefined}
      <input bind:this={inputEl} bind:value placeholder={store.dialog.placeholder} aria-label={store.dialog.placeholder} />
    {/if}
    <div class="actions">
      <button type="button" class="secondary" onclick={() => finish(false)}>Cancel</button>
      <button type="submit" bind:this={confirmEl} class={store.dialog.danger ? 'danger' : 'primary'}>{store.dialog.confirm}</button>
    </div>
  </form>
  </div>
{/if}

{#if moving}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={() => (store.moveTarget = null)}></div>
  <div class="dialog picker" role="dialog" aria-modal="true" aria-labelledby="move-title">
    <h3 id="move-title">Move {movingTitle} to…</h3>
    <div class="folders">
      <button class:current={movingIds.length === 1 && moving.folder === ''} onclick={() => moveTo('')}>
        <Icon name="notes" /> <span>Notes (top level)</span>
      </button>
      {#each flat(store.tree) as f (f.path)}
        <button class:current={movingIds.length === 1 && moving.folder === f.path} style:padding-left="{12 + f.depth * 16}px" onclick={() => moveTo(f.path)}>
          <Icon name="folder" /> <span>{f.name}</span>
        </button>
      {/each}
    </div>
    <div class="actions">
      <button class="secondary" onclick={() => store.newFolder('')}>New Folder…</button>
      <button class="primary" onclick={() => (store.moveTarget = null)}>Done</button>
    </div>
  </div>
{/if}

{#if folderMoving}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={() => (store.folderMoveTarget = null)}></div>
  <div class="dialog picker" role="dialog" aria-modal="true" aria-labelledby="move-folder-title">
    <h3 id="move-folder-title">Move “{folderName(folderMoving)}” to…</h3>
    <div class="folders">
      <button class:current={folderParent === ''} onclick={() => moveFolderTo('')}>
        <Icon name="notes" /> <span>Top level</span>
      </button>
      {#each folderTargets as f (f.path)}
        <button class:current={folderParent === f.path} style:padding-left="{12 + f.depth * 16}px" onclick={() => moveFolderTo(f.path)}>
          <Icon name="folder" /> <span>{f.name}</span>
        </button>
      {/each}
    </div>
    <div class="actions">
      <button class="secondary" onclick={() => (store.folderMoveTarget = null)}>Cancel</button>
    </div>
  </div>
{/if}

{#if store.update && !store.solo}
  <div class="update" class:top={store.narrow} role="status" aria-live="polite">
    <Icon name="download" size={18} />
    <span class="update-text">
      {#if store.update.busy}Updating to Notter {store.update.version}…{:else}Notter {store.update.version} is available.{/if}
    </span>
    {#if !store.update.busy}
      <button class="link-btn" onclick={() => updateLater()}>Later</button>
      <button class="primary small" onclick={() => void updateNow()}>{installsItself() ? 'Update Now' : 'Download'}</button>
    {/if}
  </div>
{/if}

<div class="toast" class:visible={toastVisible} role="status" aria-live="polite">
  {store.toast?.text ?? ''}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgba(0, 0, 0, 0.25);
    animation: fade 140ms ease-out;
  }

  .scrim.clear {
    background: transparent;
    animation: none;
  }

  .menu {
    position: fixed;
    z-index: 41;
    min-width: 200px;
    padding: 5px;
    border-radius: 10px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    animation: pop 120ms ease-out;
  }

  .menu-sep {
    height: 1px;
    margin: 4px 10px;
    background: var(--border);
  }

  .menu button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 7px 10px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    text-align: left;
    cursor: default;
  }

  .menu button:hover,
  .menu button:focus-visible {
    background: var(--accent);
    color: white;
    outline: none;
  }

  .menu button.danger {
    color: var(--danger);
  }

  .menu button.danger:hover,
  .menu button.danger:focus-visible {
    background: var(--danger);
    color: white;
  }

  .dialog {
    position: fixed;
    z-index: 41;
    left: 50%;
    top: 22%;
    transform: translateX(-50%);
    width: min(380px, calc(100vw - 32px));
    padding: 20px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    animation: pop 160ms ease-out;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 1.05rem;
  }

  p {
    margin: 0 0 14px;
    color: var(--text-muted);
    font-size: 0.9rem;
  }

  .dialog input {
    width: 100%;
    margin: 6px 0 16px;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }

  .picker .folders {
    max-height: 50vh;
    overflow-y: auto;
    margin: 8px -8px 12px;
  }

  .picker .folders button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 8px 12px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .picker .folders button :global(svg) {
    color: var(--accent);
  }

  .picker .folders button:hover {
    background: var(--hover);
  }

  .picker .folders button.current {
    background: var(--selected);
  }

  /* A new version: at the bottom on computers, at the top on phones (clear of the bars there). */
  .update {
    position: fixed;
    z-index: 35;
    left: 50%;
    bottom: calc(20px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    transform: translateX(-50%);
    width: max-content;
    max-width: calc(100vw - 24px);
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px 8px 14px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--surface);
    box-shadow: var(--shadow-lg);
    color: var(--text);
    font-size: 0.9rem;
    animation: fade 140ms ease-out;
  }
  .update.top {
    bottom: auto;
    top: calc(8px + max(env(safe-area-inset-top), var(--notter-inset-top, 0px)));
  }
  .update :global(svg) {
    flex-shrink: 0;
    color: var(--accent);
  }
  .update-text {
    min-width: 0;
  }

  .toast {
    position: fixed;
    z-index: 50;
    left: 50%;
    bottom: calc(24px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    transform: translate(-50%, 16px);
    max-width: calc(100vw - 32px);
    padding: 9px 16px;
    border-radius: 999px;
    background: var(--text);
    color: var(--bg);
    font-size: 0.88rem;
    opacity: 0;
    pointer-events: none;
    transition:
      opacity 180ms ease,
      transform 180ms ease;
  }

  .toast.visible {
    opacity: 0.94;
    transform: translate(-50%, 0);
  }

  @keyframes fade {
    from {
      opacity: 0;
    }
  }

  @keyframes pop {
    from {
      opacity: 0;
      scale: 0.97;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .menu,
    .dialog,
    .scrim {
      animation: none;
    }
  }

  .dot {
    width: 14px;
    height: 14px;
    margin: 1px;
    border-radius: 50%;
    flex-shrink: 0;
    box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.12);
  }
</style>
