<script lang="ts">
  import { FOLDER_COLORS, store, type FolderNode, type MenuItem, type View } from '../store.svelte'
  import { exportFolderZip, printFolder } from '../backup'
  import { canPrint } from '../share'
  import { folderTemplateMenu } from '../templateMenus'
  import Icon from './Icon.svelte'
  import SyncStatus from './SyncStatus.svelte'
  import { hiddenBy } from '../hiddenFolders'
  import { inFolder, templatesFolder } from '../templates'
  import { groupTodos } from '../todos'

  const EXPANDED_KEY = 'notter.expandedFolders'
  let expanded = $state<Set<string>>(load())
  let dropTarget = $state<string | null>(null)
  const favorites = $derived((store.settings?.favoriteFolders ?? []).filter((f) => store.folders.includes(f)))

  function load(): Set<string> {
    try {
      return new Set(JSON.parse(localStorage.getItem(EXPANDED_KEY) ?? '[]'))
    } catch {
      return new Set()
    }
  }

  function toggle(path: string) {
    const next = new Set(expanded)
    if (next.has(path)) next.delete(path)
    else next.add(path)
    expanded = next
    try {
      localStorage.setItem(EXPANDED_KEY, JSON.stringify([...next]))
    } catch {
      /* storage unavailable: fine */
    }
  }

  // To-dos due today or overdue (the badge).
  const todosDue = $derived.by(() => {
    const g = groupTodos(store.todos, new Date(), (folder) => inFolder(folder, templatesFolder(store.settings)) || hiddenBy(store.hiddenFolders, folder) !== null)
    return g.overdue.length + g.today.length
  })

  function isActive(view: View): boolean {
    const v = store.view
    if (v.kind !== view.kind) return false
    if (v.kind === 'tag') return view.kind === 'tag' && v.tag === view.tag
    return v.kind !== 'folder' || (view.kind === 'folder' && v.path === view.path)
  }

  let tagsOpen = $state(true)

  function folderMenu(path: string, e: MouseEvent) {
    e.preventDefault()
    store.menu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: 'New Folder Inside', icon: 'folder-plus', action: () => void store.newFolder(path) },
        { label: 'Rename', icon: 'compose', action: () => void store.renameFolder(path) },
        { label: 'Folder Colour…', icon: 'palette', action: () => colorMenu(path, e.clientX, e.clientY) },
        {
          label: store.isFavorite(path) ? 'Remove from Favourites' : 'Add to Favourites',
          icon: 'star',
          action: () => store.toggleFavorite(path),
        },
        { label: 'Move to…', icon: 'move', action: () => (store.folderMoveTarget = path) },
        hideItem(path),
        { label: 'Template for New Notes…', icon: 'notes', action: () => folderTemplateMenu(path, e.clientX, e.clientY) },
        { label: 'Export Folder as Zip…', icon: 'download', action: () => void exportFolderZip(path) },
        ...(canPrint() ? [{ label: 'Print Folder or Save as PDF…', icon: 'print', action: () => void printFolder(path) }] : []),
        { label: 'Delete Folder', icon: 'trash', danger: true, action: () => void store.deleteFolder(path) },
      ],
    }
  }

  /** "Hide from All Notes", or "Show in All Notes"; greyed out when a folder above it is hidden. */
  function hideItem(path: string): MenuItem {
    const by = hiddenBy(store.hiddenFolders, path)
    if (by === path) return { label: 'Show in All Notes', icon: 'eye', action: () => void store.setFolderHidden(path, false) }
    if (by) return { label: `Hidden from All Notes with “${by.split('/').pop()}”`, icon: 'eye-off', disabled: true, action: () => {} }
    return { label: 'Hide from All Notes', icon: 'eye-off', action: () => void store.setFolderHidden(path, true) }
  }

  function colorMenu(path: string, x: number, y: number) {
    const current = store.folderColor(path)
    const items: MenuItem[] = [
      { label: current ? 'Default Colour' : '✓ Default Colour', color: 'var(--accent)', action: () => store.setFolderColor(path, null) },
      ...FOLDER_COLORS.map((c) => ({
        label: (current === c.value ? '✓ ' : '') + c.name,
        color: c.value,
        action: () => store.setFolderColor(path, c.value),
      })),
    ]
    store.menu = { x, y, items }
  }

  // Drag and drop: notes onto folders (move), folders onto folders (nest).
  function accepts(e: DragEvent): boolean {
    const types = e.dataTransfer?.types ?? []
    return types.includes('application/x-notter-note') || types.includes('application/x-notter-folder')
  }

  function over(target: string, e: DragEvent) {
    if (!accepts(e)) return
    e.preventDefault()
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
    dropTarget = target
  }

  function drop(target: string, e: DragEvent) {
    e.preventDefault()
    dropTarget = null
    const many = e.dataTransfer?.getData('application/x-notter-notes')
    const note = e.dataTransfer?.getData('application/x-notter-note')
    const folder = e.dataTransfer?.getData('application/x-notter-folder')
    if (many) void store.moveNotes(JSON.parse(many) as string[], target)
    else if (note) void store.moveNote(note, target)
    else if (folder && folder !== target && !target.startsWith(folder + '/')) void store.moveFolder(folder, target)
  }
</script>

{#snippet folderRow(node: FolderNode)}
  {@const open = expanded.has(node.path)}
  {@const view: View = { kind: 'folder', path: node.path }}
  <li role="treeitem" aria-selected={isActive(view)} aria-expanded={node.children.length ? open : undefined}>
    <div
      class="item"
      class:active={isActive(view)}
      class:drop={dropTarget === node.path}
      style:padding-left="{10 + node.depth * 14}px"
      draggable={!store.narrow}
      ondragstart={(e) => e.dataTransfer?.setData('application/x-notter-folder', node.path)}
      ondragover={(e) => over(node.path, e)}
      ondragleave={() => dropTarget === node.path && (dropTarget = null)}
      ondrop={(e) => drop(node.path, e)}
      oncontextmenu={(e) => folderMenu(node.path, e)}
      onclick={() => store.selectView(view)}
      onkeydown={(e) => e.key === 'Enter' && store.selectView(view)}
      role="button"
      tabindex="0"
    >
      {#if node.children.length}
        <button
          class="disclosure"
          class:open
          onclick={(e) => {
            e.stopPropagation()
            toggle(node.path)
          }}
          aria-label={open ? 'Collapse' : 'Expand'}
          tabindex="-1"
        >
          <Icon name="chevron-right" size={12} stroke={2.2} />
        </button>
      {:else}
        <span class="disclosure-space"></span>
      {/if}
      <span class="icon" style:color={store.folderColor(node.path)}><Icon name="folder" /></span>
      <span class="label">{node.name}</span>
      {#if store.hiddenFolders.has(node.path)}
        <span class="hidden-mark" title="Hidden from All Notes"><Icon name="eye-off" size={13} /></span>
      {/if}
      <span class="badge">{store.counts.folder.get(node.path) ?? 0}</span>
      {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
    </div>
    {#if node.children.length && open}
      <ul role="group">
        {#each node.children as child (child.path)}{@render folderRow(child)}{/each}
      </ul>
    {/if}
  </li>
{/snippet}

<nav class="sidebar" aria-label="Folders">
  <div class="top">
    <span class="app-name">{store.info?.name ?? ''}</span>
    <button
      class="icon-btn today"
      onclick={() => store.openDailyNote()}
      aria-label="Today's note"
      title="Today's note ({store.info?.platform === 'macos' ? '⌘D' : 'Ctrl+D'})"
    >
      <Icon name="calendar" />
    </button>
    {#if !store.narrow}
      <button class="icon-btn" onclick={() => store.updateSettings({ sidebarCollapsed: true })} aria-label="Hide folders" title="Hide folders">
        <Icon name="sidebar" />
      </button>
    {/if}
  </div>

  <div class="scroll">
    <ul role="tree" aria-label="Folders">
      <li role="treeitem" aria-selected={isActive({ kind: 'all' })}>
        <div
          class="item"
          class:active={isActive({ kind: 'all' })}
          class:drop={dropTarget === ''}
          onclick={() => store.selectView({ kind: 'all' })}
          onkeydown={(e) => e.key === 'Enter' && store.selectView({ kind: 'all' })}
          ondragover={(e) => over('', e)}
          ondragleave={() => dropTarget === '' && (dropTarget = null)}
          ondrop={(e) => drop('', e)}
          role="button"
          tabindex="0"
        >
          <span class="disclosure-space"></span>
          <span class="icon"><Icon name="notes" /></span>
          <span class="label">All Notes</span>
          <span class="badge">{store.counts.all}</span>
          {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
        </div>
      </li>
      <li role="treeitem" aria-selected={isActive({ kind: 'reminders' })}>
        <div
          class="item"
          class:active={isActive({ kind: 'reminders' })}
          onclick={() => store.selectView({ kind: 'reminders' })}
          onkeydown={(e) => e.key === 'Enter' && store.selectView({ kind: 'reminders' })}
          role="button"
          tabindex="0"
          title="Notes with reminders (⏰), soonest first"
        >
          <span class="disclosure-space"></span>
          <span class="icon"><Icon name="alarm" /></span>
          <span class="label">Reminders</span>
          <span class="badge" title="Upcoming">{store.upcomingReminders || ''}</span>
          {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
        </div>
      </li>
      <li role="treeitem" aria-selected={isActive({ kind: 'todos' })}>
        <div
          class="item"
          class:active={isActive({ kind: 'todos' })}
          onclick={() => store.selectView({ kind: 'todos' })}
          onkeydown={(e) => e.key === 'Enter' && store.selectView({ kind: 'todos' })}
          role="button"
          tabindex="0"
          title="Every note's checklist items you haven't ticked"
        >
          <span class="disclosure-space"></span>
          <span class="icon"><Icon name="checklist" /></span>
          <span class="label">To-dos</span>
          <span class="badge" title="Due today or overdue">{todosDue || ''}</span>
          {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
        </div>
      </li>
      <li role="treeitem" aria-selected={isActive({ kind: 'calendar' })}>
        <div
          class="item"
          class:active={isActive({ kind: 'calendar' })}
          onclick={() => store.selectView({ kind: 'calendar' })}
          onkeydown={(e) => e.key === 'Enter' && store.selectView({ kind: 'calendar' })}
          role="button"
          tabindex="0"
          title="Reminders, countdowns and daily notes by day"
        >
          <span class="disclosure-space"></span>
          <span class="icon"><Icon name="calendar" /></span>
          <span class="label">Calendar</span>
          {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
        </div>
      </li>
    </ul>

    {#if store.settings?.savedSearches?.length}
      <div class="section"><span>Saved Searches</span></div>
      <ul role="tree" aria-label="Saved searches">
        {#each store.settings.savedSearches as q (q)}
          <li role="treeitem" aria-selected={store.query.trim() === q}>
            <div
              class="item"
              class:active={store.query.trim() === q}
              onclick={() => store.runSavedSearch(q)}
              onkeydown={(e) => e.key === 'Enter' && store.runSavedSearch(q)}
              oncontextmenu={(e) => {
                e.preventDefault()
                store.menu = { x: e.clientX, y: e.clientY, items: [{ label: 'Remove Saved Search', icon: 'trash', danger: true, action: () => void store.toggleSavedSearch(q) }] }
              }}
              role="button"
              tabindex="0"
              title="Search: {q}"
            >
              <span class="disclosure-space"></span>
              <span class="icon"><Icon name="search" /></span>
              <span class="label">{q}</span>
              {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}

    {#if favorites.length}
      <div class="section"><span>Favourites</span></div>
      <ul role="tree" aria-label="Favourite folders">
        {#each favorites as path (path)}
          {@const view: View = { kind: 'folder', path }}
          <li role="treeitem" aria-selected={isActive(view)}>
            <div
              class="item"
              class:active={isActive(view)}
              class:drop={dropTarget === 'fav:' + path}
              ondragover={(e) => {
                if (!accepts(e)) return
                e.preventDefault()
                dropTarget = 'fav:' + path
              }}
              ondragleave={() => dropTarget === 'fav:' + path && (dropTarget = null)}
              ondrop={(e) => drop(path, e)}
              oncontextmenu={(e) => folderMenu(path, e)}
              onclick={() => store.selectView(view)}
              onkeydown={(e) => e.key === 'Enter' && store.selectView(view)}
              role="button"
              tabindex="0"
              title={path.split('/').join(' › ')}
            >
              <span class="disclosure-space"></span>
              <span class="icon" style:color={store.folderColor(path)}><Icon name="star" /></span>
              <span class="label">{path.split('/').pop()}</span>
              <span class="badge">{store.counts.folder.get(path) ?? 0}</span>
              {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}

    <div class="section">
      <span>Folders</span>
      <button class="icon-btn small" onclick={() => store.newFolder('')} aria-label="New folder" title="New folder">
        <Icon name="folder-plus" size={16} />
      </button>
    </div>
    <ul role="tree" aria-label="Your folders">
      {#each store.tree as node (node.path)}{@render folderRow(node)}{/each}
      {#if store.tree.length === 0}
        <li class="hint">Folders you create show up here.</li>
      {/if}
    </ul>

    {#if store.tags.length}
      <div class="section">
        <button class="section-toggle" onclick={() => (tagsOpen = !tagsOpen)} aria-expanded={tagsOpen}>
          <span class="disclosure" class:open={tagsOpen}><Icon name="chevron-right" size={11} stroke={2.4} /></span>
          <span>Tags</span>
        </button>
      </div>
      {#if tagsOpen}
        <ul role="tree" aria-label="Tags" class="tags">
          {#each store.tags as t (t.tag)}
            {@const view: View = { kind: 'tag', tag: t.tag }}
            {@const depth = t.tag.split('/').length - 1}
            <li role="treeitem" aria-selected={isActive(view)}>
              <div
                class="item"
                class:active={isActive(view)}
                style:padding-left="{10 + depth * 14}px"
                onclick={() => store.selectView(view)}
                onkeydown={(e) => e.key === 'Enter' && store.selectView(view)}
                role="button"
                tabindex="0"
              >
                <span class="disclosure-space"></span>
                <span class="hash">#</span>
                <span class="label">{t.tag.split('/').pop()}</span>
                <span class="badge">{t.count}</span>
                {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </div>

  <!-- Always visible at the bottom, above sync and settings. -->
  <div class="bottom">
    <ul role="tree" aria-label="Recently Deleted" class="trash">
      <li role="treeitem" aria-selected={isActive({ kind: 'trash' })}>
        <div
          class="item"
          class:active={isActive({ kind: 'trash' })}
          class:drop={dropTarget === '.trash'}
          ondragover={(e) => {
            if (!e.dataTransfer?.types.includes('application/x-notter-note')) return
            e.preventDefault()
            dropTarget = '.trash'
          }}
          ondragleave={() => dropTarget === '.trash' && (dropTarget = null)}
          ondrop={(e) => {
            e.preventDefault()
            dropTarget = null
            const many = e.dataTransfer?.getData('application/x-notter-notes')
            const id = e.dataTransfer?.getData('application/x-notter-note')
            if (many) void store.deleteNotes(JSON.parse(many) as string[])
            else if (id) void store.deleteNote(id)
          }}
          onclick={() => store.selectView({ kind: 'trash' })}
          onkeydown={(e) => e.key === 'Enter' && store.selectView({ kind: 'trash' })}
          role="button"
          tabindex="0"
        >
          <span class="disclosure-space"></span>
          <span class="icon"><Icon name="trash" /></span>
          <span class="label">Recently Deleted</span>
          <span class="badge">{store.counts.trash || ''}</span>
          {#if store.narrow}<span class="chev"><Icon name="chevron-right" size={16} /></span>{/if}
        </div>
      </li>
    </ul>
  </div>

  <footer>
    <SyncStatus />
    <button class="icon-btn" onclick={() => (store.settingsOpen = true)} aria-label="Settings" title="Settings">
      <Icon name="gear" />
    </button>
  </footer>
</nav>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--sidebar-bg);
    min-width: 0;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 10px 6px 18px;
    min-height: 52px;
  }

  .app-name {
    font-weight: 700;
    font-size: 0.95rem;
    color: var(--text-muted);
    letter-spacing: 0.01em;
  }

  /* Today's note: next to the hide-folders button. */
  .today {
    margin-left: auto;
  }

  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 0 8px 12px;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .section {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 14px 2px 4px 12px;
    font-size: 0.75rem;
    font-weight: 700;
    color: var(--text-muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius);
    color: var(--text);
    cursor: default;
    outline: none;
    transition: background-color 120ms ease;
  }

  .item:hover {
    background: var(--hover);
  }

  .item:focus-visible {
    box-shadow: 0 0 0 2px var(--accent) inset;
  }

  .item.active {
    background: var(--selected);
  }

  .item.active .icon {
    color: var(--accent);
  }

  .item.drop {
    background: var(--accent-soft);
    box-shadow: 0 0 0 2px var(--accent) inset;
  }

  .icon {
    display: inline-flex;
    color: var(--accent);
    opacity: 0.9;
  }

  .label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 0.92rem;
  }

  .badge {
    font-size: 0.8rem;
    color: var(--text-muted);
  }

  .hidden-mark {
    display: inline-flex;
    color: var(--text-muted);
    opacity: 0.8;
  }

  .chev {
    display: inline-flex;
    color: var(--text-muted);
  }

  .disclosure,
  .disclosure-space {
    width: 14px;
    height: 14px;
    flex-shrink: 0;
  }

  .disclosure {
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-muted);
    cursor: pointer;
    transition: transform 150ms ease;
  }

  .disclosure.open {
    transform: rotate(90deg);
  }

  .section-toggle {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: -16px;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    letter-spacing: inherit;
    text-transform: inherit;
    cursor: pointer;
  }

  .hash {
    width: 18px;
    text-align: center;
    color: var(--accent);
    font-weight: 700;
    opacity: 0.9;
  }

  .hint {
    padding: 4px 12px;
    font-size: 0.8rem;
    color: var(--text-muted);
  }

  .bottom {
    padding: 6px 8px;
    border-top: 1px solid var(--border);
  }

  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 2px 10px calc(8px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px))) 14px;
  }

  @media (pointer: coarse) {
    .item {
      height: 44px;
      font-size: 1rem;
    }
  }
</style>
