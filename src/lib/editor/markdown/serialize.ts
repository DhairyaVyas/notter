// ProseMirror document -> Markdown.
//
// Output format (the "canonical" form; parse + serialize of it is identity):
// - Blocks are separated by exactly one blank line; the file ends with one "\n";
//   an empty note is "". Trailing empty paragraphs are not written.
// - Empty paragraph (an empty line in the editor) = a line "&nbsp;".
// - Title/Heading/Subheading = "# " / "## " / "### " (####+ kept as is).
// - Monospaced = fenced code block, language tag kept; the fence grows past any
//   backtick run inside the code.
// - Bulleted "* item", dashed "- item", numbered "1. item" (counting up from the
//   list's start), checklist "- [ ] item" / "- [x] item". Nested blocks are
//   indented by the width of their item marker.
// - Bold **x**, italic *x*, strikethrough ~~x~~, code `x`, underline <u>x</u>,
//   links [text](url "title"), bare autolinks when the text is the URL,
//   images ![alt](src "title") (300 px wide: ![alt|300](src)), hard break
//   "\" + newline (<br> where a backslash cannot work: headings, table
//   cells, end of a paragraph).
// - Tables: GFM pipe tables, "| a | b |", delimiter "| --- | :-- | :-: | --: |".
// - Raw HTML that the editor has no node for is written back verbatim.
// - Highlight ==x== (<mark>x</mark> where "==" cannot work); coloured
//   highlights and text colours keep their exact HTML tag
//   (<mark style="background: …;">, <span style="color: …;">).
// - Callouts "> [!NOTE] Title" with the body on the next lines; columns
//   wrapped in <div class="columns"> … <!-- column --> … </div> (formats.ts).
//
// Escaping is minimal: every textblock is first written with no escaping at
// all, parsed back, and compared with the original node. Only when that
// differs are increasingly strict escaping levels tried (rule-based, then
// "escape all ASCII punctuation", then HTML tags instead of */~~ delimiters
// for cases like "**Note:**text" that Markdown cannot express). So
// "5 * 3 = 15", "a_b_c", "C:\Users\x" and "x < y" are written as they are.
// The brackets of [[note links]] are never escaped by the rule-based level.

import { Fragment, type Mark, type Node as PMNode } from '@tiptap/pm/model'
import { startsWithEntity } from './entities'
import { COLUMN_BREAK, COLUMNS_CLOSE, COLUMNS_OPEN } from './formats'
import { imageWidth, SIZE_AT_END } from './imagesize'
import { EMPTY_PARAGRAPH, parseMarkdown } from './parse'
import { scanFormulas } from '../formula-scan'

type Mode = 'p' | 'h' | 'cell'
type LinkStyle = 'bare' | 'angle' | 'bracket'

interface Level {
  /** 0 = no escaping, 1 = rule-based escaping, 2 = escape every ASCII punctuation character. */
  esc: 0 | 1 | 2
  /** Write bold/italic/strike as <strong>/<em>/<del> instead of Markdown delimiters. */
  html: boolean
}

const LEVELS: readonly Level[] = [
  { esc: 0, html: false },
  { esc: 1, html: false },
  { esc: 2, html: false },
  { esc: 1, html: true },
  { esc: 2, html: true },
]
const FALLBACK_LEVEL = LEVELS[1]

const ASCII_PUNCT = /[!-/:-@[-`{-~]/
const BARE_URL = /^(?:(?:https?|ftp):\/\/|www\.)[^\s<]*[^\s<?!.,:;*_'"~(&]$/i
const EMAIL = /^[A-Za-z0-9._+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+$/
const ABSOLUTE_URI = /^[A-Za-z][A-Za-z0-9+.-]{1,31}:[^\s<>]*$/

/**
 * Outermost first; code is always innermost because its content is literal.
 * Highlights and colours go around links ("==[a](u) b==" stays one highlight).
 */
const MARK_ORDER: Record<string, number> = { highlight: -2, textColor: -1, link: 0, bold: 1, italic: 2, strike: 3, underline: 4, code: 9 }
const MIXABLE = new Set(['bold', 'italic', 'strike', 'underline', 'highlight', 'textColor'])

// Rendered textblocks/tables, keyed by (immutable) node, so serializing after a
// small edit only re-renders the blocks that changed.
const cache = {
  p: new WeakMap<PMNode, string>(),
  h: new WeakMap<PMNode, string>(),
  table: new WeakMap<PMNode, string>(),
  callout: new WeakMap<PMNode, string>(),
}

export function serializeMarkdown(doc: PMNode): string {
  const blocks: PMNode[] = []
  doc.forEach((block) => blocks.push(block))
  while (blocks.length && isEmptyParagraph(blocks[blocks.length - 1])) blocks.pop()
  const md = blocks.map(renderBlock).join('\n\n')
  return md ? `${md}\n` : ''
}

function isEmptyParagraph(node: PMNode): boolean {
  return node.type.name === 'paragraph' && node.childCount === 0
}

const isList = (node: PMNode) =>
  node.type.name === 'bulletList' || node.type.name === 'orderedList' || node.type.name === 'taskList'

// ------------------------------------------------------------------ blocks

function renderBlock(node: PMNode): string {
  switch (node.type.name) {
    case 'paragraph':
      return renderParagraph(node)
    case 'heading':
      return renderHeading(node)
    case 'codeBlock':
      return renderCodeBlock(node)
    case 'blockquote': {
      // A quote whose text starts like "[!NOTE]" must not turn into a callout.
      const md = renderBlocks(node)
      return quote(CALLOUT_START.test(md) ? `\\${md}` : md)
    }
    case 'callout':
      return renderCallout(node)
    case 'columns': {
      const columns: string[] = []
      node.forEach((column) => columns.push(renderBlocks(column)))
      return [COLUMNS_OPEN, columns.join(`\n\n${COLUMN_BREAK}\n\n`), COLUMNS_CLOSE].join('\n\n')
    }
    case 'horizontalRule':
      return '---'
    case 'bulletList':
    case 'orderedList':
    case 'taskList':
      return renderList(node)
    case 'table':
      return renderTable(node)
    case 'htmlBlock':
      return String(node.attrs.html ?? '')
    case 'mathBlock': {
      // "$$", the formula as typed, "$$" (see formula-scan.ts). A line that
      // would read as the closing "$$" (meaningless in LaTeX) gets indented.
      const tex = node.textContent.replace(/^ {0,3}(\$\$[ \t]*)$/gm, '    $1')
      return tex ? `$$\n${tex}\n$$` : '$$\n$$'
    }
    default:
      return node.isTextblock ? renderParagraph(node) : renderBlocks(node)
  }
}

function renderBlocks(container: PMNode): string {
  const parts: string[] = []
  container.forEach((child) => parts.push(renderBlock(child)))
  return parts.join('\n\n')
}

const CALLOUT_START = /^\[![A-Za-z][\w-]*\][-+]?(?:[ \t]|\n|$)/

const quote = (md: string) =>
  md
    .split('\n')
    .map((line) => (line ? `> ${line}` : '>'))
    .join('\n')

/**
 * "> [!TYPE]± Title", then the body on the next lines (GitHub's form), or
 * after an empty ">" line when the file had one there (`gap`) or when the
 * body's first line would read differently right after the marker line.
 */
function renderCallout(node: PMNode): string {
  return cached(cache.callout, node, () => {
    const type = /^[A-Za-z][\w-]*$/.test(String(node.attrs.type)) ? String(node.attrs.type) : 'NOTE'
    const fold = node.attrs.fold === '-' || node.attrs.fold === '+' ? node.attrs.fold : ''
    const title = String(node.attrs.title ?? '').replace(/[\r\n]+/g, ' ').trim()
    const head = `[!${type}]${fold}${title ? ` ${title}` : ''}`
    if (node.childCount === 1 && isEmptyParagraph(node.firstChild!)) return quote(head)
    const body = renderBlocks(node)
    if (!node.attrs.gap) {
      const tight = quote(`${head}\n${body}`)
      const doc = parseMarkdown(tight, node.type.schema)
      if (doc.childCount === 1 && equivalentDocs(doc, node.type.schema.topNodeType.create(null, node))) return tight
    }
    return quote(`${head}\n\n${body}`)
  })
}

function renderParagraph(node: PMNode): string {
  if (node.childCount === 0) return EMPTY_PARAGRAPH
  return cached(cache.p, node, () =>
    firstVerified(node, (level) => {
      const md = renderTextblock(node, 'p', level)
      // A paragraph holding just a no-break space must not read as an empty line.
      return md === EMPTY_PARAGRAPH ? '&#160;' : md
    }),
  )
}

function renderHeading(node: PMNode): string {
  const hashes = '#'.repeat(Math.min(6, Math.max(1, Number(node.attrs.level) || 1)))
  if (node.childCount === 0) return hashes
  return cached(cache.h, node, () =>
    firstVerified(node, (level) => `${hashes} ${renderTextblock(node, 'h', level)}`),
  )
}

function renderCodeBlock(node: PMNode): string {
  const text = node.textContent
  const lang = String(node.attrs.language ?? '').replace(/\n/g, ' ')
  const fenceChar = lang.includes('`') ? '~' : '`'
  let longest = 0
  for (const run of text.matchAll(fenceChar === '`' ? /`+/g : /~+/g)) longest = Math.max(longest, run[0].length)
  const fence = fenceChar.repeat(Math.max(3, longest + 1))
  const info = lang.startsWith(fenceChar) ? ` ${lang}` : lang
  return `${fence}${info}\n${text ? `${text}\n` : ''}${fence}`
}

function renderList(list: PMNode): string {
  const kind = list.type.name
  const start = kind === 'orderedList' ? Number(list.attrs.start ?? 1) : 1
  const items: string[] = []
  list.forEach((item, _offset, index) => {
    const marker =
      kind === 'orderedList' ? `${start + index}. ` : kind === 'taskList' ? '- ' : list.attrs.marker === '-' ? '- ' : '* '
    const pad = ' '.repeat(marker.length)
    let body = renderListItem(item, kind)
    // "* **" or "- --" would read as a thematic break, not a list item.
    if (/^([-*_])(?:[ \t]*\1){2,}[ \t]*$/.test(marker + body.split('\n')[0])) body = `\\${body}`
    items.push(
      marker +
        body
          .split('\n')
          .map((line, i) => (i === 0 || line === '' ? line : pad + line))
          .join('\n'),
    )
  })
  return items.join('\n')
}

function renderListItem(item: PMNode, kind: string): string {
  let out = ''
  item.forEach((child, _offset, index) => {
    let md = renderBlock(child)
    if (index === 0) {
      if (kind === 'taskList') md = `${item.attrs.checked ? '[x]' : '[ ]'} ${md}`
      // Text starting with "[ ]" would turn a bulleted item into a checklist item.
      else if (kind === 'bulletList' && /^\[[ xX]\](?:[ \t]|$)/.test(md)) md = `\\${md}`
      out = md
    } else {
      // A numbered list not starting at 1 cannot interrupt a paragraph, so it
      // needs a blank line before it.
      const tight =
        isList(child) &&
        item.child(index - 1).type.name === 'paragraph' &&
        !(child.type.name === 'orderedList' && Number(child.attrs.start ?? 1) !== 1)
      out += (tight ? '\n' : '\n\n') + md
    }
  })
  return out
}

function renderTable(table: PMNode): string {
  return cached(cache.table, table, () => {
    const tried = new Set<string>()
    for (const level of LEVELS) {
      const md = renderTableAt(table, level)
      if (tried.has(md)) continue
      tried.add(md)
      if (sameTable(md, table)) return md
    }
    return renderTableAt(table, FALLBACK_LEVEL)
  })
}

const DELIMITER: Record<string, string> = { left: ':--', center: ':-:', right: '--:' }

function renderTableAt(table: PMNode, level: Level): string {
  const rows: string[][] = []
  const aligns: (string | null)[] = []
  table.forEach((row, _o, r) => {
    const cells: string[] = []
    row.forEach((cell) => {
      const span = Math.max(1, Number(cell.attrs.colspan) || 1)
      cells.push(renderCell(cell, level))
      for (let k = 1; k < span; k++) cells.push('')
      if (r === 0) for (let k = 0; k < span; k++) aligns.push((cell.attrs.align as string | null) ?? null)
    })
    rows.push(cells)
  })
  const width = Math.max(1, ...rows.map((cells) => cells.length))
  const line = (cells: string[]) =>
    `| ${Array.from({ length: width }, (_, i) => cells[i] ?? '').join(' | ')} |`
  const delimiter = `| ${Array.from({ length: width }, (_, i) => DELIMITER[aligns[i] ?? ''] ?? '---').join(' | ')} |`
  return [line(rows[0] ?? []), delimiter, ...rows.slice(1).map(line)].join('\n')
}

function renderCell(cell: PMNode, level: Level): string {
  const parts: string[] = []
  cell.forEach((child) => parts.push(child.isTextblock ? renderTextblock(child, 'cell', level) : child.textContent))
  // GFM splits rows at "|" before inline parsing, so escape it everywhere (code too).
  return parts.join('<br>').replace(/\|/g, '\\|')
}

// ------------------------------------------------------------ verification

function cached(map: WeakMap<PMNode, string>, node: PMNode, render: () => string): string {
  let md = map.get(node)
  if (md === undefined) {
    md = render()
    map.set(node, md)
  }
  return md
}

/** Renders at increasing escaping levels until the result parses back to `node`. */
function firstVerified(node: PMNode, render: (level: Level) => string): string {
  const tried = new Set<string>()
  for (const level of LEVELS) {
    const md = render(level)
    if (tried.has(md)) continue
    tried.add(md)
    if (sameBlock(md, node)) return md
  }
  return render(FALLBACK_LEVEL)
}

function sameBlock(md: string, node: PMNode): boolean {
  const doc = parseMarkdown(md, node.type.schema)
  return doc.childCount === 1 && looseInline(doc.firstChild!).eq(looseInline(node))
}

/**
 * True when two documents differ at most in what Markdown cannot express:
 * trailing empty paragraphs, and marks on whitespace at mark edges (and
 * whether a callout's body had an empty line before it).
 */
export function equivalentDocs(a: PMNode, b: PMNode): boolean {
  const blocks = (doc: PMNode) => {
    const out: PMNode[] = []
    doc.forEach((child) => out.push(child))
    while (out.length && isEmptyParagraph(out[out.length - 1])) out.pop()
    return out
  }
  const sameMarkup = (x: PMNode, y: PMNode) =>
    x.type.name === 'callout' && y.type === x.type
      ? x.type.create({ ...x.attrs, gap: false }, null, x.marks).sameMarkup(y.type.create({ ...y.attrs, gap: false }, null, y.marks))
      : x.sameMarkup(y)
  const same = (x: PMNode, y: PMNode): boolean => {
    if (!sameMarkup(x, y)) return false
    if (x.isTextblock) return looseInline(x).eq(looseInline(y))
    if (x.childCount !== y.childCount) return false
    for (let i = 0; i < x.childCount; i++) if (!same(x.child(i), y.child(i))) return false
    return true
  }
  const xs = blocks(a)
  const ys = blocks(b)
  return xs.length === ys.length && xs.every((x, i) => same(x, ys[i]))
}

/**
 * The textblock with bold/italic/strike/underline removed from whitespace and
 * line breaks. The serializer moves whitespace at the edges of those marks
 * outside of them (Markdown can't express "**bold **"), so a verification
 * compares documents modulo that.
 */
function looseInline(block: PMNode): PMNode {
  if (!block.isTextblock) return block
  const { schema } = block.type
  const plain = (marks: readonly Mark[]) => marks.filter((m) => !MIXABLE.has(m.type.name))
  const out: PMNode[] = []
  block.forEach((child) => {
    if (child.isText) {
      for (const part of child.text!.split(/(\s+)/)) {
        if (part) out.push(schema.text(part, /^\s+$/.test(part) ? plain(child.marks) : child.marks))
      }
    } else if (child.type.name === 'hardBreak') {
      out.push(child.mark(plain(child.marks)))
    } else {
      out.push(child)
    }
  })
  return block.copy(Fragment.fromArray(out))
}

function sameTable(md: string, table: PMNode): boolean {
  const doc = parseMarkdown(md, table.type.schema)
  const parsed = doc.firstChild
  if (doc.childCount !== 1 || !parsed || parsed.type !== table.type || parsed.childCount !== table.childCount) {
    return false
  }
  for (let r = 0; r < table.childCount; r++) {
    const a = table.child(r)
    const b = parsed.child(r)
    if (a.childCount !== b.childCount) return false
    for (let c = 0; c < a.childCount; c++) {
      const x = a.child(c)
      const y = b.child(c)
      if (x.type !== y.type || (x.attrs.align ?? null) !== (y.attrs.align ?? null) || x.childCount !== y.childCount) {
        return false
      }
      for (let k = 0; k < x.childCount; k++) if (!looseInline(x.child(k)).eq(looseInline(y.child(k)))) return false
    }
  }
  return true
}

// ------------------------------------------------------------------ inline

function renderTextblock(node: PMNode, mode: Mode, level: Level): string {
  let md = renderInline(node, mode, level)
  if (mode === 'p' && level.esc >= 1) md = escapeLineStarts(md)
  if (mode === 'h' && level.esc >= 1) md = md.replace(/(^|[ \t])(#+)([ \t]*)$/, '$1\\$2$3')
  return encodeEdgeWhitespace(md)
}

/**
 * Inline content with marks. The mark bookkeeping follows prosemirror-markdown:
 * marks stay open across nodes that share them, "mixable" marks are reordered
 * to keep nesting valid, and whitespace at a mark's edges is moved outside of
 * it (CommonMark ignores "** x**").
 */
/** How much of the end of a line being written is kept at hand (see Pieces). */
const TAIL = 256

/**
 * The Markdown for one line, built from pieces and joined once at the end.
 * Looking at the end of one long, growing string copies all of it each time,
 * which made saving a line with thousands of formatted bits take seconds.
 */
class Pieces {
  private parts: string[] = []
  private tail = ''

  /** The last character written so far. */
  get last(): string | undefined {
    return this.tail ? this.tail[this.tail.length - 1] : undefined
  }

  add(s: string): void {
    if (!s) return
    this.parts.push(s)
    this.tail = s.length >= TAIL ? s.slice(-TAIL) : (this.tail + s).slice(-TAIL)
  }

  /** A "!" at the end (not itself escaped) gets a backslash: right before "[" it would make an image. */
  escapeBang(): void {
    if (!this.tail.endsWith('!')) return
    let text = this.tail
    let slashes = 0
    while (slashes < text.length - 1 && text[text.length - 2 - slashes] === '\\') slashes++
    if (slashes === text.length - 1 && text.length === TAIL) {
      // A very long run of backslashes: count them all.
      text = this.toString()
      while (text[text.length - 2 - slashes] === '\\') slashes++
    }
    if (slashes % 2) return
    const last = this.parts.length - 1
    this.parts[last] = `${this.parts[last].slice(0, -1)}\\!`
    this.tail = `${this.tail.slice(0, -1)}\\!`.slice(-TAIL)
  }

  toString(): string {
    return this.parts.join('')
  }
}

function renderInline(parent: PMNode, mode: Mode, level: Level): string {
  const nodes: PMNode[] = []
  parent.forEach((child) => nodes.push(child))
  // A hard break keeps only the marks that continue after it.
  const effective = nodes.map((n, i) => {
    const marks = sortMarks(n.marks)
    if (n.type.name !== 'hardBreak') return marks
    const next = nodes[i + 1]
    return marks.filter((m) => next && m.isInSet(next.marks) && (!next.isText || /\S/.test(next.text!)))
  })
  const active: Mark[] = []
  const out = new Pieces()
  let trailing = ''
  let linkStyle: LinkStyle | null = null
  /** A bare URL ended right before the current node. */
  let bareJustClosed = false

  const writeText = (text: string) => {
    if (mode !== 'p') text = text.replace(/\n/g, ' ')
    if (linkStyle === 'bare' || linkStyle === 'angle') {
      out.add(text) // autolinks are literal
      return
    }
    out.add(escapeText(text, level.esc, out.last, linkStyle !== null))
  }

  const chooseLinkStyle = (mark: Mark, index: number): LinkStyle => {
    if (level.esc === 2 || mark.attrs.title) return 'bracket'
    let text = ''
    let j = index
    for (; j < nodes.length && mark.isInSet(nodes[j].marks); j++) {
      const n = nodes[j]
      if (!n.isText || n.marks.length !== 1) return 'bracket'
      text += n.text
    }
    const href = String(mark.attrs.href ?? '')
    // A bare URL must not run into what follows it (GFM would extend it).
    const after = nodes[j]
    const bareEnds =
      !after ||
      after.type.name === 'hardBreak' ||
      (after.isText && /^(?:[ \t\n]|[.,:;!?)'"]+(?:[ \t\n]|$))/.test(after.text!) && !after.marks.some((m) => m.type.name === 'code'))
    if (bareEnds) {
      if (text === href && BARE_URL.test(href) && balancedParens(href)) return 'bare'
      if (href === `http://${text}` && /^www\./i.test(text) && BARE_URL.test(text) && balancedParens(text)) return 'bare'
      if (href === `mailto:${text}` && EMAIL.test(text)) return 'bare'
    }
    if (text === href && ABSOLUTE_URI.test(href)) return 'angle'
    return 'bracket'
  }

  const open = (mark: Mark, index: number): string => {
    switch (mark.type.name) {
      case 'bold':
        return level.html ? '<strong>' : '**'
      case 'italic':
        return level.html ? '<em>' : '*'
      case 'strike':
        return level.html ? '<del>' : '~~'
      case 'underline':
        return '<u>'
      case 'highlight':
        return mark.attrs.tag ? String(mark.attrs.tag) : level.html ? '<mark>' : '=='
      case 'textColor':
        return mark.attrs.tag ? String(mark.attrs.tag) : ''
      case 'link':
        linkStyle = chooseLinkStyle(mark, index)
        // A literal "!" right before "[" would turn the link into an image.
        if (linkStyle === 'bracket') out.escapeBang()
        return linkStyle === 'bare' ? '' : linkStyle === 'angle' ? '<' : '['
      default:
        return ''
    }
  }

  const close = (mark: Mark): string => {
    switch (mark.type.name) {
      case 'bold':
        return level.html ? '</strong>' : '**'
      case 'italic':
        return level.html ? '</em>' : '*'
      case 'strike':
        return level.html ? '</del>' : '~~'
      case 'underline':
        return '</u>'
      case 'highlight':
        return mark.attrs.tag || level.html ? '</mark>' : '=='
      case 'textColor':
        return mark.attrs.tag ? '</span>' : ''
      case 'link': {
        const style = linkStyle
        linkStyle = null
        bareJustClosed = style === 'bare'
        if (style === 'bare') return ''
        if (style === 'angle') return '>'
        return `](${destination(String(mark.attrs.href ?? ''))}${title(mark.attrs.title)})`
      }
      default:
        return ''
    }
  }

  const renderLeaf = (node: PMNode, index: number) => {
    switch (node.type.name) {
      case 'hardBreak': {
        // "\" + newline, except: at the very end and in single-line contexts;
        // before raw HTML (at a line start it could open an HTML block); and
        // right after a bare URL (GFM would take the "\" into the URL).
        const next = nodes[index + 1]
        const backslash = mode === 'p' && !!next && next.type.name !== 'htmlInline' && !bareJustClosed
        out.add(backslash ? '\\\n' : '<br>')
        break
      }
      case 'image':
        out.add(image(node))
        break
      case 'attachment': {
        // An ordinary link to the file; a "!" right before "[" would make it an image.
        out.escapeBang()
        let name = String(node.attrs.name ?? '')
        if (mode !== 'p') name = name.replace(/\n/g, ' ')
        out.add(`[${escapeText(name, level.esc, '[', true)}](${destination(String(node.attrs.href ?? ''))}${title(node.attrs.title)})`)
        break
      }
      case 'htmlInline':
        out.add(String(node.attrs.html ?? ''))
        break
      default:
        out.add(node.textContent)
    }
  }

  const progress = (original: PMNode | null, index: number) => {
    bareJustClosed = false
    let node = original
    let text = node?.isText ? node.text! : null
    let marks = node ? effective[index] : []
    // Whitespace moved out of a mark stays inside the other open bold/italic/…
    // marks that go on after it (harmless), but never inside a link or code
    // it is not part of, nor inside a mark that ends right after it.
    const continues = (m: Mark) => index + 1 < nodes.length && m.isInSet(effective[index + 1])
    const whitespaceMarks = () =>
      active.filter((m) => (MIXABLE.has(m.type.name) && continues(m)) || m.isInSet(original!.marks))

    let leading = trailing
    trailing = ''
    // Whitespace is never moved out of inline code: it is part of the code.
    const isCode = marks.some((m) => m.type.name === 'code')
    if (node && text !== null && !isCode && marks.some((m) => MIXABLE.has(m.type.name) && !m.isInSet(active))) {
      const [, lead, rest] = /^(\s*)([\s\S]*)$/.exec(text)!
      if (lead) {
        leading += lead
        text = rest
        if (!rest) {
          node = null
          marks = whitespaceMarks()
        }
      }
    }
    if (
      node &&
      text !== null &&
      !isCode &&
      marks.some((m) => MIXABLE.has(m.type.name) && (index === nodes.length - 1 || !m.isInSet(effective[index + 1])))
    ) {
      const [, rest, trail] = /^([\s\S]*?)(\s*)$/.exec(text)!
      if (trail) {
        trailing = trail
        text = rest
        if (!rest) {
          node = null
          marks = whitespaceMarks()
        }
      }
    }

    const inner = marks.length ? marks[marks.length - 1] : null
    const literal = !!inner && inner.type.name === 'code'
    const len = marks.length - (literal ? 1 : 0)

    // Reorder mixable marks to match the currently open ones where possible.
    outer: for (let i = 0; i < len; i++) {
      const mark = marks[i]
      if (!MIXABLE.has(mark.type.name)) break
      for (let j = 0; j < active.length; j++) {
        const other = active[j]
        if (!MIXABLE.has(other.type.name)) break
        if (mark.eq(other)) {
          if (i > j) marks = marks.slice(0, j).concat(mark).concat(marks.slice(j, i)).concat(marks.slice(i + 1, len))
          else if (j > i) marks = marks.slice(0, i).concat(marks.slice(i + 1, j)).concat(mark).concat(marks.slice(j, len))
          continue outer
        }
      }
    }
    if (literal) marks = marks.slice(0, len).concat(inner!)

    let keep = 0
    while (keep < Math.min(active.length, len) && marks[keep].eq(active[keep])) keep++
    while (keep < active.length) out.add(close(active.pop()!))

    if (leading) writeText(leading)

    if (node) {
      while (active.length < len) {
        const add = marks[active.length]
        active.push(add)
        const opening = open(add, index) // may change `out` (see the "!" case)
        out.add(opening)
      }
      if (text !== null) {
        if (literal) out.add(codeSpan(text, mode))
        else writeText(text)
      } else {
        renderLeaf(node, index)
      }
    }
  }

  nodes.forEach((node, index) => progress(node, index))
  progress(null, nodes.length)
  return out.toString()
}

function sortMarks(marks: readonly Mark[]): Mark[] {
  return [...marks].sort((a, b) => (MARK_ORDER[a.type.name] ?? 5) - (MARK_ORDER[b.type.name] ?? 5))
}

function codeSpan(text: string, mode: Mode): string {
  if (mode !== 'p') text = text.replace(/\n/g, ' ')
  const runs = new Set<number>()
  for (const run of text.matchAll(/`+/g)) runs.add(run[0].length)
  let n = 1
  while (runs.has(n)) n++
  const fence = '`'.repeat(n)
  // CommonMark strips one space from each side when both are present.
  const pad = text.startsWith('`') || text.endsWith('`') || /^ [\s\S]* $/.test(text) && /[^ ]/.test(text) ? ' ' : ''
  return fence + pad + text + pad + fence
}

function image(node: PMNode): string {
  const alt = String(node.attrs.alt ?? '')
  // A width is written after the description: "![Cat|300](…)" (imagesize.ts).
  const width = imageWidth(node.attrs.width)
  const size = width === null ? '' : `|${width}`
  return `![${escapeAlt(alt, width === null)}${size}](${destination(String(node.attrs.src ?? ''))}${title(node.attrs.title)})`
}

/** `bare`: no size is written after it, so a description ending like one ("a|300") must not read as one. */
function escapeAlt(alt: string, bare = true): string {
  let depth = 0
  let balanced = true
  for (const c of alt) {
    if (c === '[') depth++
    else if (c === ']' && --depth < 0) balanced = false
  }
  // marked reads "\\[" as "\[": a bracket after a backslash is escaped (and so all of them are).
  balanced &&= depth === 0 && !/\\[[\]]/.test(alt)
  const sizeLike = bare ? (SIZE_AT_END.exec(alt)?.index ?? -1) : -1
  let out = ''
  for (let i = 0; i < alt.length; i++) {
    const c = alt[i]
    const next = alt[i + 1]
    if (i === sizeLike) out += '&#124;'
    else if (c === '\\' && (next === undefined || ASCII_PUNCT.test(next))) out += '\\\\'
    else if ((c === '[' || c === ']') && !balanced) out += `\\${c}`
    else if (c === '&' && startsWithEntity(alt.slice(i))) out += '\\&'
    else out += c
  }
  return out
}

function destination(href: string): string {
  if (/[\s<>]/.test(href) || !balancedParens(href)) return `<${href.replace(/[<>\\]/g, (c) => `\\${c}`)}>`
  return href.replace(/\\(?=[!-/:-@[-`{-~]|$)/g, '\\\\')
}

function title(value: unknown): string {
  if (!value) return ''
  return ` "${String(value).replace(/["\\]/g, (c) => `\\${c}`)}"`
}

function balancedParens(text: string): boolean {
  let depth = 0
  for (const c of text) {
    if (c === '(') depth++
    else if (c === ')' && --depth < 0) return false
  }
  return depth === 0
}

// ---------------------------------------------------------------- escaping

// A no-break space is written as "&nbsp;", so it is not whitespace for Markdown.
const isSpace = (c: string | undefined) => c !== undefined && c !== '\u00A0' && /\s/.test(c)
const isAlnum = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c)

function escapeText(text: string, esc: 0 | 1 | 2, before: string | undefined, inLink: boolean): string {
  const keep = esc === 1 && !inLink ? keptAsWritten(text, before) : null
  let out = ''
  for (let i = 0; i < text.length; i++) {
    const c = text[i]
    if (c === '\u00A0') {
      out += '&nbsp;'
      continue
    }
    if (esc === 0) out += c
    else if (esc === 2) out += ASCII_PUNCT.test(c) ? `\\${c}` : c
    else {
      const prev = i > 0 ? text[i - 1] : before
      const next = i + 1 < text.length ? text[i + 1] : undefined
      out += !keep?.has(i) && needsEscape(c, prev, next, text, i, inLink) ? `\\${c}` : c
    }
  }
  return out
}

/** Positions escaping level 1 leaves alone: [[link]] brackets and formulas ("$\{x\}$" must keep its backslashes). */
function keptAsWritten(text: string, before: string | undefined): Set<number> | null {
  let keep = noteLinkBrackets(text)
  for (const f of scanFormulas(text, before)) {
    keep ??= new Set()
    for (let i = f.from; i < f.to; i++) keep.add(i)
  }
  return keep
}

/**
 * Positions of the "[[" and "]]" of [[note links]] in `text`. Escaping level 1
 * leaves them as they are, so a link keeps working in the file (and in other
 * Markdown apps) when something else in the paragraph needs escaping. Should
 * that ever misread, the verification moves on to escaping everything.
 */
function noteLinkBrackets(text: string): Set<number> | null {
  if (!text.includes('[[')) return null
  let keep: Set<number> | null = null
  for (const m of text.matchAll(/\[\[[^[\]\n]+\]\]/g)) {
    const end = m.index + m[0].length
    keep ??= new Set()
    keep.add(m.index).add(m.index + 1).add(end - 2).add(end - 1)
  }
  return keep
}

/** Escaping level 1: escape a character only where Markdown could read it as syntax. */
function needsEscape(c: string, prev: string | undefined, next: string | undefined, text: string, i: number, inLink: boolean): boolean {
  // `prev` undefined = start of the line, which counts as whitespace; `next`
  // undefined = end of this text node, where markup may follow.
  const spaceBefore = prev === undefined || isSpace(prev)
  const spaceAfter = isSpace(next)
  switch (c) {
    case '\\':
      return next === undefined || next === '\n' || ASCII_PUNCT.test(next)
    case '`':
    case '[':
    case ']':
      return true
    case '*':
    case '~':
      return !(spaceBefore && spaceAfter)
    case '_':
      return !((isAlnum(prev) && isAlnum(next)) || (spaceBefore && spaceAfter))
    case '=': {
      // The first "=" of a "==" that could open or close a ==highlight==
      // ("a == b" stays as it is; runs of three or more never count).
      if (next !== '=' || prev === '=' || text[i + 2] === '=') return false
      const after = text[i + 2]
      return after === undefined || !isSpace(after) || !spaceBefore
    }
    case '<':
      return next === undefined || /[A-Za-z/!?]/.test(next)
    case '&':
      return startsWithEntity(text.slice(i))
    case ':':
      return !inLink && /(?:https?|ftp)$/i.test(text.slice(Math.max(0, i - 5), i)) && text.startsWith('//', i + 1)
    case '.':
      return !inLink && /(?:^|[^A-Za-z0-9])www$/i.test(text.slice(Math.max(0, i - 4), i))
    case '@':
      return !inLink && /[A-Za-z0-9._+-]$/.test(text.slice(0, i)) && /^@[A-Za-z0-9-]+\.[A-Za-z0-9]/.test(text.slice(i))
    default:
      return false
  }
}

/** Text at the start of a line that Markdown would read as a block marker. */
function escapeLineStarts(md: string): string {
  return md
    .split('\n')
    .map((line, index) => {
      if (/^(?:#{1,6}(?:[ \t]|$)|>|[-+*](?:[ \t]|$)|`{3,}|~{3,})/.test(line)) return `\\${line}`
      if (/^([-*_])(?:[ \t]*\1){2,}[ \t]*$/.test(line)) return `\\${line}`
      if (index > 0 && /^(?:=+|-+)[ \t]*$/.test(line)) return `\\${line}` // setext underline
      const ordered = /^(\d{1,9})([.)])(?=[ \t]|$)/.exec(line)
      if (ordered) return `${ordered[1]}\\${line.slice(ordered[1].length)}`
      return line
    })
    .join('\n')
}

/**
 * Leading/trailing whitespace of a line is not content in Markdown; keep it as
 * entities. Except inside a "$$…$$" formula spanning lines, which is read back
 * exactly as written (indented lines of an "aligned" formula stay indented).
 */
function encodeEdgeWhitespace(md: string): string {
  const lines = md.split('\n')
  // Line index -> which of its edges are inside a formula (1 = start, 2 = end).
  const inside = new Map<number, number>()
  if (lines.length > 1 && md.includes('$$')) {
    const lineAt = (offset: number) => md.slice(0, offset).split('\n').length - 1
    for (const f of scanFormulas(md)) {
      if (!f.display) continue
      const first = lineAt(f.from)
      const last = lineAt(f.to)
      for (let l = first; l <= last; l++) inside.set(l, (inside.get(l) ?? 0) | (l > first ? 1 : 0) | (l < last ? 2 : 0))
    }
  }
  return lines
    .map((line, index) => {
      const keep = inside.get(index) ?? 0
      let out = line
      if (!(keep & 1) && /^[^\S\n]/.test(out)) out = `&#${out.charCodeAt(0)};${out.slice(1)}`
      if (!(keep & 2) && /[^\S\n]$/.test(out)) out = `${out.slice(0, -1)}&#${out.charCodeAt(out.length - 1)};`
      return out
    })
    .join('\n')
}
