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
    compact,
  }: {
    editor: NotterEditor | null
    active: ActiveState | null
    onlink: () => void
    onimage: () => void
    compact: boolean
  } = $props()

  const blocks: { type: BlockType; label: string }[] = [
    { type: 'title', label: 'Title' },
    { type: 'heading', label: 'Heading' },
    { type: 'subheading', label: 'Subheading' },
    { type: 'body', label: 'Body' },
    { type: 'mono', label: 'Monospaced' },
  ]

  const lists: { type: ListType; icon: string; label: string }[] = [
    { type: 'bulleted', icon: 'list-bullet', label: 'Bulleted list' },
    { type: 'dashed', icon: 'list-dash', label: 'Dashed list' },
    { type: 'numbered', icon: 'list-number', label: 'Numbered list' },
  ]

  const isMac = $derived(store.info?.platform === 'macos')
  const mod = $derived(isMac ? '⌘' : 'Ctrl+')

  function blockMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    store.menu = {
      x: r.left,
      y: r.bottom + 4,
      items: blocks.map((b) => ({
        label: (active?.block === b.type ? '✓ ' : ' ') + b.label,
        action: () => {
          editor?.setBlock(b.type)
          editor?.focus()
        },
      })),
    }
  }

  /** In a table: its menu (add/delete/sort rows and columns); elsewhere: a new 3×3 table. */
  function tableButton(e: MouseEvent) {
    if (!editor) return
    if (!active?.table) {
      editor.insertTable(3, 3)
      return
    }
    const button = e.currentTarget as HTMLElement
    const r = button.getBoundingClientRect()
    // At the bottom of a phone screen the menu opens upwards, above the bar.
    const top = (button.closest('[role="toolbar"]')?.parentElement ?? button).getBoundingClientRect().top
    store.menu = { x: r.left, y: compact ? top - 4 : r.bottom + 4, above: compact, items: tableMenuItems(editor) }
  }

  function run(fn: (ed: NotterEditor) => void) {
    return () => {
      if (editor) fn(editor)
    }
  }
</script>

<!-- Clicking a button must not take focus (and the selection) away from the note. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="toolbar" class:compact role="toolbar" aria-label="Formatting" tabindex="-1" onmousedown={(e) => e.preventDefault()}>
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
  <button class="icon-btn" class:active={active?.list === 'checklist'} onclick={run((ed) => ed.toggleList('checklist'))} aria-label="Checklist" aria-pressed={active?.list === 'checklist'} title="Checklist ({mod}Shift+L)"><Icon name="checklist" /></button>
  {#each lists as l (l.type)}
    <button class="icon-btn" class:active={active?.list === l.type} onclick={run((ed) => ed.toggleList(l.type))} aria-label={l.label} aria-pressed={active?.list === l.type} title={l.label}><Icon name={l.icon} /></button>
  {/each}
  <span class="sep"></span>
  <button
    class="icon-btn"
    class:active={!!active?.table}
    onclick={tableButton}
    aria-label={active?.table ? 'Table options' : 'Insert table'}
    aria-haspopup={active?.table ? 'menu' : undefined}
    title={active?.table ? 'Table: add, delete or sort rows and columns' : 'Table'}><Icon name="table" /></button>
  <button class="icon-btn" class:active={active?.link} onclick={onlink} aria-label="Link" title="Link"><Icon name="link" /></button>
  <button class="icon-btn" onclick={onimage} aria-label="Insert image" title="Image"><Icon name="image" /></button>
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
