<script lang="ts">
  // The note's headings (Title, Heading, Subheading) as a clickable outline,
  // with a line where the note has a divider between them.
  // The heading currently at the top of the note is highlighted.
  import { untrack } from 'svelte'
  import type { NotterEditor, OutlineItem } from '../editor'

  let { editor, scroller }: { editor: NotterEditor | null; scroller: HTMLElement | undefined } = $props()

  let items = $state.raw<OutlineItem[]>([])
  let current = $state(-1)

  $effect(() => {
    const ed = editor
    if (!ed) {
      items = []
      return
    }
    items = ed.outline()
    const off = ed.onOutlineChange((next) => {
      items = next
      untrack(updateCurrent)
    })
    untrack(updateCurrent)
    return off
  })

  $effect(() => {
    const el = scroller
    if (!el) return
    let frame = 0
    const onScroll = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(updateCurrent)
    }
    el.addEventListener('scroll', onScroll, { passive: true })
    return () => {
      cancelAnimationFrame(frame)
      el.removeEventListener('scroll', onScroll)
    }
  })

  function updateCurrent() {
    if (!editor || !scroller || !items.length) {
      current = -1
      return
    }
    const top = scroller.getBoundingClientRect().top + 72
    let found = -1
    for (let i = 0; i < items.length; i++) {
      const el = editor.headingElement(items[i].pos)
      if (!el) continue
      if (el.getBoundingClientRect().top <= top) found = i
      else break
    }
    current = found === -1 ? 0 : found
  }

  function go(item: OutlineItem) {
    editor?.goToHeading(item.pos)
  }
</script>

<nav class="outline-panel" aria-label="Outline">
  <div class="head">Outline</div>
  {#if items.length}
    <ul>
      {#each items as item, i (i)}
        {#if item.level === 0}
          <li class="divider" role="separator"></li>
        {:else}
          <li>
            <button class="lvl{item.level}" class:current={i === current} onclick={() => go(item)} title={item.text}>{item.text}</button>
          </li>
        {/if}
      {/each}
    </ul>
  {:else}
    <p class="empty">Headings in this note show up here. Use Title, Heading or Subheading from the <b>Aa</b> menu, or type <b>/heading</b>.</p>
  {/if}
</nav>

<style>
  .outline-panel {
    width: 210px;
    flex-shrink: 0;
    height: 100%;
    overflow-y: auto;
    padding: 8px 8px 24px;
    font-size: 0.84rem;
  }

  .head {
    padding: 4px 10px 8px;
    font-size: 0.72rem;
    font-weight: 700;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  button {
    display: block;
    width: 100%;
    padding: 5px 10px;
    border: 0;
    border-left: 2px solid transparent;
    border-radius: 0 6px 6px 0;
    background: none;
    color: var(--text-muted);
    font: inherit;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }

  button:hover {
    background: var(--hover);
    color: var(--text);
  }

  button.current {
    color: var(--text);
    border-left-color: var(--accent);
    background: var(--accent-soft);
  }

  .lvl1 {
    font-weight: 600;
    color: var(--text);
  }

  .lvl2 {
    padding-left: 18px;
  }

  .lvl3 {
    padding-left: 30px;
    font-size: 0.8rem;
  }

  .divider {
    height: 1px;
    margin: 6px 10px;
    background: var(--border);
  }

  .empty {
    margin: 0;
    padding: 4px 10px;
    color: var(--text-muted);
    line-height: 1.5;
  }
</style>
