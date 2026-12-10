// Board view (••• → Show as Board): a note's "## Headings" as columns and
// the list items under each as cards. Everything stays ordinary Markdown:
// moving a card moves its lines (with the lines indented under it) to
// another heading, ticking it flips its "[ ]". Text that isn't a heading or
// a top-level list item stays where it is and isn't shown. No UI here.

export interface BoardCard {
  /** Its lines in the note: `from` up to (not including) `to`. */
  from: number
  to: number
  /** Its first line without the list marker and checkbox. */
  text: string
  /** Ticked, not ticked, or no checkbox (a plain list item). */
  checked: boolean | null
}

export interface BoardColumn {
  title: string
  /** The heading's line. */
  heading: number
  cards: BoardCard[]
}

const HEADING = /^(#{1,2})[ \t]+(.*?)[ \t#]*$/
const ITEM = /^(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[([ xX])\][ \t]+)?(.*)$/
const FENCE = /^[ \t]*(```|~~~)/

/** The note's lines, and for each line whether it's inside a code block. */
function linesOf(md: string): { lines: string[]; code: boolean[] } {
  const lines = md.split('\n')
  let fence = false
  const code = lines.map((l) => {
    if (FENCE.test(l)) {
      fence = !fence
      return true
    }
    return fence
  })
  return { lines, code }
}

/** Top-level list items from line `from` until the next heading (`##` or `#`), as cards. */
function cardsFrom(lines: string[], code: boolean[], from: number): { cards: BoardCard[]; end: number } {
  const cards: BoardCard[] = []
  let i = from
  while (i < lines.length && !(HEADING.test(lines[i]) && !code[i])) {
    const m = code[i] ? null : ITEM.exec(lines[i])
    if (!m) {
      i++
      continue
    }
    let to = i + 1
    // The lines indented under it belong to it, also after a blank line
    // (an item of several paragraphs: "- item", "", "  more").
    for (;;) {
      if (to < lines.length && /^[ \t]+\S/.test(lines[to])) {
        to++
        continue
      }
      let k = to
      while (k < lines.length && lines[k].trim() === '') k++
      if (k > to && k < lines.length && /^[ \t]+\S/.test(lines[k])) {
        to = k
        continue
      }
      break
    }
    cards.push({ from: i, to, text: m[2].trim(), checked: m[1] === undefined ? null : m[1] !== ' ' })
    i = to
  }
  return { cards, end: i }
}

/** The columns ("## " headings) and their cards. */
export function parseBoard(md: string): BoardColumn[] {
  const { lines, code } = linesOf(md)
  const columns: BoardColumn[] = []
  for (let i = 0; i < lines.length; i++) {
    const h = code[i] ? null : HEADING.exec(lines[i])
    if (!h || h[1] !== '##') continue
    columns.push({ title: h[2], heading: i, cards: cardsFrom(lines, code, i + 1).cards })
  }
  return columns
}

/** Where a card goes in `column` to be number `index` there: a line number. */
function insertAt(lines: string[], column: BoardColumn, index: number): number {
  if (index < column.cards.length) return column.cards[index].from
  const last = column.cards[column.cards.length - 1]
  return last ? last.to : column.heading + 1
}

/** Moves card `from.card` of column `from.column` to be number `to.card` of column `to.column`. */
export function moveCard(md: string, from: { column: number; card: number }, to: { column: number; card: number }): string {
  const board = parseBoard(md)
  const card = board[from.column]?.cards[from.card]
  if (!card || !board[to.column]) return md
  const lines = md.split('\n')
  const moving = lines.splice(card.from, card.to - card.from)
  // Positions after taking it out.
  const after = parseBoard(lines.join('\n'))
  const target = after[to.column]
  if (!target) return md
  const index = from.column === to.column && to.card > from.card ? to.card - 1 : to.card
  lines.splice(insertAt(lines, target, Math.min(index, target.cards.length)), 0, ...moving)
  return lines.join('\n')
}

/** Ticks or unticks a card with a checkbox. */
export function toggleCard(md: string, column: number, card: number): string {
  const c = parseBoard(md)[column]?.cards[card]
  if (!c || c.checked === null) return md
  const lines = md.split('\n')
  lines[c.from] = lines[c.from].replace(/\[([ xX])\]/, c.checked ? '[ ]' : '[x]')
  return lines.join('\n')
}

/** A new to-do at the end of a column. */
export function addCard(md: string, column: number, text: string): string {
  const c = parseBoard(md)[column]
  const t = text.replace(/\s+/g, ' ').trim()
  if (!c || !t) return md
  const lines = md.split('\n')
  lines.splice(insertAt(lines, c, c.cards.length), 0, `- [ ] ${t}`)
  return lines.join('\n')
}

/** A new column (heading) at the end of the note. */
export function addColumn(md: string, title: string): string {
  const t = title.replace(/\s+/g, ' ').trim()
  if (!t) return md
  const body = md.replace(/\n+$/, '')
  return `${body}${body ? '\n\n' : ''}## ${t}\n`
}

/**
 * A board for a note without columns: "To do", "Doing" and "Done" at the
 * end, the note's top-level checklist items moved under To do (ticked ones
 * under Done).
 */
export function makeBoard(md: string): string {
  const { lines, code } = linesOf(md)
  // The items before any heading other than the title.
  const start = HEADING.test(lines[0] ?? '') ? 1 : 0
  const { cards } = cardsFrom(lines, code, start)
  const items = cards.filter((c) => c.checked !== null)
  const open: string[] = []
  const done: string[] = []
  for (const c of [...items].reverse()) {
    const taken = lines.splice(c.from, c.to - c.from)
    ;(c.checked ? done : open).unshift(...taken)
  }
  // (Blank lines left where the items were are fine: the editor tidies them,
  // and blank lines inside code blocks must stay.)
  const body = lines.join('\n').replace(/\n+$/, '')
  const column = (title: string, list: string[]) => `## ${title}\n${list.length ? `${list.join('\n')}\n` : ''}`
  return `${body}${body ? '\n\n' : ''}${column('To do', open)}\n${column('Doing', [])}\n${column('Done', done)}`
}
