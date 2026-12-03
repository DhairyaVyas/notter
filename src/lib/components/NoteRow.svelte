<script lang="ts">
  import type { NoteMeta } from '../api'
  import { daysLeft, rowDate } from '../dates'
  import { store, type ReminderLabel } from '../store.svelte'
  import { inFolder, isTemplate, templatesFolder } from '../templates'
  import { highlight } from '../text'
  import Icon from './Icon.svelte'

  let {
    note,
    snippet,
    selected,
    terms,
    swipeable,
    checkbox = false,
    showFolder = false,
    when = undefined,
    onselect,
    onmenu,
    onpin,
    ondelete,
    onopen = undefined,
  }: {
    note: NoteMeta
    snippet: string | null
    selected: boolean
    terms: string[]
    swipeable: boolean
    /** Phones, while ticking notes: a tick circle in front of the note. */
    checkbox?: boolean
    /** Show the note's folder path on a third line (search results, All Notes). */
    showFolder?: boolean
    /** The Reminders list: when its next reminder goes off (shown instead of the date). */
    when?: ReminderLabel

    onselect: (e?: MouseEvent) => void
    onmenu: (x: number, y: number) => void
    onpin: () => void
    ondelete: () => void
    /** Double-click: open the note in its own window (computers). */
    onopen?: () => void
  } = $props()

  const title = $derived(note.title || 'New Note')
  const secondLine = $derived(note.locked ? 'Locked' : (snippet ?? (note.preview || 'No additional text')))
  const date = $derived(
    note.deleted != null
      ? `${daysLeft(note.deleted)} days`
      : rowDate(store.settings?.sortBy === 'created' ? note.created : note.updated),
  )
  const folderPath = $derived(note.folder ? note.folder.split('/').join(' › ') : 'Notes')
  const folderColor = $derived(note.folder ? store.folderColor(note.folder) : null)
  /** Notes in the templates folder are marked (in All Notes, search, …; not in the templates folder itself). */
  const template = $derived(
    isTemplate(note, store.settings) && !(store.view.kind === 'folder' && inFolder(store.view.path, templatesFolder(store.settings))),
  )

  // Swipe (touch): right = pin, left = delete.
  let dx = $state(0)
  let dragging = $state(false)
  let start: { x: number; y: number; id: number } | null = null
  let horizontal = false
  const THRESHOLD = 80

  function down(e: PointerEvent) {
    if (!swipeable || e.pointerType === 'mouse') return
    start = { x: e.clientX, y: e.clientY, id: e.pointerId }
    horizontal = false
  }
  function move(e: PointerEvent) {
    if (!start || e.pointerId !== start.id) return
    const mx = e.clientX - start.x
    const my = e.clientY - start.y
    if (!horizontal) {
      if (Math.abs(my) > 10) {
        start = null
        return
      }
      if (Math.abs(mx) < 10) return
      horizontal = true
      dragging = true
      ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    }
    dx = Math.max(-140, Math.min(140, mx))
  }
  function up() {
    if (!start) return
    start = null
    if (dragging) {
      if (dx > THRESHOLD) onpin()
      else if (dx < -THRESHOLD) ondelete()
    }
    dragging = false
    dx = 0
  }
  function click(e: MouseEvent) {
    if (horizontal) {
      e.preventDefault()
      horizontal = false
      return
    }
    onselect(e)
  }
  function dragstart(e: DragEvent) {
    // Dragging one of several selected notes drags them all.
    const ids = store.targetsFor(note.id)
    if (ids.length > 1) e.dataTransfer?.setData('application/x-notter-notes', JSON.stringify(ids))
    e.dataTransfer?.setData('application/x-notter-note', note.id)
    e.dataTransfer?.setData('text/plain', title)
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
  }
</script>

<div class="wrap" class:swiping={dragging}>
  {#if dragging}
    <div class="action pin" class:armed={dx > THRESHOLD} style:opacity={Math.min(1, dx / THRESHOLD)}>
      <Icon name={note.pinned ? 'unpin' : 'pin'} size={20} />
    </div>
    <div class="action del" class:armed={dx < -THRESHOLD} style:opacity={Math.min(1, -dx / THRESHOLD)}>
      <Icon name="trash" size={20} />
    </div>
  {/if}
  <div
    class="row"
    class:selected
    role="option"
    aria-selected={selected}
    data-note={note.id}
    tabindex={selected ? 0 : -1}
    draggable={note.deleted == null && !swipeable}
    style:transform={dx ? `translateX(${dx}px)` : undefined}
    onclick={click}
    ondblclick={(e) => {
      if (!onopen || e.ctrlKey || e.metaKey || e.shiftKey) return
      e.preventDefault()
      onopen()
    }}
    onkeydown={(e) => e.key === 'Enter' && onselect()}
    oncontextmenu={(e) => {
      e.preventDefault()
      onmenu(e.clientX, e.clientY)
    }}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    ondragstart={dragstart}
    data-note-id={note.id}
  >
    {#if checkbox}
      <span class="tick" class:on={selected} aria-hidden="true">{#if selected}<Icon name="check" size={14} stroke={2.6} />{/if}</span>
    {/if}
    <div class="title">
      {#if note.pinned && note.deleted == null}<span class="pin-dot" aria-label="Pinned"><Icon name="pin" size={12} stroke={2} /></span>{/if}
      {#if note.locked}<span class="pin-dot" aria-label="Locked"><Icon name="lock" size={12} stroke={2} /></span>{/if}
      {#if template}<span class="template-label">Template</span>{/if}
      {#each highlight(title, terms) as seg, i (i)}{#if seg.match}<mark>{seg.text}</mark>{:else}{seg.text}{/if}{/each}
    </div>
    <div class="meta">
      {#if when}
        <span class="date when" class:overdue={when.overdue} title={when.overdue ? 'Overdue' : 'Reminder'}>
          <Icon name="alarm" size={12} stroke={2} />{when.label}
        </span>
      {:else}
        <span class="date">{date}</span>
      {/if}
      <span class="preview">
        {#each highlight(secondLine, terms) as seg, i (i)}{#if seg.match}<mark>{seg.text}</mark>{:else}{seg.text}{/if}{/each}
      </span>
    </div>
    {#if showFolder}
      <div class="folder" title={folderPath}>
        <span class="folder-icon" style:color={folderColor}><Icon name="folder" size={13} stroke={1.9} /></span>
        <span class="folder-path">{folderPath}</span>
      </div>
    {/if}
  </div>
</div>

<style>
  .wrap {
    position: relative;
    height: 100%;
    padding: 0 8px;
    overflow: hidden;
  }

  .row {
    position: relative;
    height: calc(100% - 2px);
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 2px;
    padding: 0 12px;
    border-radius: var(--radius);
    cursor: default;
    background: var(--list-bg);
    transition:
      background-color 120ms ease,
      transform 180ms ease;
    outline: none;
  }

  .swiping .row {
    transition: none;
  }

  .row:hover {
    background: var(--hover);
  }

  .row.selected {
    background: var(--selected);
  }

  .row:has(> .tick) {
    padding-left: 48px;
  }
  .tick {
    position: absolute;
    left: 14px;
    top: 50%;
    width: 22px;
    height: 22px;
    margin-top: -11px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    border: 2px solid var(--text-muted);
    color: #fff;
  }
  .tick.on {
    border-color: var(--accent);
    background: var(--accent);
  }

  .row:focus-visible {
    box-shadow: 0 0 0 2px var(--accent) inset;
  }

  .title {
    font-weight: 600;
    font-size: 0.95rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text);
  }

  .pin-dot {
    color: var(--accent);
    margin-right: 4px;
    vertical-align: -1px;
    display: inline-flex;
  }

  .meta {
    display: flex;
    gap: 8px;
    font-size: 0.82rem;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
  }

  .folder {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 0.78rem;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
  }

  .folder-icon {
    display: inline-flex;
    color: var(--accent);
    flex-shrink: 0;
  }

  .template-label {
    display: inline-block;
    margin-right: 5px;
    padding: 0 5px;
    border-radius: 4px;
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 0.68rem;
    font-weight: 700;
    line-height: 1.5;
    vertical-align: 1px;
    letter-spacing: 0.02em;
    text-transform: uppercase;
  }

  .folder-path {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .date {
    color: var(--text);
    opacity: 0.75;
    flex-shrink: 0;
  }

  .date.when {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    color: var(--accent);
    opacity: 1;
    font-weight: 500;
  }

  .date.when.overdue {
    color: var(--danger, #d6453d);
  }

  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  mark {
    background: var(--mark);
    color: inherit;
    border-radius: 3px;
    padding: 0 1px;
  }

  .action {
    position: absolute;
    top: 0;
    bottom: 2px;
    width: 50%;
    display: flex;
    align-items: center;
    padding: 0 26px;
    color: white;
    border-radius: var(--radius);
    transition: filter 120ms;
  }

  .action.pin {
    left: 8px;
    background: var(--accent);
  }

  .action.del {
    right: 8px;
    justify-content: flex-end;
    background: var(--danger);
  }

  .action.armed {
    filter: brightness(1.1);
  }

  @media (prefers-reduced-motion: reduce) {
    .row {
      transition: none;
    }
  }
</style>
