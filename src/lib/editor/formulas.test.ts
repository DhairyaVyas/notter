import { describe, expect, it } from 'vitest'
import { formulaAt, mathBlockAt, scanFormulas } from './formula-scan'
import { markdownRoundTrip as rt } from './index'
import { equivalentDocs, getHeadlessSchema, parseMarkdown, serializeMarkdown } from './markdown'

const tex = (text: string) => scanFormulas(text).map((f) => (f.display ? `$$${f.tex}$$` : f.tex))
const parse = (md: string) => parseMarkdown(md, getHeadlessSchema())

describe('which "$" starts a formula', () => {
  it('leaves money alone', () => {
    const money = [
      '$5 and $10',
      'costs $3.50',
      'It costs $3.50 or $4.20 today',
      '$5, $10 and $15',
      'between $5-$10',
      'from $5/$10',
      '$20,000 and $30,000',
      'I have $5 and you have $10.',
      'Pay $5 now and $10.50 later',
      'US$5 and US$10',
      'prices: 5$ or 10$.',
      'it costs 5$, or 10$.',
      'A$100 vs NZ$120',
      'Save $$$ today',
      'Just $',
      '$',
      '$$',
      '$ x$',
      '$x $',
      'he paid $ 5 and $ 6',
      '$100k-$200k',
      '($5)',
      '$5)',
      'the $5 burger, the $8 fries',
      '\\$x$',
    ]
    for (const text of money) expect(tex(text), text).toEqual([])
  })

  it('finds inline formulas', () => {
    expect(tex('area $\\pi r^2$ here')).toEqual(['\\pi r^2'])
    expect(tex('$x$')).toEqual(['x'])
    expect(tex('$a$ and $b$')).toEqual(['a', 'b'])
    expect(tex('the $n$th term')).toEqual(['n'])
    expect(tex('($x$)')).toEqual(['x'])
    expect(tex('$x$.')).toEqual(['x'])
    expect(tex('**$x$**')).toEqual(['x'])
    expect(tex('$a + b$')).toEqual(['a + b'])
    expect(tex('$\\$5$')).toEqual(['\\$5'])
    expect(tex('$\\frac{1}{2}$ cup')).toEqual(['\\frac{1}{2}'])
    expect(tex('I have $5 and you have $x$')).toEqual(['x'])
  })

  it('needs the closing "$" right after text, not before a digit', () => {
    expect(tex('$x$5')).toEqual([])
    expect(tex('$x $y$')).toEqual(['y'])
    expect(tex('$x\ny$')).toEqual([])
  })

  it('finds $$display$$ formulas, also across lines but not blank ones', () => {
    expect(tex('$$x^2$$')).toEqual(['$$x^2$$'])
    expect(tex('$$ x = 1 $$')).toEqual(['$$ x = 1 $$'])
    expect(tex('$$\na\n$$')).toEqual(['$$\na\n$$'])
    expect(tex('$$\na\n\nb\n$$')).toEqual([])
    expect(tex('$$  $$')).toEqual([])
    expect(tex('$$$x$$$')).toEqual([])
  })

  it('skips code and links (passed as BREAK characters)', () => {
    expect(tex('$a\u0001b$')).toEqual([])
    expect(tex('\u0001$x$')).toEqual(['x'])
  })

  it('in Markdown, look at the text before the "$" the way the editor does', () => {
    // "*bold*$x$": the "$" follows "d" (a letter), so no formula, in the file or the editor.
    expect(parse('*bold*$x_1$\n').textContent).toBe('bold$x_1$')
    expect(tex('bold$x$')).toEqual([])
    // After code or a link a formula may start (the editor skips those).
    expect(parse('`c`$a*b*c$\n').textContent).toBe('c$a*b*c$')
  })

  it('reports positions', () => {
    expect(formulaAt('a $x$ b', 2)).toEqual({ from: 2, to: 5, tex: 'x', display: false })
    expect(formulaAt('a$x$', 1)).toBeNull()
  })
})

describe('$$ blocks', () => {
  it('reads a block with its lines', () => {
    expect(mathBlockAt('$$\na\n  b\n$$\nrest')).toEqual({ length: 12, tex: 'a\n  b' })
    expect(mathBlockAt('$$\n$$')).toEqual({ length: 5, tex: '' })
    expect(mathBlockAt('$$\nno end')).toBeNull()
    expect(mathBlockAt('$$x$$\n')).toBeNull()
  })

  it('becomes a formula block in the editor', () => {
    const doc = parse('Before\n\n$$\n\\begin{aligned}\n  a &= b \\\\\n  c &= d\n\\end{aligned}\n$$\n\nAfter\n')
    expect(doc.child(1).type.name).toBe('mathBlock')
    expect(doc.child(1).textContent).toBe('\\begin{aligned}\n  a &= b \\\\\n  c &= d\n\\end{aligned}')
  })

  it('ends a paragraph right before it', () => {
    const doc = parse('Where\n$$\nx\n$$\n')
    expect(doc.childCount).toBe(2)
    expect(doc.child(1).type.name).toBe('mathBlock')
    expect(rt('Where\n$$\nx\n$$\n')).toBe('Where\n\n$$\nx\n$$\n')
  })
})

describe('formulas are read and written exactly as typed', () => {
  const canonical: Record<string, string> = {
    'inline with escapes': 'Let $\\{x \\mid x > 0\\}$ be the set.\n',
    'inline with underscores and stars': 'Then $a_1 * b_2 * c_3$ and $x_{i,j}$ hold.\n',
    'thin spaces and backslashes': 'Value $a\\,b\\;c\\!d\\\\e$ ok\n',
    'display on one line': '$$\\sum_{i=1}^n i = \\frac{n(n+1)}{2}$$\n',
    'display inside text': 'So $$E = mc^2$$ again.\n',
    'display across lines in a paragraph': 'Since $$a\n  = b$$ holds\n',
    'block': '$$\nE = mc^2\n$$\n',
    'empty block': '$$\n$$\n',
    'block with indented lines': '$$\n\\begin{pmatrix}\n  a & b \\\\\n  c & d\n\\end{pmatrix}\n$$\n',
    'block with a blank line': '$$\na\n\nb\n$$\n',
    'block in a list': '* item\n\n  $$\n  x^2\n  $$\n* next\n',
    'block in a quote': '> $$\n> x\n> $$\n',
    'formula in a heading': '## About $\\mathbb{R}^n$\n',
    'formula in a table': '| a | b |\n| --- | --- |\n| $\\alpha_1$ | $x^*$ |\n',
    money: 'It costs $5 and $10, or $3.50.\n',
    'money and a formula': 'I paid $5 for $x_1$ apples.\n',
    'escaped dollars that are money': 'Costs $5 and $10\n',
    'formula next to emphasis': '*Note:* $a*b*c$ is *fine*\n',
    'formula in code stays code': 'Use `$x_1$` in code\n',
    'formula in a link': '[see $x$](https://example.com)\n',
    'calculator line': 'rent = 1400\nfood = 550\nrent + food =\n',
    'calculator with money': 'Lunch $12 + coffee $3 =\n',
    'diagram': '```mermaid\nflowchart TD\n  A[Start] --> B{Is it?}\n  B -->|Yes| C[OK]\n```\n',
    'sketch image': '![Sketch](../_attachments/01jabcdefghjkmnpqrstvwxyz0.svg)\n',
  }
  for (const [name, md] of Object.entries(canonical)) {
    it(name, () => {
      expect(rt(md)).toBe(md)
    })
  }

  it('reads escaped dollars as plain dollars (a known normalisation)', () => {
    // Like other escapes that aren't needed, "\\$" is written back as "$" once
    // the paragraph is edited; "\\$x\\$" then reads as the formula "$x$".
    expect(rt('Costs \\$5 and \\$10\n')).toBe('Costs $5 and $10\n')
    expect(rt('Literally \\$x\\$ here\n')).toBe('Literally $x$ here\n')
  })

  it('keeps formula text literal in the editor', () => {
    expect(parse('$\\{x\\}$\n').textContent).toBe('$\\{x\\}$')
    expect(parse('$a_1 *b* c$\n').firstChild!.firstChild!.marks).toEqual([])
    // Outside formulas Markdown works as usual.
    expect(parse('\\{x\\}\n').textContent).toBe('{x}')
  })

  it('writes typed formulas without escaping them, even when other text needs escapes', () => {
    const schema = getHeadlessSchema()
    const p = (text: string) => schema.nodes.doc.create(null, [schema.nodes.paragraph.create(null, [schema.text(text)])])
    expect(serializeMarkdown(p('$\\{x\\}$ and 5*3*2'))).toBe('$\\{x\\}$ and 5\\*3\\*2\n')
    expect(serializeMarkdown(p('[x] $a_b^*$'))).toBe('[x] $a_b^*$\n')
    const block = schema.nodes.doc.create(null, [schema.nodes.mathBlock.create(null, [schema.text('  a \\\\ b')])])
    expect(serializeMarkdown(block)).toBe('$$\n  a \\\\ b\n$$\n')
    // A "$$" line inside can't end the block early.
    const fence = schema.nodes.doc.create(null, [schema.nodes.mathBlock.create(null, [schema.text('a\n$$\nb')])])
    const md = serializeMarkdown(fence)
    expect(md).toBe('$$\na\n    $$\nb\n$$\n')
    expect(parse(md).childCount).toBe(1)
    expect(rt(md)).toBe(md)
  })

  it('survives fuzzing with dollars, backslashes and markup', () => {
    let seed = 0x5eed1234
    const random = () => {
      seed ^= seed << 13
      seed ^= seed >>> 17
      seed ^= seed << 5
      return (seed >>> 0) / 0x100000000
    }
    const pieces = [
      '$', '$', '$$', 'x', 'a_1', ' ', ' ', '\n', '\n\n', '\\', '\\{', '\\$', '*', '_', '`', '5', '10', '#', '- ', '> ',
      '[', ']', '(u)', '&amp;', '{', '}', '^', '=', '\\\\', '  ', '|', '$$\n', '\n$$\n', 'é',
    ]
    const failures: string[] = []
    for (let i = 0; i < 3000; i++) {
      let input = ''
      const n = 1 + Math.floor(random() * 16)
      for (let k = 0; k < n; k++) input += pieces[Math.floor(random() * pieces.length)]
      const doc = parse(input)
      const md = serializeMarkdown(doc)
      const again = parse(md)
      if (!equivalentDocs(again, doc) || serializeMarkdown(again) !== md) failures.push(JSON.stringify(input))
    }
    expect(failures).toEqual([])
  })
})
