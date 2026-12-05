<script lang="ts">
  import type { ActiveState, BlockType, ListType, NotterEditor } from '../editor'
  import { store } from '../store.svelte'
  import { tableMenuItems } from '../tableMenu'
  import Icon from './Icon.svelte'

  let {
    editor,
    active,
    onlink,
    onimage,
    onfile,
    onsketch,
    compact,
  }: {
    editor: NotterEditor | null
    active: ActiveState | null
    onlink: () => void
    onimage: () => void
    onfile: () => void
    onsketch: () => void
    compact: boolean
  } = $props()

  const blocks: { type: BlockType; label: string }[] = [
    { type: 'title', label: 'Title' },
    { type: 'heading', label: 'Heading' },
    { type: 'subheading', label: 'Subheading' },
    { type: 'body', label: 'Body' },
    { type: 'mono', label: 'Monospaced' },
  ]

  const isMac = $derived(store.info?.platform === 'macos')
  const mod = $derived(isMac ? '⌘' : 'Ctrl+')

  const lists = $derived<{ type: ListType; icon: string; label: string; title: string }[]>([
    { type: 'checklist', icon: 'checklist', label: 'Checklist', title: `Checklist (${mod}Shift+L)` },
    { type: 'bulleted', icon: 'list-bullet', label: 'Bulleted list', title: 'Bulleted list' },
    { type: 'dashed', icon: 'list-dash', label: 'Dashed list', title: 'Dashed list' },
    { type: 'numbered', icon: 'list-number', label: 'Numbered list', title: 'Numbered list' },
  ])

  /** Settings → Editor → Formatting bar: lists and inserting grouped behind one button each (the default). */
  const simple = $derived(store.settings?.toolbar !== 'full')
  /** The list the caret is in; the grouped list button shows it (a checklist when there's none). */
  const list = $derived(lists.find((l) => l.type === active?.list) ?? lists[0])

  function blockMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    store.menu = {
      x: r.left,
      y: r.bottom + 4,
      items: blocks.map((b) => ({
        label: (active?.block === b.type ? '✓ ' : ' ') + b.label,
        action: () => {
          editor?.setBlock(b.type)
          editor?.focus()
        },
      })),
    }
  }

  /** In a table: its menu (add/delete/sort rows and columns); elsewhere: a new 3×3 table. */
  function tableButton(el: HTMLElement) {
    if (!editor) return
    if (!active?.table) {
      editor.insertTable(3, 3)
      return
    }
    const r = el.getBoundingClientRect()
    // At the bottom of a phone screen the menu opens upwards, above the bar.
    const top = (el.closest('[role="toolbar"]')?.parentElement ?? el).getBoundingClientRect().top
    store.menu = { x: r.left, y: compact ? top - 4 : r.bottom + 4, above: compact, items: tableMenuItems(editor) }
  }

  function run(fn: (ed: NotterEditor) => void) {
    return () => {
      if (editor) fn(editor)
    }
  }

  // -- grouped buttons (simple bar) ------------------------------------------------
  // With a mouse, hovering a group shows its options and clicking the list button
  // uses the list shown on it. Touch screens have no hover: a tap shows the options.

  type Group = 'lists' | 'insert'
  let group = $state<Group | null>(null)
  let anchor = $state<DOMRect | null>(null)
  let pointer = 'mouse'
  let openTimer: ReturnType<typeof setTimeout> | undefined
  let closeTimer: ReturnType<typeof setTimeout> | undefined

  function show(g: Group, el: HTMLElement) {
    clearTimeout(closeTimer)
    anchor = el.getBoundingClientRect()
    group = g
  }

  function close() {
    clearTimeout(openTimer)
    clearTimeout(closeTimer)
    group = null
  }

  function hoverIn(g: Group, e: PointerEvent) {
    if (e.pointerType !== 'mouse') return
    const el = e.currentTarget as HTMLElement
    clearTimeout(closeTimer)
    clearTimeout(openTimer)
    openTimer = setTimeout(() => show(g, el), group ? 0 : 150)
  }

  function hoverOut(e: PointerEvent) {
    if (e.pointerType !== 'mouse') return
    clearTimeout(openTimer)
    closeTimer = setTimeout(close, 250)
  }

  function toggle(g: Group, el: HTMLElement) {
    if (group === g) close()
    else show(g, el)
  }

  function listButton(e: MouseEvent) {
    if (pointer !== 'mouse') return toggle('lists', e.currentTarget as HTMLElement)
    close()
    editor?.toggleList(list.type)
  }

  /** A click keeps open what pointing at it opened; a tap opens or closes. */
  function insertButton(el: HTMLElement) {
    clearTimeout(openTimer)
    if (pointer === 'mouse') show('insert', el)
    else toggle('insert', el)
  }

  function pick(fn: () => void) {
    return () => {
      close()
      fn()
    }
  }

  const inserts = $derived([
    {
      icon: 'table',
      label: active?.table ? 'Table Options…' : 'Table',
      action: (el: HTMLElement) => tableButton(el),
    },
    { icon: 'link', label: active?.link ? 'Edit Link…' : 'Link…', action: onlink },
    { icon: 'image', label: 'Picture…', action: onimage },
    { icon: 'attach', label: 'File or PDF…', action: onfile },
    { icon: 'sketch', label: 'Sketch…', action: onsketch },
  ])

  /** Keeps the options on screen (a group near the right edge). */
  function fit(node: HTMLElement) {
    const r = node.getBoundingClientRect()
    const over = r.right - (window.innerWidth - 8)
    if (over > 0) node.style.left = `${Math.max(8, r.left - over)}px`
  }

  function outside(e: PointerEvent) {
    if (!group) return
    const t = e.target as Element | null
    if (t?.closest('.group-pop, [data-group]')) return
    close()
  }
</script>

<svelte:window
  onpointerdown={outside}
  onkeydown={(e) => {
    if (group && e.key === 'Escape') {
      e.preventDefault()
      close()
    }
  }}
  onresize={close}
/>

<!-- Clicking a button must not take focus (and the selection) away from the note. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="toolbar"
  class:compact
  role="toolbar"
  aria-label="Formatting"
  tabindex="-1"
  onmousedown={(e) => e.preventDefault()}
  onpointerdown={(e) => (pointer = e.pointerType)}
  onscroll={close}
>
  <button class="icon-btn text" onclick={blockMenu} aria-label="Text style" title="Text style">
    <span class="aa">Aa</span>
  </button>
  <span class="sep"></span>
  <button class="icon-btn text" class:active={active?.bold} onclick={run((ed) => ed.toggleMark('bold'))} aria-label="Bold" aria-pressed={active?.bold} title="Bold ({mod}B)"><b>B</b></button>
  <button class="icon-btn text" class:active={active?.italic} onclick={run((ed) => ed.toggleMark('italic'))} aria-label="Italic" aria-pressed={active?.italic} title="Italic ({mod}I)"><i>I</i></button>
  <button class="icon-btn text" class:active={active?.underline} onclick={run((ed) => ed.toggleMark('underline'))} aria-label="Underline" aria-pressed={active?.underline} title="Underline ({mod}U)"><u>U</u></button>
  <button class="icon-btn text" class:active={active?.strike} onclick={run((ed) => ed.toggleMark('strike'))} aria-label="Strikethrough" aria-pressed={active?.strike} title="Strikethrough"><s>S</s></button>
  <button class="icon-btn" class:active={!!active?.highlight || !!active?.textColor} onclick={(e) => editor?.openColorPalette(e.currentTarget as HTMLElement)} aria-label="Highlight and text colour" aria-haspopup="dialog" title="Highlight and text colour ({mod}Shift+H highlights)"><Icon name="marker" /></button>
  <span class="sep"></span>
  {#if simple}
    <button
      class="icon-btn grouped"
      class:active={!!active?.list}
      class:open={group === 'lists'}
      data-group="lists"
      onclick={listButton}
      onpointerenter={(e) => hoverIn('lists', e)}
      onpointerleave={hoverOut}
      aria-label="{list.label} (more list types)"
      aria-haspopup="menu"
      aria-expanded={group === 'lists'}
      title={list.title}
    >
      <Icon name={list.icon} /><span class="more" aria-hidden="true"></span>
    </button>
    <button
      class="icon-btn grouped"
      class:active={!!active?.table || !!active?.link}
      class:open={group === 'insert'}
      data-group="insert"
      onclick={(e) => insertButton(e.currentTarget as HTMLElement)}
      onpointerenter={(e) => hoverIn('insert', e)}
      onpointerleave={hoverOut}
      aria-label="Insert"
      aria-haspopup="menu"
      aria-expanded={group === 'insert'}
      title="Insert a table, link, picture, file or sketch"
    >
      <Icon name="plus" /><span class="more" aria-hidden="true"></span>
    </button>
  {:else}
    {#each lists as l (l.type)}
      <button class="icon-btn" class:active={active?.list === l.type} onclick={run((ed) => ed.toggleList(l.type))} aria-label={l.label} aria-pressed={active?.list === l.type} title={l.title}><Icon name={l.icon} /></button>
    {/each}
    <span class="sep"></span>
    <button
      class="icon-btn"
      class:active={!!active?.table}
      onclick={(e) => tableButton(e.currentTarget as HTMLElement)}
      aria-label={active?.table ? 'Table options' : 'Insert table'}
      aria-haspopup={active?.table ? 'menu' : undefined}
      title={active?.table ? 'Table: add, delete or sort rows and columns' : 'Table'}><Icon name="table" /></button>
    <button class="icon-btn" class:active={active?.link} onclick={onlink} aria-label="Link" title="Link"><Icon name="link" /></button>
    <button class="icon-btn" onclick={onimage} aria-label="Insert image" title="Image"><Icon name="image" /></button>
  {/if}
  {#if !compact}
    <span class="sep"></span>
    {@render history()}
  {/if}
</div>
{#if compact}
  <!-- Phones: always in reach at the right end, outside the part that scrolls. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="history" role="group" aria-label="Undo and redo" onmousedown={(e) => e.preventDefault()}>
    {@render history()}
  </div>
{/if}

{#if group && anchor}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="group-pop"
    class:row={group === 'lists'}
    role="menu"
    tabindex="-1"
    aria-label={group === 'lists' ? 'List types' : 'Insert'}
    style:left="{anchor.left}px"
    style:top={compact ? null : `${anchor.bottom + 6}px`}
    style:bottom={compact ? `${window.innerHeight - anchor.top + 6}px` : null}
    use:fit
    onmousedown={(e) => e.preventDefault()}
    onpointerenter={() => clearTimeout(closeTimer)}
    onpointerleave={hoverOut}
  >
    {#if group === 'lists'}
      {#each lists as l (l.type)}
        <button
          class="icon-btn"
          class:active={active?.list === l.type}
          role="menuitemradio"
          aria-checked={active?.list === l.type}
          onclick={pick(run((ed) => ed.toggleList(l.type)))}
          aria-label={l.label}
          title={l.title}><Icon name={l.icon} /></button>
      {/each}
    {:else}
      {#each inserts as item (item.icon)}
        <button class="item" role="menuitem" onclick={(e) => { const el = e.currentTarget as HTMLElement; close(); item.action(el) }}>
          <Icon name={item.icon} size={16} /><span>{item.label}</span>
        </button>
      {/each}
    {/if}
  </div>
{/if}

{#snippet history()}
  <button class="icon-btn" disabled={!active?.canUndo} onclick={run((ed) => ed.undo())} aria-label="Undo" title="Undo ({mod}Z)"><Icon name="undo" /></button>
  <button class="icon-btn" disabled={!active?.canRedo} onclick={run((ed) => ed.redo())} aria-label="Redo" title="Redo"><Icon name="redo" /></button>
{/snippet}

<style>
  .toolbar {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 2px;
    overflow-x: auto;
    scrollbar-width: none;
  }

  .toolbar::-webkit-scrollbar {
    display: none;
  }

  .toolbar.compact {
    justify-content: flex-start;
    gap: 0;
  }
  /* Phones: the simple bar fits a 412-point-wide screen without scrolling. */
  .toolbar.compact .icon-btn {
    width: 36px;
  }
  .toolbar.compact .sep {
    margin: 0 2px;
  }

  .text {
    font-size: 0.98rem;
    color: var(--text-muted);
  }

  .aa {
    font-weight: 600;
    font-size: 0.95rem;
    letter-spacing: -0.02em;
  }

  /* A small corner mark: this button has more options. */
  .grouped {
    position: relative;
  }
  .more {
    position: absolute;
    right: 3px;
    bottom: 3px;
    width: 0;
    height: 0;
    border-left: 4px solid transparent;
    border-bottom: 4px solid currentColor;
    opacity: 0.55;
  }
  .grouped.open {
    background: var(--hover);
  }

  .group-pop {
    position: fixed;
    z-index: 41;
    display: flex;
    flex-direction: column;
    min-width: 200px;
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    box-shadow: var(--shadow-lg);
  }
  .group-pop.row {
    flex-direction: row;
    min-width: 0;
    gap: 2px;
  }
  .item {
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
  .item:hover,
  .item:focus-visible {
    background: var(--accent);
    color: white;
    outline: none;
  }
  /* Fingers need bigger targets. */
  @media (pointer: coarse) {
    .item {
      min-height: 44px;
      font-size: 0.95rem;
    }
    .group-pop.row .icon-btn {
      width: 44px;
      height: 44px;
    }
  }

  .history {
    display: flex;
    align-items: center;
    flex-shrink: 0;
    gap: 2px;
    margin-left: 4px;
    padding-left: 4px;
    border-left: 1px solid var(--border);
  }
  .sep {
    width: 1px;
    height: 18px;
    margin: 0 4px;
    background: var(--border);
    flex-shrink: 0;
  }
</style>
