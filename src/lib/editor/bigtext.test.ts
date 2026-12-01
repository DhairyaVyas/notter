// A note made to be slow (it could arrive by sync or a share) must not freeze the
// editor: reading and writing stay about linear in the note's length.

import { describe, expect, it } from 'vitest'
import { getHeadlessSchema, markdownRoundTrip as rt, parseMarkdown, serializeMarkdown } from './markdown'

const schema = getHeadlessSchema()

describe('long lines stay fast', () => {
  const units = ['==a ', '==a== ', '$a ', '`a ', '[a](b) ', '!*a* ', 'x\\! ', '**a** ']

  for (const unit of units) {
    it(`256 KB of ${JSON.stringify(unit)}`, () => {
      const md = 'T\n\n' + unit.repeat(Math.floor(256_000 / unit.length))
      const start = performance.now()
      serializeMarkdown(parseMarkdown(md, schema))
      // Linear: well under a second. Before the fix some of these took minutes.
      expect(performance.now() - start).toBeLessThan(4000)
    })
  }
})

describe('far into a long line', () => {
  const words = 'some words here '.repeat(300) // 4800 characters: past the look-ahead window

  it('formulas, highlights, links and addresses are still found', () => {
    const md = `T\n\n${words}$x^2$ and ==marked== see https://example.com/a and me@example.com, ${words}$y$ ==end==\n`
    expect(rt(md)).toBe(md)
    const doc = parseMarkdown(md, schema)
    const marks = new Set<string>()
    doc.descendants((n) => n.marks.forEach((m) => marks.add(m.type.name)))
    expect(marks.has('highlight')).toBe(true)
    expect(marks.has('link')).toBe(true)
  })

  it('a "!" before a link is still escaped after a long run of backslashes', () => {
    const md = `T\n\n${'\\\\'.repeat(200)}\\![a](https://example.com)\n`
    expect(rt(md)).toBe(md)
  })
})
