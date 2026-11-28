<script lang="ts">
  import { api } from '../api'
  import { store, viewTitle, folderName, type ListItem, type MenuItem } from '../store.svelte'
  import { searchTerms } from '../text'
  import Icon from './Icon.svelte'
  import NoteRow from './NoteRow.svelte'
  import VirtualList from './VirtualList.svelte'

  let list: ReturnType<typeof VirtualList> | undefined = $state()
  let searchInput: HTMLInputElement | undefined = $state()

  const terms = $derived(searchTerms(store.query))
  const rowHeight = $derived(store.narrow ? 72 : 64)
  const noteCount = $derived(store.orderedIds.length)

  store.focusSearch = () => {
    searchInput?.focus()
    searchInput?.select()
  }

  // Keep the selected note visible when it changes (keyboard navigation).
  $effect(() => {
    const id = store.selectedId
    if (id) queueMicrotask(() => list?.reveal(id))
  })

  // Jump to the top when switching folders or searching.
  $effect(() => {
    void store.view
    void store.hits
    queueMicrotask(() => list?.toTop())
  })

  function heightOf(item: ListItem): number {
    return item.kind === 'header' ? 34 : rowHeight
  }

  function noteMenu(id: string, x: number, y: number) {
    const m = store.notes.get(id)
    if (!m) return
    void store.selectNote(id)
    const items: MenuItem[] =
      m.deleted != null
        ? [
            { label: 'Restore', icon: 'restore', action: () => void store.restoreNote(id) },
            { label: 'Delete Permanently', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
          ]
        : [
            { label: m.pinned ? 'Unpin Note' : 'Pin Note', icon: m.pinned ? 'unpin' : 'pin', action: () => void store.togglePin(id) },
            { label: 'Move to…', icon: 'move', action: () => (store.moveTarget = id) },
            ...(store.info?.canChooseFolder
              ? [{ label: 'Show in File Manager', icon: 'folder-open', action: () => void showInFolder(id) }]
              : []),
            { label: 'Delete', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
          ]
    store.menu = { x, y, items }
  }

  async function showInFolder(id: string) {
    await store.flushEditor?.()
    api.showNotesFolder(id).catch((e) => store.showError(e))
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      store.moveSelection(1)
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      store.moveSelection(-1)
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && store.selectedId) {
      e.preventDefault()
      void store.deleteNote(store.selectedId)
    } else if (e.key === 'Enter' && store.selectedId && store.narrow) {
      store.pane = 'editor'
    }
  }

  function searchKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      store.setQuery('')
      searchInput?.blur()
    } else if (e.key === 'ArrowDown') {
      e.preventDefault()
      store.moveSelection(1)
      ;(document.querySelector('.notes [aria-selected="true"]') as HTMLElement | null)?.focus()
    } else if (e.key === 'Enter' && store.orderedIds.length) {
      void store.selectNote(store.orderedIds[0])
    }
  }
</script>

<section class="notes" aria-label="Notes">
  <header class="bar">
    {#if store.narrow}
      <button class="icon-btn back" onclick={() => (store.pane = 'folders')} aria-label="Folders">
        <Icon name="chevron-left" size={22} /><span>Folders</span>
      </button>
    {:else if store.settings?.sidebarCollapsed}
      <button class="icon-btn" onclick={() => store.updateSettings({ sidebarCollapsed: false })} aria-label="Show folders" title="Show folders">
        <Icon name="sidebar" />
      </button>
    {/if}
    <div class="heading">
      <h2>{viewTitle(store.view)}</h2>
      <span class="count">{noteCount} {noteCount === 1 ? 'note' : 'notes'}</span>
    </div>
    {#if store.view.kind !== 'trash' && !store.narrow}
      <button class="icon-btn" onclick={() => store.newNote()} aria-label="New note" title="New note (Ctrl+N)">
        <Icon name="compose" />
      </button>
    {/if}
  </header>

  <div class="search">
    <Icon name="search" size={15} />
    <input
      bind:this={searchInput}
      type="search"
      placeholder={store.view.kind === 'folder' ? `Search in ${folderName(store.view.path)}` : 'Search'}
      value={store.query}
      oninput={(e) => store.setQuery(e.currentTarget.value)}
      onkeydown={searchKey}
      aria-label="Search notes"
      spellcheck="false"
      autocomplete="off"
    />
    {#if store.query}
      <button class="clear" onclick={() => store.setQuery('')} aria-label="Clear search"><Icon name="x" size={14} /></button>
    {/if}
  </div>

  {#if store.view.kind === 'trash' && store.counts.trash > 0}
    <div class="trash-note">
      <span>Notes are removed permanently after 30 days.</span>
      <button class="link-btn" onclick={() => store.emptyTrash()}>Empty</button>
    </div>
  {/if}

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="list" onkeydown={keydown}>
    {#if store.items.length === 0}
      <div class="empty">
        {#if store.query}
          No results for “{store.query}”
        {:else if store.view.kind === 'trash'}
          Nothing here. Deleted notes stay for 30 days.
        {:else}
          No notes yet
          {#if !store.narrow}<button class="primary small" onclick={() => store.newNote()}>New Note</button>{/if}
        {/if}
      </div>
    {:else}
      <VirtualList bind:this={list} items={store.items} {heightOf} label="Notes">
        {#snippet row(item)}
          {#if item.kind === 'header'}
            <div class="group">{item.label}</div>
          {:else}
            <NoteRow
              note={item.note}
              snippet={item.snippet}
              selected={item.note.id === store.selectedId}
              {terms}
              swipeable={store.narrow}
              onselect={() => store.selectNote(item.note.id)}
              onmenu={(x, y) => noteMenu(item.note.id, x, y)}
              onpin={() => (item.note.deleted == null ? store.togglePin(item.note.id) : store.restoreNote(item.note.id))}
              ondelete={() => store.deleteNote(item.note.id)}
            />
          {/if}
        {/snippet}
      </VirtualList>
    {/if}
  </div>

  {#if store.narrow && store.view.kind !== 'trash'}
    <button class="fab" onclick={() => store.newNote()} aria-label="New note">
      <Icon name="compose" size={24} stroke={2} />
    </button>
  {/if}
</section>

<style>
  .notes {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    background: var(--list-bg);
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 12px 10px 6px 16px;
    min-height: 52px;
  }

  .heading {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  h2 {
    margin: 0;
    font-size: 1.15rem;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .count {
    color: var(--text-muted);
    font-size: 0.8rem;
    white-space: nowrap;
  }

  .back {
    width: auto;
    padding: 0 6px 0 0;
    gap: 0;
    color: var(--accent);
    font-size: 0.95rem;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 4px 12px 8px;
    padding: 0 8px;
    height: 32px;
    border-radius: 9px;
    background: var(--field);
    color: var(--text-muted);
  }

  .search:focus-within {
    box-shadow: 0 0 0 2px var(--accent-ring);
  }

  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    outline: none;
  }

  .search input::-webkit-search-cancel-button {
    display: none;
  }

  .clear {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border: 0;
    border-radius: 50%;
    background: var(--text-muted);
    color: var(--list-bg);
    padding: 0;
    cursor: pointer;
  }

  .trash-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: 0 16px 6px;
    font-size: 0.8rem;
    color: var(--text-muted);
  }

  .list {
    flex: 1;
    min-height: 0;
  }

  .group {
    height: 100%;
    display: flex;
    align-items: flex-end;
    padding: 0 20px 6px;
    font-size: 0.78rem;
    font-weight: 700;
    color: var(--text-muted);
    letter-spacing: 0.01em;
  }

  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 48px 24px;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.9rem;
  }

  .fab {
    position: absolute;
    right: 20px;
    bottom: calc(24px + env(safe-area-inset-bottom));
    width: 56px;
    height: 56px;
    border-radius: 50%;
    border: 0;
    background: var(--accent);
    color: white;
    display: grid;
    place-items: center;
    box-shadow: var(--shadow-lg);
    cursor: pointer;
    transition: transform 160ms ease;
  }

  .fab:active {
    transform: scale(0.94);
  }
</style>
