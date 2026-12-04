// A note made to be slow (it could arrive by sync or a share) must not freeze the
// editor: reading and writing stay about linear in the note's length.

import { describe, expect, it } from 'vitest'
import { getHeadlessSchema, markdownRoundTrip as rt, parseMarkdown, serializeMarkdown } from './markdown'

const schema = getHeadlessSchema()

describe('long lines stay fast', () => {
  const units = ['==a ', '==a== ', '$a ', '`a ', '[a](b) ', '!*a* ', 'x\\! ', '**a** ', '.*a ', '(*a ', '=*a ', '-_a ', '==*a ']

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

describe('crafted tags stay fast', () => {
  it('a colour tag full of spaces', () => {
    const spaces = ' '.repeat(5000)
    const md = `T\n\nx <mark style="background: a${spaces};;">y</mark> <span style="color: b${spaces};;">z</span>\n`
    const start = performance.now()
    serializeMarkdown(parseMarkdown(md, schema))
    // Before the fix: over a minute.
    expect(performance.now() - start).toBeLessThan(1000)
  })

  it('a callout title followed by many spaces', () => {
    const md = `T\n\n> [!note] x${' '.repeat(80_000)}y\n> body\n`
    const start = performance.now()
    parseMarkdown(md, schema)
    expect(performance.now() - start).toBeLessThan(1000)
  })

  it('colour tags still read as before', () => {
    for (const md of [
      'T\n\n<mark style="background: #FFE58F;">a</mark>\n',
      'T\n\n<mark style="background-color:red">a</mark>\n',
      'T\n\n<span style="color: #E5484D;">a</span>\n',
    ])
      expect(rt(md)).toBe(md)
  })
})

describe('emphasis that never closes stays fast', () => {
  for (const unit of ['.*a ', '(*a ', '-_a ', '==*a ']) {
    it(`htmlMarked: 80 KB of ${JSON.stringify(unit)}`, async () => {
      const { htmlMarked } = await import('./markdown/html')
      const md = unit.repeat(Math.floor(80_000 / unit.length))
      const start = performance.now()
      htmlMarked.parse(md)
      expect(performance.now() - start).toBeLessThan(2000)
    })
  }

  it('real emphasis is still found', async () => {
    const { htmlMarked } = await import('./markdown/html')
    expect(htmlMarked.parse('a *b* c **d** e _f_ (*g*) x*y*z', { async: false })).toBe(
      '<p>a <em>b</em> c <strong>d</strong> e <em>f</em> (<em>g</em>) x<em>y</em>z</p>\n',
    )
  })
})
