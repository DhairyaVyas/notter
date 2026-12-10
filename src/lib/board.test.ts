import { describe, expect, it } from 'vitest'
import { addCard, addColumn, makeBoard, moveCard, parseBoard, toggleCard } from './board'

const NOTE = `# Launch

Intro text stays.

## To do
- [ ] Write the post
  - with pictures
- [x] Book the room
Some note under the list

## Doing
1. [ ] Call the printer

## Done

\`\`\`
## not a column
- not a card
\`\`\`
`

describe('board view', () => {
  it('reads "## " headings as columns and top-level items as cards', () => {
    const b = parseBoard(NOTE)
    expect(b.map((c) => c.title)).toEqual(['To do', 'Doing', 'Done'])
    expect(b[0].cards.map((c) => [c.text, c.checked, c.to - c.from])).toEqual([
      ['Write the post', false, 2],
      ['Book the room', true, 1],
    ])
    expect(b[1].cards.map((c) => c.text)).toEqual(['Call the printer'])
    expect(b[2].cards).toEqual([])
  })

  it('moves a card (with its indented lines) to another column', () => {
    const moved = moveCard(NOTE, { column: 0, card: 0 }, { column: 2, card: 0 })
    expect(moved).toContain('## Done\n- [ ] Write the post\n  - with pictures\n')
    expect(moved).toContain('## To do\n- [x] Book the room\nSome note under the list')
    expect(parseBoard(moved).map((c) => c.cards.map((x) => x.text))).toEqual([['Book the room'], ['Call the printer'], ['Write the post']])
    // Within a column, and to the front of another.
    const within = moveCard(NOTE, { column: 0, card: 0 }, { column: 0, card: 2 })
    expect(parseBoard(within)[0].cards.map((x) => x.text)).toEqual(['Book the room', 'Write the post'])
    const front = moveCard(NOTE, { column: 0, card: 1 }, { column: 1, card: 0 })
    expect(parseBoard(front)[1].cards.map((x) => x.text)).toEqual(['Book the room', 'Call the printer'])
    // Nothing there: unchanged.
    expect(moveCard(NOTE, { column: 5, card: 0 }, { column: 0, card: 0 })).toBe(NOTE)
  })

  it('ticks cards and adds cards and columns', () => {
    expect(toggleCard(NOTE, 0, 0)).toContain('- [x] Write the post')
    expect(toggleCard(NOTE, 0, 1)).toContain('- [ ] Book the room')
    expect(addCard(NOTE, 2, '  Ship   it ')).toContain('## Done\n- [ ] Ship it\n')
    expect(addCard(NOTE, 1, 'Proofread')).toContain('1. [ ] Call the printer\n- [ ] Proofread\n')
    expect(addColumn('# T\n\n## A\n', 'Later')).toBe('# T\n\n## A\n\n## Later\n')
  })

  it('makes a board from a checklist', () => {
    expect(makeBoard('# Trip\n\nPack:\n- [ ] Tickets\n- [x] Passport\n- [ ] Charger\n')).toBe(
      '# Trip\n\nPack:\n\n## To do\n- [ ] Tickets\n- [ ] Charger\n\n## Doing\n\n## Done\n- [x] Passport\n',
    )
    expect(parseBoard(makeBoard('# Empty\n')).map((c) => c.title)).toEqual(['To do', 'Doing', 'Done'])
  })
})
