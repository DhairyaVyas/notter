import { describe, expect, it } from 'vitest'
import { EditorState, NodeSelection } from '@tiptap/pm/state'
import type { Node as PMNode } from '@tiptap/pm/model'
import { getHeadlessSchema, markdownRoundTrip as rt, parseMarkdown, serializeMarkdown } from './index'
import { htmlMarked } from './html'
import { imageWidth, splitImageSize, withoutImageSize } from './imagesize'
import { selectionMarkdown } from './selection'
import { markdownToPlain } from '../../text'

const schema = getHeadlessSchema()

/** The first picture in the note. */
function image(md: string): PMNode {
  let found: PMNode | null = null
  parseMarkdown(md, schema).descendants((n) => {
    if (!found && n.type.name === 'image') found = n
  })
  if (!found) throw new Error('no image')
  return found
}

/** A note holding just this picture. */
const noteWith = (attrs: Record<string, unknown>) =>
  schema.topNodeType.create(null, [schema.nodes.paragraph.create(null, [schema.nodes.image.create({ src: 'x.png', ...attrs })])])

describe('picture sizes in Markdown', () => {
  it('reads "|300" after the description as the width', () => {
    expect(image('![Cat|300](_attachments/cat.png)\n').attrs).toMatchObject({ alt: 'Cat', width: 300, src: '_attachments/cat.png' })
    expect(image('![Cat](_attachments/cat.png)\n').attrs).toMatchObject({ alt: 'Cat', width: null })
    expect(image('![|300](a.png)\n').attrs).toMatchObject({ alt: null, width: 300 })
  })

  it('round-trips with and without a width', () => {
    for (const md of [
      '![Cat|300](_attachments/cat.png)\n',
      '![Cat](_attachments/cat.png)\n',
      '![|300](a.png)\n',
      '![Cat|300](<_attachments/my cat.png> "Title")\n',
      'Before ![icon|24](icon.png) after\n',
      '![Sketch|420](../_attachments/01abc.svg)\n',
      '| a | b |\n| --- | --- |\n| ![Cat\\|300](cat.png) | x |\n',
      '* ![Cat|300](cat.png)\n',
    ]) {
      expect(rt(md)).toBe(md)
    }
  })

  it('keeps the width of "|300x200" and drops the height', () => {
    expect(image('![Cat|300x200](cat.png)\n').attrs).toMatchObject({ alt: 'Cat', width: 300 })
    expect(rt('![Cat|300x200](cat.png)\n')).toBe('![Cat|300](cat.png)\n')
  })

  it('a "|" that is not a size stays part of the description', () => {
    for (const [md, alt] of [
      ['![a|b](x.png)\n', 'a|b'],
      ['![left|right|](x.png)\n', 'left|right|'],
      ['![Score|0](x.png)\n', 'Score|0'],
      ['![v|123456](x.png)\n', 'v|123456'],
      ['![a|300px](x.png)\n', 'a|300px'],
      ['![a | 300](x.png)\n', 'a | 300'],
    ]) {
      expect(image(md).attrs).toMatchObject({ alt, width: null })
      expect(rt(md)).toBe(md)
    }
  })

  it('a description that really ends like a size is written so it stays text', () => {
    // "&#124;" is a "|" that can't be a size (a "\|" could not be used in tables).
    const md = serializeMarkdown(noteWith({ alt: 'Score|100' }))
    expect(md).toBe('![Score&#124;100](x.png)\n')
    expect(image(md).attrs).toMatchObject({ alt: 'Score|100', width: null })
    expect(rt(md)).toBe(md)
    // With a width there's nothing to escape: only the last size counts.
    const sized = serializeMarkdown(noteWith({ alt: 'Score|100', width: 50 }))
    expect(sized).toBe('![Score|100|50](x.png)\n')
    expect(image(sized).attrs).toMatchObject({ alt: 'Score|100', width: 50 })
    // "\|" outside a table is an escaped "|": text too.
    expect(image('![Score\\|100](x.png)\n').attrs).toMatchObject({ alt: 'Score|100', width: null })
  })

  it('backslashes and other escapes in a description stay put over saves', () => {
    for (const alt of ['a\\', 'a\\*b', 'C:\\Users\\x', 'a\\[b]', '[x', 'a & b', '&amp;', 'a\\|300']) {
      for (const width of [null, 300]) {
        const md = serializeMarkdown(noteWith({ alt, width }))
        expect(image(md).attrs, md).toMatchObject({ alt, width })
        expect(rt(md)).toBe(md)
      }
    }
    // An escape that isn't needed is dropped once, then the file stays the same.
    expect(rt('![a\\*b](x.png)\n')).toBe('![a*b](x.png)\n')
  })

  it('Copy as Markdown of a selected picture keeps its width', () => {
    const doc = parseMarkdown('A ![Cat|300](cat.png) B\n', schema)
    let pos = -1
    doc.descendants((n, p) => {
      if (n.type.name === 'image') pos = p
    })
    const state = EditorState.create({ doc, selection: NodeSelection.create(doc, pos) })
    expect(selectionMarkdown(state)).toBe('![Cat|300](cat.png)')
  })
})

describe('size helpers', () => {
  it('only whole pixel widths from 1 to 99999 are saved', () => {
    expect(imageWidth(300)).toBe(300)
    expect(imageWidth(300.4)).toBe(300)
    expect(imageWidth('250')).toBe(250)
    expect(imageWidth('250px')).toBe(250)
    for (const bad of [0, -5, 100000, NaN, Infinity, '50%', 'auto', '', null, undefined]) expect(imageWidth(bad)).toBeNull()
  })

  it('splits the size off a label as written', () => {
    expect(splitImageSize('Cat|300')).toEqual({ label: 'Cat', width: 300 })
    expect(splitImageSize('Cat|300x200')).toEqual({ label: 'Cat', width: 300 })
    expect(splitImageSize('Cat\\|300')).toEqual({ label: 'Cat\\|300', width: null })
    expect(splitImageSize('Cat\\\\|300')).toEqual({ label: 'Cat\\\\', width: 300 })
    expect(splitImageSize('a|b')).toEqual({ label: 'a|b', width: null })
  })

  it('plain text shows the description without the size', () => {
    expect(withoutImageSize('Cat|300')).toBe('Cat')
    expect(withoutImageSize('Cat\\|300')).toBe('Cat') // as in a table
    expect(withoutImageSize('a|b')).toBe('a|b')
    expect(markdownToPlain('# Pets\n\n![Cat|300](cat.png) and ![Dog](dog.png)\n')).toBe('Pets\n\nCat and Dog\n')
  })
})

describe('web page export and printing', () => {
  const html = (md: string) => (htmlMarked.parse(md, { gfm: true, async: false }) as string).trim()

  it('gives sized pictures a width', () => {
    expect(html('![Cat|300](cat.png)')).toBe('<p><img width="300" src="cat.png" alt="Cat"></p>')
    expect(html('![*Cat* & dog|300x20](cat.png "T")')).toBe('<p><img width="300" src="cat.png" alt="Cat &amp; dog" title="T"></p>')
    expect(html('| a |\n| - |\n| ![Cat\\|300](cat.png) |')).toContain('<img width="300" src="cat.png" alt="Cat">')
  })

  it('leaves other pictures as they were', () => {
    expect(html('![Cat](cat.png)')).toBe('<p><img src="cat.png" alt="Cat"></p>')
    expect(html('![a|b](cat.png)')).toBe('<p><img src="cat.png" alt="a|b"></p>')
    expect(html('![Score\\|100](cat.png)')).toBe('<p><img src="cat.png" alt="Score|100"></p>')
  })

  it('shows highlights as in the editor, not math', () => {
    expect(html('A ==big **deal**== here')).toBe('<p>A <mark>big <strong>deal</strong></mark> here</p>')
    expect(html('a==b==c and x === y')).toBe('<p>a==b==c and x === y</p>')
  })
})
