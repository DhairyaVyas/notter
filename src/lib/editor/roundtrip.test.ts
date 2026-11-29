/**
 * Round-trip guarantee: opening and saving a note never changes it unexpectedly.
 *
 * `markdownRoundTrip(md) === md` for every canonical input below, and for any
 * input `rt(rt(x)) === rt(x)` (the first save may normalise, later ones never
 * change anything).
 *
 * Canonical form (what the serializer writes): see the header of
 * markdown/serialize.ts. In short: one blank line between blocks, exactly one
 * "\n" at the end (an empty note is ""), an empty line in the editor is a
 * "&nbsp;" paragraph, "*" bullets, "-" dashes, "1." numbering, "- [ ]" tasks,
 * "**" bold, "*" italic, "~~" strike, "<u>" underline, minimal escaping.
 *
 * Known normalisations (non-canonical input is rewritten once, then stable):
 * - `_x_` / `__x__` -> `*x*` / `**x**`; `+` bullets -> `*`; `1)` -> `1.`;
 *   lists are renumbered from their first number; loose lists become tight.
 * - Setext headings -> ATX; indented and `~~~` code -> backtick fences.
 * - Two-space hard breaks -> backslash; `<br>` mid-paragraph -> backslash.
 * - `<https://x>` -> bare `https://x` when GFM would autolink it anyway.
 * - Marks spanning the same text are written in a fixed order:
 *   link > bold > italic > strike > underline > code
 *   (`<u>**x**</u>` -> `**<u>x</u>**`).
 * - Named/numeric entities are decoded (`&copy;` -> `©`, `&lt;` -> `<`) except
 *   `&nbsp;`; escapes that are not needed are dropped (`a\_b` -> `a_b`).
 * - 3+ blank lines collapse to one; trailing spaces and trailing empty
 *   paragraphs are dropped; CRLF -> LF.
 *
 * - Soft line breaks next to a hard break or before block-level inline HTML
 *   are dropped/turned into a space; HTML blocks lose their 1-3 space indent;
 *   empty `<u></u>` pairs and unknown inline/block HTML are kept verbatim.
 *
 * Known lossy cases (meaning changes slightly; rare in notes):
 * - Link reference definitions are dropped; `[text][ref]` becomes an inline link.
 * - A heading or code block as the first block of a list item: the heading
 *   becomes text (its level is lost), the code block gets an empty line before
 *   it. If that heading's text starts with raw block HTML, the HTML becomes its
 *   own block on the next save (text kept; stable afterwards).
 * - Bold/italic/strike/underline on whitespace at the edge of a span is
 *   dropped ("**bold **" cannot be written in Markdown).
 * - Table cells: multi-paragraph cells join with <br>; merged cells (colspan)
 *   are written as separate empty cells.
 * - Inline code containing a newline, or `\|` inside inline code in a table.
 */

import { describe, expect, it } from 'vitest'
import type { Node as PMNode } from '@tiptap/pm/model'
import { markdownRoundTrip as rt } from './index'
import { equivalentDocs, getHeadlessSchema, parseMarkdown, serializeMarkdown } from './markdown'

const parse = (md: string) => parseMarkdown(md, getHeadlessSchema())

const canonical: Record<string, string> = {
  // ---- blocks
  'empty note': '',
  'single line': 'Just a title\n',
  'title + body': '# Title\n\nBody text.\n',
  'heading levels': '## Heading\n\n### Subheading\n\nBody\n',
  'deep headings': '#### Level four\n\n##### Five\n\n###### Six\n',
  'empty heading': '# Title\n\n##\n',
  'code block': '```\nplain code\n```\n',
  'code block with language': '```js\nconst a = 1\n```\n',
  'code with markdown-looking text':
    '```\n# not a heading\n* not a list\n- [ ] not a task\n| a | b |\n**not bold** <u>x</u> &amp; \\*\n```\n',
  'code containing a fence': '````\n```\ninner fence\n```\n````\n',
  'code with blank line': '```python\ndef f():\n\n    return 1\n```\n',
  'empty code block': '```\n```\n',
  blockquote: '> quoted line\n>\n> second paragraph\n',
  'nested quote with list': '> * item\n> * item\n>\n> > nested\n',
  'horizontal rule': 'above\n\n---\n\nbelow\n',

  // ---- marks
  'every mark': '**bold** *italic* ~~strike~~ `code` <u>underline</u>\n',
  'italic inside bold': '**bold *both* bold**\n',
  'bold inside italic': '*italic **both** italic*\n',
  'bold italic': '***bold italic***\n',
  'underline and strike combos': '**<u>bold underline</u>** and *~~struck italic~~*\n',
  'code with backtick': '``a ` b``\n',
  'code made of backticks': '` `` `\n',
  'code in bold': '**`code` in bold**\n',
  'bold that Markdown cannot express': '<strong>Note:</strong>text\n',
  'literal asterisks around a word': '**Note:**text stays literal\n',

  // ---- links and images
  link: '[a link](https://example.com)\n',
  'link with title': '[text](https://example.com "The title")\n',
  'link with formatting': '[**bold** link](https://example.com)\n',
  'relative link': '[other note](Other%20note.md)\n',
  autolinks: 'Visit https://example.com/path?q=1 or www.example.org or mail me@example.com.\n',
  'angle autolink': '<https://example.com/x_>\n',
  image: '![alt text](_attachments/photo.png)\n',
  'image with space and title': '![](<_attachments/my photo.png> "Title")\n',
  'inline image': 'Before ![icon](icon.png) after\n',
  attachment: 'See [report.pdf](../_attachments/01jabc.pdf) and [data.csv](_attachments/x.csv "Q3") here\n',
  'attachment with brackets and spaces': '[my_file [1].pdf](<_attachments/my file.pdf>)\n',
  'attachment after !': 'Wow\\![a.pdf](a.pdf)\n',
  'attachment in bold': '**[a.pdf](a.pdf)**\n',
  'attachment in a table': '| File |\n| --- |\n| [a.pdf](_attachments/a.pdf) |\n',

  // ---- breaks
  'hard breaks': 'line one\\\nline two\\\nline three\n',
  'trailing hard break': 'ends with break<br>\n',
  'hard break in heading': '# Title<br>second line\n',
  'soft line breaks (hard-wrapped file)': 'hard\nwrapped\nlines\n',

  // ---- lists
  bulleted: '* one\n* two\n* three\n',
  dashed: '- one\n- two\n',
  numbered: '1. one\n2. two\n3. three\n',
  'numbered from 3': '3. three\n4. four\n',
  'nested bullets': '* a\n  * b\n    * c\n* d\n',
  'dashes under numbers': '1. first\n   - dash\n   - dash\n2. second\n',
  'numbers under bullets': '* item\n  1. one\n  2. two\n',
  'two-digit numbers': '8. h\n9. i\n10. j\n    * nested under ten\n',
  'bulleted then dashed list': '* bullet\n\n- dash\n',
  'item with two paragraphs': '* first para\n\n  second para\n* next\n',
  'item with paragraph after nested list': '* a\n  * b\n\n  c\n* d\n',
  'item with code block': '* item\n\n  ```\n  code\n  ```\n',
  'empty list item': '* &nbsp;\n* after empty\n',
  'item text that looks like a task': '* \\[ ] not a task\n',

  // ---- checklists
  checklist: '- [ ] todo\n- [x] done\n',
  'nested checklist': '- [ ] parent\n  - [x] child\n  - [ ] child 2\n- [ ] next\n',
  'checklist under bullet': '* bullet\n  - [ ] task\n',
  'empty task': '- [ ] &nbsp;\n',
  'checklist then dashed list': '- [ ] task\n\n- dash\n',
  'numbered item starting with brackets': '1. [ ] stays text\n',

  // ---- tables
  table: '| a | b |\n| --- | --- |\n| 1 | 2 |\n',
  'table alignment': '| left | center | right | none |\n| :-- | :-: | --: | --- |\n| 1 | 2 | 3 | 4 |\n',
  'table formatting and pipes': '| **bold** | `a\\|b` |\n| --- | --- |\n| x \\| y | [link](https://x.com) |\n',
  'table empty cells': '| a |  |\n| --- | --- |\n|  | b |\n',
  'table cell line break': '| multi<br>line |\n| --- |\n| x |\n',

  // ---- characters that must not be escaped
  'math variables': 'rent = 1450\n\nfood = 600\n\nrent + food =\n',
  percentage: '15% of 80 =\n',
  multiplication: '5 * 3 = 15\n\n2 * 3 * 4 = 24\n',
  underscores: 'a_b_c and snake_case_name\n',
  'windows path': 'C:\\Users\\x\\Documents\n',
  hashtags: 'Tag #hashtag mid-line and #another\n\n#hashtag at start\n',
  'paren number mid-paragraph': 'I said 1) not a list\n',
  comparisons: 'x < y and y > z, a & b\n',
  punctuation: 'Price: $5 (approx.) ~ 10% [sic] {braces} !important "quotes" \'single\'\n',
  'escapes that are needed': '\\*not italic\\*\n\n\\# not a heading\n\n\\- not a list\n\n1\\. not a list\n\n\\> not a quote\n',
  'url text that is not a link': 'see https\\://example.com\n',

  // ---- scripts
  emoji: 'Emoji 🎉 and 👩‍💻 work 👍🏽\n',
  'non-Latin scripts': 'Ελληνικά, русский, 中文, 日本語, العربية, हिन्दी, 한국어\n',
  accents: 'Café, naïve, Zürich, São Paulo\n',

  // ---- empty lines and whitespace
  'empty paragraphs': 'Title\n\n&nbsp;\n\n&nbsp;\n\nAfter two empty lines\n',
  'leading empty paragraph': '&nbsp;\n\nStarts with an empty line\n',
  'empty paragraph after list': '* a\n\n&nbsp;\n\ntext\n',
  'no-break space in text': 'a&nbsp;b\n',
  'leading spaces': '&#32;  indented text\n',

  // ---- raw HTML is kept verbatim
  'html blocks': '<div align="center">\n  <b>hi</b>\n</div>\n\n<!-- comment -->\n',
  'inline html': 'x<sup>2</sup> and H<sub>2</sub>O\n',

  // ---- a realistic note
  'realistic note': [
    '# Trip to Lisbon',
    '',
    'Budget for **3 days**, see [the guide](https://example.com/lisbon "Guide").',
    '',
    '&nbsp;',
    '',
    '## Packing',
    '',
    '- [x] Passport',
    '- [ ] Charger',
    '  - [ ] USB-C cable',
    '',
    '## Costs',
    '',
    'hotel = 3 * 120',
    '',
    'food = 150',
    '',
    'hotel + food =',
    '',
    '| Item | Price |',
    '| :-- | --: |',
    '| Tram | 3.10 |',
    '| Café | 1.20 |',
    '',
    '* Alfama',
    '* Belém',
    '  - pastéis',
    '',
    '> Remember: *ask* about the 28 tram.',
    '',
    '![map](_attachments/map.png)',
    '',
  ].join('\n'),
}

describe('canonical Markdown round-trips unchanged', () => {
  for (const [name, md] of Object.entries(canonical)) {
    it(name, () => {
      expect(rt(md)).toBe(md)
    })
  }

  it('has a big corpus', () => {
    expect(Object.keys(canonical).length).toBeGreaterThanOrEqual(40)
  })
})

const messy: Record<string, string> = {
  'plus bullets': '+ plus\n+ bullets\n',
  'underscore emphasis': '__bold__ and _italic_\n',
  'setext headings': 'Setext\n======\n\nSub\n---\n',
  'CRLF line endings': 'line\r\nwindows\r\n\r\n* item\r\n',
  tabs: '\tTabbed\n\n* a\n\t* b\n',
  'many blank lines': 'a\n\n\n\n\nb\n',
  'loose list': '* loose\n\n* list\n',
  'paren list': '1) paren\n2) list\n',
  'all-ones numbering': '1. same\n1. number\n1. list\n',
  'indented code': '    indented code\n',
  'tilde fence': '~~~\ntilde fence\n~~~\n',
  'angle autolink that would be bare': '<https://example.com>\n',
  'trailing spaces': 'trailing spaces   \n',
  'two-space hard break': 'hard  \nbreak\n',
  'reference link': '[ref link][1]\n\n[1]: https://example.com\n',
  'star rule': '***\n',
  'star task': '* [x] star task\n',
  'bare checkboxes': '- [ ]\n- [x]\n',
  'heading without blank line': 'text\n# heading\n',
  'compact table': '| a | b |\n|---|:-:|\n|1|2|\n',
  'html emphasis tags': '<b>bold html</b> <em>em</em> <strong>s</strong>\n',
  entities: '&copy; &amp; &lt;tag&gt; &#169; &#x1F600; &unknown;\n',
  'no trailing newline': 'no trailing newline',
  'leading blank lines': '\n\n\nleading blank lines\n',
  'blank lines inside list': '* a\n* b\n\n\n* c\n',
  'lazy blockquote': '> quote\ncontinued lazily\n',
  'mixed task and plain items': '- [ ] task\n- plain\n- [x] done\n',
  'unneeded escapes': 'a\\_b \\# \\! \\(x\\)\n',
  'underline order': '<u>**x**</u>\n',
  'unclosed html': 'a <u>b\n',
  'br mid paragraph': 'a<br>b\n',
  'heading in list item': '* # heading\n',
  'empty items': '*\n* \n-\n',
  'deep nesting': '* 1\n    * 2\n        * 3\n',
  'trailing empty paragraphs': 'text\n\n&nbsp;\n\n&nbsp;\n',
  'only nbsp': '&nbsp;\n',
  'whitespace only': '   \n\n  \n',
}

describe('non-canonical Markdown normalises once, then stays stable', () => {
  for (const [name, md] of Object.entries(messy)) {
    it(name, () => {
      const once = rt(md)
      expect(rt(once)).toBe(once)
    })
  }

  it('normalises the documented cases as expected', () => {
    expect(rt('+ plus\n+ bullets\n')).toBe('* plus\n* bullets\n')
    expect(rt('__bold__ and _italic_\n')).toBe('**bold** and *italic*\n')
    expect(rt('Setext\n======\n\nSub\n---\n')).toBe('# Setext\n\n## Sub\n')
    expect(rt('line\r\nwindows\r\n\r\n* item\r\n')).toBe('line\nwindows\n\n* item\n')
    expect(rt('a\n\n\n\n\nb\n')).toBe('a\n\nb\n')
    expect(rt('no trailing newline')).toBe('no trailing newline\n')
    expect(rt('text\n\n&nbsp;\n\n&nbsp;\n')).toBe('text\n')
    expect(rt('&nbsp;\n')).toBe('')
    expect(rt('   \n\n  \n')).toBe('')
    expect(rt('- [ ]\n- [x]\n')).toBe('- [ ] &nbsp;\n- [x] &nbsp;\n')
    expect(rt('1. same\n1. number\n1. list\n')).toBe('1. same\n2. number\n3. list\n')
  })
})

describe('parsing maps Markdown onto the editor model', () => {
  const first = (md: string) => parse(md).firstChild!

  it('remembers the bullet marker', () => {
    expect(first('* a\n').attrs.marker).toBe('*')
    expect(first('- a\n').attrs.marker).toBe('-')
    expect(first('+ a\n').attrs.marker).toBe('*')
  })

  it('reads <u> as the underline mark', () => {
    const text = first('<u>under</u>\n').firstChild!
    expect(text.text).toBe('under')
    expect(text.marks.map((m) => m.type.name)).toEqual(['underline'])
  })

  it('reads task lists with their checked state', () => {
    const list = first('- [ ] a\n- [x] b\n')
    expect(list.type.name).toBe('taskList')
    expect(list.child(0).attrs.checked).toBe(false)
    expect(list.child(1).attrs.checked).toBe(true)
  })

  it('splits mixed task/plain lists', () => {
    const doc = parse('- [ ] task\n- plain\n')
    expect(doc.child(0).type.name).toBe('taskList')
    expect(doc.child(1).type.name).toBe('bulletList')
  })

  it('stores table alignment on the cells', () => {
    const table = first('| a | b | c |\n| :-- | :-: | --: |\n| 1 | 2 | 3 |\n')
    const aligns = (row: PMNode) => {
      const out: unknown[] = []
      row.forEach((cell) => out.push(cell.attrs.align))
      return out
    }
    expect(aligns(table.child(0))).toEqual(['left', 'center', 'right'])
    expect(aligns(table.child(1))).toEqual(['left', 'center', 'right'])
    expect(table.child(0).child(0).type.name).toBe('tableHeader')
  })

  it('keeps the original image src and code language', () => {
    const img = first('![a](_attachments/x.png "t")\n').firstChild!
    expect(img.type.name).toBe('image')
    expect(img.attrs).toMatchObject({ src: '_attachments/x.png', alt: 'a', title: 't' })
    expect(first('```rust\nfn main() {}\n```\n').attrs.language).toBe('rust')
  })

  it('reads "&nbsp;" lines as empty paragraphs', () => {
    const doc = parse('a\n\n&nbsp;\n\nb\n')
    expect(doc.childCount).toBe(3)
    expect(doc.child(1).childCount).toBe(0)
  })

  it('keeps math-looking text literally', () => {
    expect(first('5 * 3 = 15\n').textContent).toBe('5 * 3 = 15')
    expect(first('a_b_c\n').textContent).toBe('a_b_c')
    expect(first('C:\\Users\\x\n').textContent).toBe('C:\\Users\\x')
  })
})

describe('serializing editor documents', () => {
  const schema = getHeadlessSchema()
  const p = (...content: PMNode[]) => schema.nodes.paragraph.create(null, content)
  const t = (text: string, ...marks: string[]) => schema.text(text, marks.map((m) => schema.marks[m].create()))
  const doc = (...blocks: PMNode[]) => schema.topNodeType.create(null, blocks)
  const roundTrips = (d: PMNode) => {
    const md = serializeMarkdown(d)
    expect(parse(md).eq(d)).toBe(true)
    return md
  }

  it('escapes only what would change the meaning', () => {
    expect(roundTrips(doc(p(t('5 * 3 = 15'))))).toBe('5 * 3 = 15\n')
    expect(roundTrips(doc(p(t('*not italic*'))))).toBe('\\*not italic\\*\n')
    expect(roundTrips(doc(p(t('- not a list'))))).toBe('\\- not a list\n')
    expect(roundTrips(doc(p(t('# not a heading'))))).toBe('\\# not a heading\n')
    expect(roundTrips(doc(p(t('2. not a list'))))).toBe('2\\. not a list\n')
    expect(roundTrips(doc(p(t('[x](y) not a link'))))).toBe('\\[x\\](y) not a link\n')
    expect(roundTrips(doc(p(t('&amp; literally'))))).toBe('\\&amp; literally\n')
    expect(roundTrips(doc(p(t('<b> literally'))))).toBe('\\<b> literally\n')
  })

  it('moves whitespace out of marks and keeps edge spaces', () => {
    const moved = serializeMarkdown(doc(p(t('a'), t(' bold ', 'bold'), t('b'))))
    expect(moved).toBe('a **bold** b\n')
    expect(rt(moved)).toBe(moved)
    expect(roundTrips(doc(p(t('  two leading spaces'))))).toBe('&#32; two leading spaces\n')
    expect(roundTrips(doc(p(t('trailing '))))).toBe('trailing&#32;\n')
  })

  it('falls back to HTML tags when delimiters cannot work', () => {
    expect(roundTrips(doc(p(t('Note:', 'bold'), t('text'))))).toBe('<strong>Note:</strong>text\n')
  })

  it('writes empty lines as &nbsp; and drops trailing ones', () => {
    expect(roundTrips(doc(p(t('a')), p(), p(), p(t('b'))))).toBe('a\n\n&nbsp;\n\n&nbsp;\n\nb\n')
    expect(serializeMarkdown(doc(p(t('a')), p(), p()))).toBe('a\n')
    expect(serializeMarkdown(doc(p()))).toBe('')
  })

  it('keeps a paragraph holding only a no-break space', () => {
    expect(roundTrips(doc(p(t('\u00A0'))))).toBe('&#160;\n')
  })

  it('keeps code mixed with other marks', () => {
    const link = schema.marks.link.create({ href: 'https://x.com' })
    expect(roundTrips(doc(p(schema.text('x', [link, schema.marks.code.create()]))))).toBe('[`x`](https://x.com)\n')
  })
})

// Deterministic pseudo-random Markdown: whatever it parses to must serialize to
// Markdown that parses back to the same document (modulo trailing empty lines
// and marks on edge whitespace, which Markdown cannot express), and that
// Markdown must be stable.
describe('fuzz: serialize(parse(x)) parses back to the same document', () => {
  const generator = (seed: number, pieces: string[], maxPieces: number) => {
    const random = () => {
      seed ^= seed << 13
      seed ^= seed >>> 17
      seed ^= seed << 5
      return (seed >>> 0) / 0x100000000
    }
    return () => {
      let s = ''
      const n = 1 + Math.floor(random() * maxPieces)
      for (let i = 0; i < n; i++) s += pieces[Math.floor(random() * pieces.length)]
      return s
    }
  }

  const check = (sample: () => string, count: number) => {
    const failures: string[] = []
    for (let i = 0; i < count; i++) {
      const input = sample()
      const doc = parse(input)
      const md = serializeMarkdown(doc)
      const again = parse(md)
      if (!equivalentDocs(again, doc) || serializeMarkdown(again) !== md) failures.push(JSON.stringify(input))
    }
    expect(failures).toEqual([])
  }

  it('holds for 3000 inline-heavy inputs', () => {
    const pieces = [
      'a', 'b', 'word', ' ', ' ', ' ', '\n', '\n\n', '*', '**', '_', '__', '~', '~~', '`', '\\', '#', '# ', '- ', '* ',
      '1. ', '1) ', '> ', '[', ']', '(', ')', '[x]', '[ ] ', '!', '<', '>', '&', '&amp;', '&nbsp;', '|', ':', '=',
      '---', 'https://ex.com', 'www.ex.com', 'a@b.co', '<u>', '</u>', '<br>', '    ', '\t', 'é', '😀', '5 * 3', 'x_y',
    ]
    check(generator(0x2f6b9a1d, pieces, 14), 3000)
  })

  it('holds for 3000 block-heavy inputs', () => {
    const pieces = [
      'a', 'b', 'word', ' ', '\n', '\n', '\n\n', '\n  ', '\n    ', '\n   ', '*', '**', '_', '~~', '`', '```', '\\',
      '# ', '## ', '- ', '* ', '+ ', '1. ', '2) ', '> ', '>', '[', ']', '[x] ', '[ ] ', '- [ ] ', '  - [x] ', '!',
      '![i](s)', '<', '&', '&nbsp;', '|', '| a | b |\n| - | - |\n', ' | ', '---', '***', '===', 'https://ex.com/a_b',
      'www.ex.com', 'a@b.co', '<u>', '</u>', '<br>', '\t', 'é', 'x_y', '[l](u "t")', '<!-- c -->', '~~~',
    ]
    check(generator(0x0badf00d, pieces, 22), 3000)
  })

  // Known exception (see the header): a list item whose first line is a
  // heading starting with raw block HTML is read back as an HTML block after
  // the first save; text is kept and the second save is stable.
  it('keeps text in the known pathological case', () => {
    const once = rt('* ## <!-- c -->x\n')
    expect(rt(once)).toBe(rt(rt(once)))
    expect(once).toContain('<!-- c -->')
  })
})

describe('attachments', () => {
  const schema = getHeadlessSchema()
  const nodes = (md: string) => {
    const found: { type: string; attrs: Record<string, unknown> }[] = []
    parseMarkdown(md, schema).descendants((n) => {
      if (n.isInline && !n.isText) found.push({ type: n.type.name, attrs: n.attrs })
    })
    return found
  }

  it('reads links to attached files as chips', () => {
    expect(nodes('[report.pdf](../_attachments/01j.pdf)\n')).toEqual([
      { type: 'attachment', attrs: { href: '../_attachments/01j.pdf', name: 'report.pdf', title: null } },
    ])
    expect(nodes('[my\\_file.pdf](a%20b.docx)\n')[0].attrs.name).toBe('my_file.pdf')
  })

  it('keeps web links, note links and formatted links as links', () => {
    for (const md of ['[a](https://x.com/a.pdf)\n', '[a](Other.md)\n', '[a](#top)\n', '[a](/abs/a.pdf)\n', '[**a**](a.pdf)\n', '[a](folder/)\n']) {
      expect(nodes(md).filter((n) => n.type === 'attachment')).toEqual([])
    }
  })
})
