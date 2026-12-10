<script lang="ts">
  import { api } from '../api'
  import { FILTER_HELP } from '../searchFilters'
  import { copyNote, shareMenu } from '../share'
  import { store, viewTitle, folderName, type ListItem, type MenuItem } from '../store.svelte'
  import { templateMenu } from '../templateMenus'
  import { openNoteWindow } from '../windows'
  import { searchTerms } from '../text'
  import CalendarView from './CalendarView.svelte'
  import TodosView from './TodosView.svelte'
  import Icon from './Icon.svelte'
  import NoteRow from './NoteRow.svelte'
  import VirtualList from './VirtualList.svelte'

  let list: ReturnType<typeof VirtualList> | undefined = $state()
  let searchInput: HTMLInputElement | undefined = $state()

  const terms = $derived(searchTerms(store.searchText))
  let searchFocused = $state(false)
  const labels = $derived(store.settings?.listFolderLabels ?? 'auto')
  // Folder names on rows: in search results and All Notes ("auto"), always, or never.
  const showFolders = $derived(
    labels === 'always' || (labels === 'auto' && (!!store.hits || store.view.kind === 'all' || store.view.kind === 'trash')),
  )
  const rowHeight = $derived((store.narrow ? 72 : 64) + (showFolders ? 18 : 0))
  const noteCount = $derived(store.orderedIds.length)
  /** Notes in folders hidden from All Notes (said in its header). */
  const hiddenCount = $derived(store.view.kind === 'all' && !store.query ? store.counts.hidden : 0)
  const sortLabels: Record<string, string> = { updated: 'Date Edited', created: 'Date Created', title: 'Title' }

  // Recent searches and filter examples under the empty search box; the arrow
  // keys move through them (the caret stays in the box), Enter picks one.
  const helpOpen = $derived(searchFocused && !store.query)
  const helpRows = $derived([
    ...store.recentSearches.map((r) => () => store.setQuery(r)),
    ...FILTER_HELP.map((f) => () => {
      store.setQuery(f.example + ' ')
      searchInput?.focus()
    }),
  ])
  let helpIndex = $state(-1)
  $effect(() => {
    if (!helpOpen) helpIndex = -1
  })
  const helpId = (i: number) => `search-help-${i}`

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

  /** Notes open in their own window on computers (double-click, or the right-click menu). */
  const canOpenWindows = $derived(!!store.info && store.info.platform !== 'android' && store.info.platform !== 'ios')

  async function openInWindow(id: string, side: boolean) {
    await store.flushEditor?.()
    try {
      await openNoteWindow(id, store.notes.get(id)?.title ?? '', side)
    } catch (e) {
      store.showError(e)
    }
  }

  function noteMenu(id: string, x: number, y: number) {
    const m = store.notes.get(id)
    if (!m) return
    const ids = store.targetsFor(id)
    if (ids.length > 1) {
      store.menu = { x, y, items: bulkItems(ids) }
      return
    }
    // Phones: the menu opens over the list (the note itself stays closed).
    if (!store.narrow) void store.selectNote(id)
    const select: MenuItem[] = store.narrow && !store.selecting ? [{ label: 'Select', icon: 'check', action: () => store.startSelecting(id) }] : []
    const items: MenuItem[] =
      m.deleted != null
        ? [
            ...select,
            { label: 'Restore', icon: 'restore', action: () => void store.restoreNote(id) },
            { label: 'Delete Permanently', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
          ]
        : [
            ...select,
            { label: m.pinned ? 'Unpin Note' : 'Pin Note', icon: m.pinned ? 'unpin' : 'pin', action: () => void store.togglePin(id) },
            { label: 'Move to…', icon: 'move', action: () => (store.moveTarget = id) },
            { label: 'Duplicate', icon: 'copy', action: () => void store.duplicateNote(id) },
            ...(canOpenWindows
              ? [
                  { label: 'Open in New Window', icon: 'window', action: () => void openInWindow(id, false) },
                  { label: 'Open Side by Side', icon: 'side-by-side', action: () => void openInWindow(id, true) },
                ]
              : []),
            { label: 'Version History…', icon: 'history', action: () => { store.history = { kind: 'note', id } } },
            { label: 'Copy as Markdown', icon: 'clipboard', disabled: m.locked, action: () => void copyNote(id, 'markdown') },
            { label: 'Share…', icon: 'share', disabled: m.locked, action: () => shareMenu(id, x, y) },
            m.locked
              ? { label: 'Remove Lock', icon: 'unlock', action: () => void store.removeLock(id) }
              : { label: 'Lock Note', icon: 'lock', action: () => void store.lockNote(id) },
            ...(store.info?.canChooseFolder
              ? [{ label: 'Show in File Manager', icon: 'folder-open', action: () => void showInFolder(id) }]
              : []),
            { label: 'Delete', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
          ]
    store.menu = { x, y, items }
  }

  // ---- phones: ticking notes ("Select") ----
  const ticked = $derived([...store.multi])
  const tickedInTrash = $derived(ticked.length > 0 && ticked.every((i) => store.notes.get(i)?.deleted != null))
  const tickedPinned = $derived(ticked.length > 0 && ticked.every((i) => store.notes.get(i)?.pinned))
  const allTicked = $derived(store.orderedIds.length > 0 && store.orderedIds.every((i) => store.multi.has(i)))

  /** Runs a bulk action on the ticked notes; selecting ends if it did anything (not on Cancel). */
  async function onTicked(fn: (ids: string[]) => Promise<void>) {
    const ids = [...store.multi]
    if (!ids.length) return
    const before = ids.map((i) => store.notes.get(i))
    await fn(ids)
    if (ids.some((i, k) => store.notes.get(i) !== before[k])) store.clearMulti()
  }

  function bulkItems(ids: string[]): MenuItem[] {
    const inTrash = ids.every((i) => store.notes.get(i)?.deleted != null)
    if (inTrash)
      return [
        { label: `Restore ${ids.length} Notes`, icon: 'restore', action: () => void store.restoreNotes(ids) },
        { label: `Delete ${ids.length} Notes Permanently`, icon: 'trash', danger: true, action: () => void store.deleteNotes(ids) },
      ]
    const allPinned = ids.every((i) => store.notes.get(i)?.pinned)
    return [
      { label: `Move ${ids.length} Notes to…`, icon: 'move', action: () => (store.moveTarget = ids) },
      { label: allPinned ? `Unpin ${ids.length} Notes` : `Pin ${ids.length} Notes`, icon: allPinned ? 'unpin' : 'pin', action: () => void store.pinNotes(ids, !allPinned) },
      { label: `Delete ${ids.length} Notes`, icon: 'trash', danger: true, action: () => void store.deleteNotes(ids) },
    ]
  }

  function sortMenu(e: MouseEvent) {
    const s = store.settings
    if (!s) return
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const check = (on: boolean) => (on ? 'check' : 'blank')
    const byTitle = s.sortBy === 'title'
    const items: MenuItem[] = [
      ...(['updated', 'created', 'title'] as const).map((k) => ({
        label: `Sort by ${sortLabels[k]}`,
        icon: check(s.sortBy === k),
        action: () => void store.updateSettings({ sortBy: k }),
      })),
      {
        label: byTitle ? 'A to Z' : 'Newest First',
        icon: check(!s.sortReverse),
        action: () => void store.updateSettings({ sortReverse: false }),
      },
      {
        label: byTitle ? 'Z to A' : 'Oldest First',
        icon: check(s.sortReverse),
        action: () => void store.updateSettings({ sortReverse: true }),
      },
      {
        label: 'Group by Date',
        icon: check(s.groupByDate && !byTitle),
        disabled: byTitle,
        action: () => void store.updateSettings({ groupByDate: !s.groupByDate }),
      },
    ]
    store.menu = { x: r.left, y: r.bottom + 4, items }
  }

  /** "New Note from Template": the templates menu under (or, for the round phone button, above) `el`. */
  function templatesAt(el: HTMLElement, above = false) {
    const r = el.getBoundingClientRect()
    if (above) templateMenu(r.right - 220, r.top - 6, true)
    else templateMenu(r.left - 20, r.bottom + 4)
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
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && store.multi.size > 1) {
      e.preventDefault()
      void store.deleteNotes([...store.multi])
    } else if (e.key === 'Escape' && store.multi.size) {
      store.clearMulti()
    } else if ((e.key === 'Delete' || e.key === 'Backspace') && store.selectedId) {
      e.preventDefault()
      void store.deleteNote(store.selectedId)
    } else if (e.key === 'Enter' && store.selectedId && store.narrow) {
      store.pane = 'editor'
    }
  }

  function searchKey(e: KeyboardEvent) {
    if (helpOpen && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault()
      const last = helpRows.length - 1
      helpIndex = e.key === 'ArrowDown' ? Math.min(last, helpIndex + 1) : Math.max(-1, helpIndex - 1)
      const i = helpIndex
      queueMicrotask(() => document.getElementById(helpId(i))?.scrollIntoView({ block: 'nearest' }))
      return
    }
    if (helpOpen && e.key === 'Enter' && helpIndex >= 0) {
      e.preventDefault()
      helpRows[helpIndex]?.()
      helpIndex = -1
      return
    }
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
    {#if store.narrow && store.selecting}
      <button class="link-btn select-btn" onclick={() => store.clearMulti()}>Cancel</button>
      <div class="heading">
        <h2>{ticked.length ? `${ticked.length} selected` : 'Select notes'}</h2>
      </div>
      <button class="link-btn select-btn" onclick={() => store.selectAllShown()}>{allTicked ? 'Select None' : 'Select All'}</button>
    {:else if store.narrow}
      <button class="icon-btn back" onclick={() => (store.pane = 'folders')} aria-label="Folders">
        <Icon name="chevron-left" size={22} /><span>Folders</span>
      </button>
    {:else if store.settings?.sidebarCollapsed}
      <button class="icon-btn" onclick={() => store.updateSettings({ sidebarCollapsed: false })} aria-label="Show folders" title="Show folders">
        <Icon name="sidebar" />
      </button>
    {/if}
    {#if !(store.narrow && store.selecting)}
    <div class="heading">
      <h2>{viewTitle(store.view)}</h2>
      <span class="count" class:invisible={(store.view.kind === 'calendar' || store.view.kind === 'todos') && !store.query}>
        {noteCount} {noteCount === 1 ? 'note' : 'notes'}
        {#if hiddenCount}<span class="hidden-count" title="{hiddenCount} more {hiddenCount === 1 ? 'note is' : 'notes are'} in folders hidden from All Notes" aria-label="{hiddenCount} hidden"><Icon name="eye-off" size={12} />{hiddenCount}</span>{/if}
      </span>
    </div>
    {/if}
    {#if store.view.kind !== 'trash' && store.view.kind !== 'reminders' && store.view.kind !== 'calendar' && store.view.kind !== 'todos' && !(store.narrow && store.selecting)}
      <button class="icon-btn" onclick={sortMenu} aria-label="Sort notes" title="Sort: {sortLabels[store.settings?.sortBy ?? 'updated']}">
        <Icon name="sort" />
      </button>
    {/if}
    {#if store.view.kind !== 'trash' && !store.narrow}
      <div class="new-group">
        <button
          class="icon-btn"
          onclick={() => store.newNote()}
          oncontextmenu={(e) => {
            e.preventDefault()
            templatesAt(e.currentTarget as HTMLElement)
          }}
          aria-label="New note"
          title="New note (Ctrl+N)"
        >
          <Icon name="compose" />
        </button>
        <button
          class="icon-btn chevron"
          onclick={(e) => templatesAt(e.currentTarget as HTMLElement)}
          aria-label="New note from template"
          aria-haspopup="menu"
          title="New note from template"
        >
          <Icon name="chevron-down" size={13} stroke={2.4} />
        </button>
      </div>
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
      onfocus={() => (searchFocused = true)}
      onblur={() => setTimeout(() => (searchFocused = false), 150)}
      aria-label="Search notes"
      aria-controls={helpOpen ? 'search-help' : undefined}
      aria-activedescendant={helpOpen && helpIndex >= 0 ? helpId(helpIndex) : undefined}
      spellcheck="false"
      autocomplete="off"
    />
    {#if store.query.trim()}
      {@const saved = (store.settings?.savedSearches ?? []).includes(store.query.trim())}
      <button
        class="save-search"
        class:saved
        onclick={() => store.toggleSavedSearch(store.query)}
        aria-label={saved ? 'Remove this saved search' : 'Save this search in the sidebar'}
        title={saved ? 'Saved in the sidebar (click to remove)' : 'Save this search in the sidebar'}
        aria-pressed={saved}
      ><Icon name="star" size={15} /></button>
    {/if}
    {#if store.query}
      <button class="clear" onclick={() => store.setQuery('')} aria-label="Clear search"><Icon name="x" size={14} /></button>
    {/if}
    {#if helpOpen}
      <div class="search-help" id="search-help" role="listbox" aria-label="Recent searches and filters">
        {#if store.recentSearches.length}
          <div class="help-head">
            <span>Recent</span>
            <button class="link-btn" onmousedown={(e) => e.preventDefault()} onclick={() => store.clearRecentSearches()}>Clear</button>
          </div>
          {#each store.recentSearches as r, i (r)}
            <button
              class="help-row"
              class:active={helpIndex === i}
              id={helpId(i)}
              role="option"
              aria-selected={helpIndex === i}
              tabindex="-1"
              onmousedown={(e) => e.preventDefault()}
              onclick={() => helpRows[i]?.()}><Icon name="search" size={13} /> {r}</button>
          {/each}
        {/if}
        <div class="help-head"><span>Filters</span></div>
        {#each FILTER_HELP as f, j (f.example)}
          {@const i = store.recentSearches.length + j}
          <button
            class="help-row"
            class:active={helpIndex === i}
            id={helpId(i)}
            role="option"
            aria-selected={helpIndex === i}
            tabindex="-1"
            onmousedown={(e) => e.preventDefault()}
            onclick={() => helpRows[i]?.()}
          >
            <code>{f.example}</code> <span>{f.meaning}</span>
          </button>
        {/each}
      </div>
    {/if}
  </div>

  {#if store.query && store.view.kind !== 'all'}
    <div class="scope">
      <span>Only in {viewTitle(store.view)}</span>
      <button class="link-btn" onclick={() => store.searchAllNotes()}>Search All Notes</button>
    </div>
  {/if}

  {#if store.scan}
    <div class="loading" role="status" aria-live="polite">
      <div class="loading-text">
        <span>Loading notes…</span>
        <span>{store.scan.done.toLocaleString()} of {store.scan.total.toLocaleString()}</span>
      </div>
      <div class="bar-track"><div class="bar-fill" style:width="{Math.round((100 * store.scan.done) / Math.max(1, store.scan.total))}%"></div></div>
    </div>
  {/if}

  {#if store.view.kind === 'trash'}
    <div class="trash-note">
      <span>Notes are removed permanently after 30 days.</span>
      {#if store.counts.trash > 0}<button class="link-btn" onclick={() => store.emptyTrash()}>Empty</button>{/if}
    </div>
    <div class="trash-note">
      <button class="link-btn" onclick={() => { store.history = { kind: 'deleted' } }}>Recover notes deleted permanently…</button>
    </div>
  {/if}

  {#if store.view.kind === 'calendar' && !store.query}
    <CalendarView />
  {:else if store.view.kind === 'todos' && !store.query}
    <TodosView />
  {:else}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="list" onkeydown={keydown}>
    {#if store.items.length === 0}
      <div class="empty">
        {#if store.query}
          No results for “{store.query}”
        {:else if store.view.kind === 'trash'}
          Nothing here. Deleted notes stay for 30 days.
        {:else if store.view.kind === 'reminders'}
          No reminders. Type /remind in a note to add one.
        {:else if store.scan}
          <span class="spinner" aria-hidden="true"></span>
          Loading your notes…
        {:else if hiddenCount}
          Every note is in a folder hidden from All Notes. Open the folder to see its notes.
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
              selected={store.selecting || store.multi.size > 1 ? store.multi.has(item.note.id) : item.note.id === store.selectedId}
              {terms}
              swipeable={store.narrow && !store.selecting}
              checkbox={store.narrow && store.selecting}
              showFolder={showFolders}
              when={item.when}
              onselect={(e) =>
                store.narrow && store.selecting
                  ? store.toggleSelected(item.note.id)
                  : store.narrow
                  ? store.selectNote(item.note.id)
                  : store.clickNote(item.note.id, !!(e && (e.ctrlKey || e.metaKey)), !!e?.shiftKey)}
              onmenu={(x, y) => noteMenu(item.note.id, x, y)}
              onpin={() => (item.note.deleted == null ? store.togglePin(item.note.id) : store.restoreNote(item.note.id))}
              ondelete={() => store.deleteNote(item.note.id)}
              onopen={canOpenWindows && item.note.deleted == null ? () => void openInWindow(item.note.id, false) : undefined}
            />
          {/if}
        {/snippet}
      </VirtualList>
    {/if}
  </div>
  {/if}

  {#if store.narrow && store.selecting}
    <div class="select-bar" role="toolbar" aria-label="Selected notes">
      {#if tickedInTrash}
        <button class="secondary" disabled={!ticked.length} onclick={() => onTicked((ids) => store.restoreNotes(ids))}><Icon name="restore" size={16} /> Restore</button>
        <button class="secondary danger-text" disabled={!ticked.length} onclick={() => onTicked((ids) => store.deleteNotes(ids))}><Icon name="trash" size={16} /> Delete</button>
      {:else}
        <button class="secondary" disabled={!ticked.length} onclick={() => (store.moveTarget = [...store.multi])}><Icon name="move" size={16} /> Move</button>
        <button class="secondary" disabled={!ticked.length} onclick={() => onTicked((ids) => store.pinNotes(ids, !tickedPinned))}><Icon name={tickedPinned ? 'unpin' : 'pin'} size={16} /> {tickedPinned ? 'Unpin' : 'Pin'}</button>
        <button class="secondary danger-text" disabled={!ticked.length} onclick={() => onTicked((ids) => store.deleteNotes(ids))}><Icon name="trash" size={16} /> Delete</button>
      {/if}
    </div>
  {:else if store.narrow && store.view.kind !== 'trash'}
    <!-- A long press (or right-click) offers the templates. -->
    <button
      class="fab"
      onclick={() => store.newNote()}
      oncontextmenu={(e) => {
        e.preventDefault()
        templatesAt(e.currentTarget as HTMLElement, true)
      }}
      aria-label="New note (press and hold for templates)"
    >
      <Icon name="compose" size={24} stroke={2} />
    </button>
  {/if}
</section>

<style>
  .count.invisible {
    visibility: hidden;
  }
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

  .save-search {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }
  .save-search.saved {
    color: var(--accent);
  }
  .save-search.saved :global(svg) {
    fill: currentColor;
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

  .scope {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: -2px 16px 6px;
    font-size: 0.8rem;
    color: var(--text-muted);
  }

  .scope span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  .search {
    position: relative;
  }

  .search-help {
    position: absolute;
    z-index: 20;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    padding: 6px;
    border-radius: 10px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    max-height: 50vh;
    overflow-y: auto;
    animation: fade-in 120ms ease-out;
  }

  .help-head {
    display: flex;
    justify-content: space-between;
    padding: 4px 8px 2px;
    font-size: 0.72rem;
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .help-head .link-btn {
    font-size: 0.75rem;
    text-transform: none;
    letter-spacing: 0;
  }

  .help-row {
    display: flex;
    align-items: baseline;
    gap: 8px;
    width: 100%;
    padding: 5px 8px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.84rem;
    text-align: left;
    cursor: pointer;
  }

  .help-row:hover {
    background: var(--hover);
  }

  .help-row.active {
    background: var(--accent-soft);
  }

  .help-row code {
    flex-shrink: 0;
    font: 0.8rem ui-monospace, 'Cascadia Mono', Consolas, monospace;
    color: var(--accent);
  }

  .help-row span {
    color: var(--text-muted);
    font-size: 0.78rem;
  }

  .loading {
    margin: 0 16px 8px;
    font-size: 0.8rem;
    color: var(--text-muted);
    animation: fade-in 200ms ease-out;
  }

  .loading-text {
    display: flex;
    justify-content: space-between;
    margin-bottom: 5px;
    font-variant-numeric: tabular-nums;
  }

  .bar-track {
    height: 4px;
    border-radius: 2px;
    background: var(--field);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
    transition: width 300ms ease;
  }

  .spinner {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 2.5px solid var(--field);
    border-top-color: var(--accent);
    animation: spin 800ms linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @keyframes fade-in {
    from {
      opacity: 0;
    }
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

  .hidden-count {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    margin-left: 4px;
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
    bottom: calc(24px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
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

  .select-btn {
    padding: 6px 4px;
    font-size: 0.95rem;
    white-space: nowrap;
  }

  /* Phones, while ticking notes: what to do with them, at the bottom. */
  .select-bar {
    display: flex;
    gap: 8px;
    padding: 8px 12px calc(8px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    border-top: 1px solid var(--border);
    background: var(--list-bg);
  }
  .select-bar button {
    flex: 1;
    justify-content: center;
    gap: 6px;
  }
  .select-bar .danger-text {
    color: var(--danger);
  }

  /* New note, and a narrow arrow beside it for templates. */
  .new-group {
    display: inline-flex;
    align-items: center;
  }

  .new-group .chevron {
    width: 16px;
    margin-left: -3px;
  }

  .fab {
    -webkit-touch-callout: none;
    user-select: none;
  }
</style>
