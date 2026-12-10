<script lang="ts">
  // ••• → Show as Board: the note's "## Headings" as columns, the list items
  // under them as cards (board.ts). With a mouse, drag a card to move it;
  // on a phone, tap it for "Move to…". Each change is an ordinary edit of
  // the note (one undo step), so it saves and syncs as usual.
  import { addCard, addColumn, makeBoard, moveCard, parseBoard, toggleCard, type BoardCard } from '../board'
  import { countdownDay, reminderLabel, scanWhen, sinceLabel, shortTimeFormat } from '../editor/whenscan'
  import { store, type MenuItem } from '../store.svelte'
  import Icon from './Icon.svelte'

  let { markdown, onchange, onexit }: { markdown: string; onchange: (md: string) => void; onexit: () => void } = $props()

  const columns = $derived(parseBoard(markdown))
  /** The note's title (its first line, "# Title"), shown above the columns. */
  const title = $derived(/^#[ \t]+(.+)$/m.exec(markdown.split('\n', 1)[0] ?? '')?.[1]?.trim() ?? '')
  const timeFormat = $derived(store.settings?.timeFormat ?? 'HH:mm')

  /** A card's text as shown: Markdown marks left out, pills as their labels. */
  function shown(text: string): string {
    const now = new Date()
    let out = ''
    let last = 0
    for (const m of scanWhen(text)) {
      out += text.slice(last, m.from)
      out +=
        m.kind === 'reminder'
          ? `⏰ ${reminderLabel(m.date, now, timeFormat)}`
          : m.kind === 'countdown'
            ? `⏳ ${countdownDay(m.date, m.timed, now, shortTimeFormat(timeFormat))}`
            : `⏱ ${sinceLabel(m.date, now)}`
      last = m.to
    }
    out += text.slice(last)
    return out
      .replace(/\[\[([^\]|]*)\|([^\]]*)\]\]/g, '$2')
      .replace(/\[\[([^\]]*)\]\]/g, '$1')
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/(\*\*|__|~~|==|`)/g, '')
  }

  // ---- adding

  let adding = $state<number | null>(null)
  let newText = $state('')
  let addingColumn = $state(false)
  let newColumn = $state('')

  function submitCard(column: number) {
    if (newText.trim()) onchange(addCard(markdown, column, newText))
    newText = ''
  }

  function submitColumn() {
    if (newColumn.trim()) onchange(addColumn(markdown, newColumn))
    newColumn = ''
    addingColumn = false
  }

  const focusOnMount = (el: HTMLElement) => el.focus()

  // ---- moving: drag with a mouse, a menu on a phone

  let drag = $state<{ column: number; card: number; x: number; y: number; dx: number; dy: number; w: number; moved: boolean } | null>(null)
  let drop = $state<{ column: number; card: number } | null>(null)
  /** The click that ends a drag isn't a tap. */
  let justDragged = false

  function cardDown(e: PointerEvent, column: number, card: number) {
    if (e.pointerType !== 'mouse' || e.button !== 0) return
    if ((e.target as Element).closest('.box')) return
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    drag = { column, card, x: e.clientX, y: e.clientY, dx: e.clientX - r.left, dy: e.clientY - r.top, w: r.width, moved: false }
    window.addEventListener('pointermove', dragMove)
    window.addEventListener('pointerup', dragEnd, { once: true })
  }

  function dragMove(e: PointerEvent) {
    if (!drag) return
    if (!drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 5) return
    drag = { ...drag, moved: true, x: e.clientX, y: e.clientY }
    // The column under the pointer, and the card it's above.
    const colEl = document.elementsFromPoint(e.clientX, e.clientY).find((el) => el.classList.contains('column')) as HTMLElement | undefined
    if (!colEl) return void (drop = null)
    const column = Number(colEl.dataset.column)
    const cards = [...colEl.querySelectorAll<HTMLElement>('.card:not(.dragging)')]
    let index = cards.findIndex((c) => {
      const r = c.getBoundingClientRect()
      return e.clientY < r.top + r.height / 2
    })
    if (index < 0) index = cards.length
    // Indexes count the dragged card when it's in this column.
    const real = cards[index] ? Number(cards[index].dataset.card) : columns[column].cards.length
    drop = { column, card: real }
  }

  function dragEnd() {
    window.removeEventListener('pointermove', dragMove)
    const d = drag
    const target = drop
    drag = null
    drop = null
    if (d?.moved) {
      justDragged = true
      setTimeout(() => (justDragged = false))
    }
    if (!d?.moved || !target) return
    if (target.column === d.column && (target.card === d.card || target.card === d.card + 1)) return
    onchange(moveCard(markdown, { column: d.column, card: d.card }, target))
  }

  function cardClick(e: MouseEvent, column: number, card: number, c: BoardCard) {
    if ((e.target as Element).closest('.box') || justDragged) return
    // A mouse moves cards by dragging (a click also opens the menu); a tap opens the menu.
    const items: MenuItem[] = columns
      .map((col, i) => ({ col, i }))
      .filter(({ i }) => i !== column)
      .map(({ col, i }) => ({ label: `Move to ${col.title}`, icon: 'arrow-right', action: () => onchange(moveCard(markdown, { column, card }, { column: i, card: columns[i].cards.length })) }))
    if (c.checked !== null) items.push({ label: c.checked ? 'Untick' : 'Tick', icon: 'check', action: () => onchange(toggleCard(markdown, column, card)) })
    items.push({ label: 'Show as Note', icon: 'list', action: onexit })
    store.menu = { x: e.clientX, y: e.clientY, items }
  }
</script>

<div class="board" class:dragging={drag?.moved}>
  {#if title}<h1 class="title">{title}</h1>{/if}
  {#if !columns.length}
    <div class="start">
      <p>A board shows this note's headings (<b>## To do</b>, <b>## Done</b> …) as columns and the list items under them as cards.</p>
      <button class="primary small" onclick={() => onchange(makeBoard(markdown))}>Make a Board</button>
      <button class="link-btn" onclick={onexit}>Show as Note</button>
    </div>
  {:else}
    <div class="columns">
      {#each columns as col, ci (col.heading)}
        <section class="column" class:target={drop?.column === ci} data-column={ci} aria-label={col.title}>
          <h3>{col.title} <span class="count">{col.cards.length}</span></h3>
          <div class="cards">
            {#each col.cards as c, i (c.from)}
              {#if drop && drop.column === ci && drop.card === i && drag?.moved}<div class="gap" aria-hidden="true"></div>{/if}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                class="card"
                class:done={c.checked === true}
                class:dragging={drag?.moved && drag.column === ci && drag.card === i}
                style={drag?.moved && drag.column === ci && drag.card === i ? `position: fixed; left: ${drag.x - drag.dx}px; top: ${drag.y - drag.dy}px; width: ${drag.w}px;` : ''}
                data-card={i}
                role="button"
                tabindex="0"
                onpointerdown={(e) => cardDown(e, ci, i)}
                onclick={(e) => cardClick(e, ci, i, c)}
              >
                {#if c.checked !== null}
                  <button
                    class="box"
                    role="checkbox"
                    aria-checked={c.checked}
                    aria-label={c.checked ? 'Untick' : 'Tick'}
                    onclick={() => onchange(toggleCard(markdown, ci, i))}
                  >
                    {#if c.checked}<Icon name="check" size={12} stroke={2.6} />{/if}
                  </button>
                {/if}
                <span class="text">{shown(c.text) || ' '}</span>
              </div>
            {/each}
            {#if drop && drop.column === ci && drop.card >= col.cards.length && drag?.moved}<div class="gap" aria-hidden="true"></div>{/if}
          </div>
          {#if adding === ci}
            <form
              class="add-form"
              onsubmit={(e) => {
                e.preventDefault()
                submitCard(ci)
              }}
            >
              <input
                use:focusOnMount
                bind:value={newText}
                placeholder="New card"
                aria-label="New card"
                onkeydown={(e) => e.key === 'Escape' && (adding = null)}
                onblur={() => {
                  submitCard(ci)
                  adding = null
                }}
              />
            </form>
          {:else}
            <button class="add" onclick={() => (adding = ci)}><Icon name="plus" size={14} /> Add</button>
          {/if}
        </section>
      {/each}
      <div class="column new-column">
        {#if addingColumn}
          <form
            class="add-form"
            onsubmit={(e) => {
              e.preventDefault()
              submitColumn()
            }}
          >
            <input
              use:focusOnMount
              bind:value={newColumn}
              placeholder="Column name"
              aria-label="Column name"
              onkeydown={(e) => e.key === 'Escape' && (addingColumn = false)}
              onblur={submitColumn}
            />
          </form>
        {:else}
          <button class="add" onclick={() => (addingColumn = true)}><Icon name="plus" size={14} /> Column</button>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .board {
    padding: 4px 24px 24px;
  }
  .title {
    margin: 4px 0 14px;
    font-size: 1.6em;
    font-weight: 700;
  }
  @media (max-width: 600px) {
    .board {
      padding: 4px 14px 24px;
    }
  }
  .board.dragging {
    cursor: grabbing;
    user-select: none;
    -webkit-user-select: none;
  }
  .start {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    max-width: 460px;
    color: var(--text-muted);
  }
  .columns {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    overflow-x: auto;
    padding-bottom: 8px;
    scroll-snap-type: x proximity;
  }
  .column {
    flex: 0 0 240px;
    padding: 8px;
    border-radius: 12px;
    background: color-mix(in srgb, var(--text) 4%, transparent);
    scroll-snap-align: start;
    transition: box-shadow 120ms ease;
  }
  .column.target {
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--accent) 60%, transparent);
  }
  .new-column {
    flex-basis: 160px;
    background: none;
  }
  h3 {
    margin: 2px 6px 8px;
    font-size: 13.5px;
    font-weight: 650;
  }
  h3 .count {
    margin-left: 4px;
    color: var(--text-muted);
    font-weight: 500;
  }
  .cards {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 8px;
  }
  .card {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 9px;
    background: var(--surface);
    box-shadow:
      0 0 0 1px var(--border),
      0 1px 2px rgba(0, 0, 0, 0.04);
    cursor: grab;
    font-size: 14px;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  .card.dragging {
    z-index: 50;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.18);
    pointer-events: none;
    transform: rotate(1.5deg);
  }
  .card.done .text {
    color: var(--text-muted);
    text-decoration: line-through;
  }
  .gap {
    height: 34px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .box,
  .add {
    margin: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .box {
    display: grid;
    flex: none;
    place-items: center;
    width: 17px;
    height: 17px;
    margin-top: 1px;
    padding: 0;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.5px var(--text-muted);
  }
  .card.done .box {
    background: var(--accent);
    box-shadow: none;
    color: #fff;
  }
  .add {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    margin-top: 6px;
    padding: 6px;
    border-radius: 8px;
    color: var(--text-muted);
    font-size: 13px;
  }
  @media (hover: hover) {
    .add:hover {
      background: var(--hover, rgba(127, 127, 127, 0.1));
      color: var(--text);
    }
  }
  .add-form input {
    width: 100%;
    margin-top: 6px;
    box-sizing: border-box;
  }
  @media (max-width: 600px) {
    .column {
      flex-basis: 78vw;
    }
    .card {
      padding: 11px 12px;
    }
  }
</style>
