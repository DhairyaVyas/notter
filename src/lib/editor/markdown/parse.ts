// Markdown -> ProseMirror document.
//
// Uses marked's standard GFM lexer (CommonMark + tables, task lists,
// strikethrough, autolinks) and converts its tokens into nodes of the editor
// schema. See serialize.ts for the opposite direction and the format rules.

import { Marked, type Token, type Tokens } from 'marked'
import type { Mark, Node as PMNode, NodeType, Schema } from '@tiptap/pm/model'
import { decodeEntities } from './entities'
import { blockFormulaExtension, inlineFormulaExtension } from '../formula-scan'

const lexer = new Marked({ gfm: true, breaks: false, pedantic: false, silent: true })
// LaTeX formulas ("$x^2$", "$$" blocks) are kept exactly as written (no escapes or emphasis inside).
lexer.use({ extensions: [blockFormulaExtension, inlineFormulaExtension] })

/** The paragraph text that stands for an empty paragraph (an empty line in the editor). */
export const EMPTY_PARAGRAPH = '&nbsp;'

/** Inline HTML tags that map to marks (everything else is kept verbatim). */
const HTML_MARKS: Record<string, string> = { u: 'underline', strong: 'bold', em: 'italic', del: 'strike' }

export function normalizeLineEndings(md: string): string {
  return md.replace(/^﻿/, '').replace(/\r\n?/g, '\n')
}

/**
 * Relative links to files that aren't notes or web pages (e.g.
 * "../_attachments/x.pdf") are shown as attachment chips.
 */
export function isAttachmentHref(href: string): boolean {
  if (!href || /^[a-z][a-z0-9+.-]*:/i.test(href) || /^[#/\\]/.test(href)) return false
  const ext = /\.([a-z0-9]{1,8})$/i.exec(href.split(/[?#]/)[0])
  return !!ext && !/^(?:md|markdown|html?)$/i.test(ext[1])
}

/** Parses Markdown (a note body without front matter) into a document of `schema`. */
export function parseMarkdown(md: string, schema: Schema): PMNode {
  const source = normalizeLineEndings(md)
  try {
    const tokens = lexer.lexer(source)
    const content = new Converter(schema).blocks(tokens)
    const doc = schema.topNodeType.create(null, content.length ? content : [paragraph(schema)])
    doc.check()
    return doc
  } catch (error) {
    // Should not happen; never lose the text if it does.
    console.error('[editor] markdown parse failed, falling back to plain text', error)
    const lines = source.split('\n')
    return schema.topNodeType.create(
      null,
      lines.map((line) => paragraph(schema, line ? [schema.text(line)] : [])),
    )
  }
}

function paragraph(schema: Schema, content: PMNode[] = []): PMNode {
  return schema.nodes.paragraph.create(null, content)
}

type AnyToken = Token & { tokens?: Token[]; raw: string; text?: string }

class Converter {
  constructor(private schema: Schema) {}

  private node(name: string, attrs: Record<string, unknown> | null, content?: PMNode[]): PMNode {
    const type: NodeType | undefined = this.schema.nodes[name]
    if (!type) throw new Error(`schema has no node "${name}"`)
    return type.create(attrs, content)
  }

  private mark(name: string, attrs?: Record<string, unknown>): Mark {
    return this.schema.marks[name].create(attrs)
  }

  // ---------------------------------------------------------------- blocks

  blocks(tokens: Token[]): PMNode[] {
    const out: PMNode[] = []
    for (const token of tokens) {
      for (const node of this.block(token as AnyToken)) {
        // "1." then "1)", or "*" then "+": separate lists in CommonMark, but
        // written back with the same marker they would merge, so merge now.
        const prev = out[out.length - 1]
        if (prev && mergeableLists(prev, node)) out[out.length - 1] = prev.copy(prev.content.append(node.content))
        else out.push(node)
      }
    }
    return out
  }

  private block(token: AnyToken): PMNode[] {
    switch (token.type) {
      case 'space':
      case 'def': // link reference definitions; references are resolved by marked
      case 'checkbox':
        return []
      case 'paragraph':
      case 'text':
        return [this.paragraphFrom(token)]
      case 'heading': {
        const t = token as Tokens.Heading
        // A setext heading can span lines; a heading in the editor is one line.
        const content = this.textblock(t.tokens).map((n) => (n.isText && n.text!.includes('\n') ? this.schema.text(n.text!.replace(/\n/g, ' '), n.marks) : n))
        return [this.node('heading', { level: t.depth }, content)]
      }
      case 'code': {
        const t = token as Tokens.Code
        const text = codeContent(t)
        return [this.node('codeBlock', { language: t.lang ? t.lang : null }, text ? [this.schema.text(text)] : [])]
      }
      case 'notterMathBlock': {
        const tex = String(token.text ?? '')
        if (!this.schema.nodes.mathBlock) return [paragraph(this.schema, [this.schema.text(token.raw.replace(/\n$/, ''))])]
        return [this.node('mathBlock', null, tex ? [this.schema.text(tex)] : [])]
      }
      case 'hr':
        return [this.node('horizontalRule', null)]
      case 'blockquote': {
        const content = this.blocks((token as Tokens.Blockquote).tokens)
        return [this.node('blockquote', null, content.length ? content : [paragraph(this.schema)])]
      }
      case 'list':
        return this.list(token as Tokens.List)
      case 'table':
        return [this.table(token as Tokens.Table)]
      case 'html': {
        // Without its (up to 3 spaces) indent: written back after a list, an
        // indented block would become part of the list.
        const html = token.raw.replace(/\s+$/, '').replace(/^[ \t]+/, '')
        return html ? [this.node('htmlBlock', { html })] : []
      }
      default: {
        if (token.tokens?.length) return this.blocks(token.tokens)
        const text = token.raw.trim()
        return text ? [paragraph(this.schema, [this.schema.text(text)])] : []
      }
    }
  }

  private paragraphFrom(token: AnyToken): PMNode {
    const raw = token.raw.replace(/^[ \t\n]+|[ \t\n]+$/g, '')
    if (raw === EMPTY_PARAGRAPH) return paragraph(this.schema)
    const tokens = token.tokens ?? [{ type: 'text', raw: token.raw, text: token.text ?? token.raw } as Token]
    return paragraph(this.schema, this.textblock(tokens))
  }

  /** Inline content of one textblock. */
  private textblock(tokens: Token[]): PMNode[] {
    const nodes = this.inline(trimInline(tokens))
    // "<br>" followed by a newline is one line break, not two.
    const out: PMNode[] = []
    nodes.forEach((node, i) => {
      if (!node.isText) return out.push(node)
      let text = node.text!
      const before = out[out.length - 1]
      if (before?.isText && before.text!.endsWith('\n')) text = text.replace(/^\n+/, '')
      if (i === 0 || nodes[i - 1].type.name === 'hardBreak') text = text.replace(/^\n+/, '')
      if (i === nodes.length - 1 || nodes[i + 1].type.name === 'hardBreak') text = text.replace(/\n+$/, '')
      // Keep e.g. an inline "<div>" off the start of a line, where it would
      // start an HTML block when read back; a soft break renders as a space.
      const next = nodes[i + 1]
      if (next?.type.name === 'htmlInline' && BLOCK_HTML_START.test(String(next.attrs.html))) text = text.replace(/\n$/, ' ')
      if (text) out.push(text === node.text ? node : this.schema.text(text, node.marks))
    })
    return out
  }

  private list(token: Tokens.List): PMNode[] {
    if (token.ordered) {
      const start = typeof token.start === 'number' ? token.start : 1
      return [this.node('orderedList', { start }, token.items.map((item) => this.listItem(item, 'ordered')))]
    }
    // "+" bullets are read as "*" (bulleted); "-" is the dashed list.
    const marker = token.raw.trimStart().startsWith('-') ? '-' : '*'
    // GFM lets task items and plain items share one list; the editor keeps
    // them in separate lists, split at each change.
    const out: PMNode[] = []
    let group: Tokens.ListItem[] = []
    let groupIsTask = false
    const flush = () => {
      if (!group.length) return
      out.push(
        groupIsTask
          ? this.node('taskList', null, group.map((item) => this.listItem(item, 'task')))
          : this.node('bulletList', { marker }, group.map((item) => this.listItem(item, 'bullet'))),
      )
      group = []
    }
    for (const item of token.items) {
      const isTask = isTaskItem(item)
      if (group.length && isTask !== groupIsTask) flush()
      groupIsTask = isTask
      group.push(item)
    }
    flush()
    return out
  }

  private listItem(item: Tokens.ListItem, kind: 'ordered' | 'bullet' | 'task'): PMNode {
    const { checkbox, tokens } = splitCheckbox(item)
    let content = this.blocks(tokens)
    let checked = !!item.checked

    const bare = bareCheckbox(item)
    if (kind === 'task' && bare) {
      // "- [ ]" with nothing after it: marked does not see a task, the editor does.
      checked = bare !== '[ ]'
      content = content.slice(1)
    }

    const first = content[0]
    if (!first) {
      content = [paragraph(this.schema)]
    } else if (first.type.name === 'heading') {
      // A list item starting with "# x" or a setext underline: keep it as text.
      content = [paragraph(this.schema, nodesOf(first)), ...content.slice(1)]
    } else if (first.type.name !== 'paragraph') {
      content = [paragraph(this.schema), ...content]
    }

    if (kind === 'ordered' && item.task && checkbox) {
      // Numbered lists have no checkboxes in the editor; keep "[ ] " as text.
      const p = content[0]
      content = [paragraph(this.schema, [this.schema.text(checkbox.raw), ...nodesOf(p)]), ...content.slice(1)]
    }

    if (kind === 'task') return this.node('taskItem', { checked }, content)
    return this.node('listItem', null, content)
  }

  private table(token: Tokens.Table): PMNode {
    const cell = (c: Tokens.TableCell, type: 'tableHeader' | 'tableCell', align: string | null) =>
      this.node(type, { align }, [paragraph(this.schema, this.textblock(c.tokens))])
    const rows = [
      this.node('tableRow', null, token.header.map((c, i) => cell(c, 'tableHeader', token.align[i] ?? null))),
      ...token.rows.map((row) =>
        this.node('tableRow', null, row.map((c, i) => cell(c, 'tableCell', token.align[i] ?? null))),
      ),
    ]
    return this.node('table', null, rows)
  }

  // ---------------------------------------------------------------- inline

  inline(tokens: Token[], marks: readonly Mark[] = []): PMNode[] {
    const out: PMNode[] = []
    const text = (value: string, extra: readonly Mark[] = marks) => {
      if (value) out.push(this.schema.text(value, extra))
    }

    for (let i = 0; i < tokens.length; i++) {
      const token = tokens[i] as AnyToken
      switch (token.type) {
        case 'text':
          if (token.tokens?.length) out.push(...this.inline(token.tokens, marks))
          // `raw`, not `text`: marked decodes numeric references only, and
          // decoding twice would turn "&#38;amp;" into "&".
          else text(decodeEntities(normalizeSoftBreaks(token.raw)))
          break
        case 'escape':
          text(token.text ?? '')
          break
        case 'strong':
          out.push(...this.inline(token.tokens ?? [], this.mark('bold').addToSet(marks)))
          break
        case 'em':
          out.push(...this.inline(token.tokens ?? [], this.mark('italic').addToSet(marks)))
          break
        case 'del':
          out.push(...this.inline(token.tokens ?? [], this.mark('strike').addToSet(marks)))
          break
        case 'codespan':
          text(token.text ?? '', this.mark('code').addToSet(marks))
          break
        case 'br':
          out.push(this.node('hardBreak', null).mark(marks))
          break
        case 'link': {
          const t = token as Tokens.Link
          // A link to an attached file whose text is plain becomes one chip.
          if (!t.autolink && isAttachmentHref(t.href) && this.schema.nodes.attachment) {
            const inner = this.inline(t.tokens, [])
            if (inner.every((n) => n.isText && !n.marks.length)) {
              const name = inner.map((n) => n.text).join('')
              out.push(this.node('attachment', { href: t.href, name, title: t.title || null }).mark(marks))
              break
            }
          }
          const link = this.mark('link', { href: t.href, title: t.title || null }).addToSet(marks)
          // Autolinks are literal: no entity or escape processing in their text.
          if (t.autolink) text(t.text, link)
          else out.push(...this.inline(t.tokens, link))
          break
        }
        case 'image': {
          const t = token as Tokens.Image
          out.push(
            this.node('image', { src: t.href, alt: decodeEntities(t.text) || null, title: t.title || null }).mark(marks),
          )
          break
        }
        case 'html': {
          const raw = token.raw
          if (/^<br\s*\/?>$/i.test(raw)) {
            out.push(this.node('hardBreak', null).mark(marks))
            break
          }
          const open = /^<([a-z]+)>$/i.exec(raw)
          const markName = open ? HTML_MARKS[open[1].toLowerCase()] : undefined
          const close = markName ? findClosingTag(tokens, i, open![1].toLowerCase()) : -1
          // An empty pair ("<u></u>") is kept verbatim like any other HTML.
          if (markName && close > i + 1) {
            out.push(...this.inline(tokens.slice(i + 1, close), this.mark(markName).addToSet(marks)))
            i = close
          } else {
            out.push(this.node('htmlInline', { html: raw }).mark(marks))
          }
          break
        }
        case 'checkbox':
          break
        default:
          if (token.tokens?.length) out.push(...this.inline(token.tokens, marks))
          else text(token.raw)
      }
    }
    return out
  }
}

/** Two adjacent lists that Markdown reads back as one list. */
export function mergeableLists(a: PMNode, b: PMNode): boolean {
  if (a.type !== b.type) return false
  const name = a.type.name
  if (name === 'bulletList') return a.attrs.marker === b.attrs.marker
  return name === 'orderedList' || name === 'taskList'
}

/**
 * Code block content, taken from the source rather than marked's `text`
 * (whose trailing-newline handling differs between versions and block styles):
 * the lines between the fences, or the indented lines without their indent.
 */
function codeContent(token: Tokens.Code): string {
  const lines = token.raw.split('\n')
  const open = /^( {0,3})(`{3,}|~{3,})/.exec(lines[0])
  if (token.codeBlockStyle === 'indented' || !open) {
    const body = lines.map((line) => stripColumns(line, 4))
    while (body.length && !body[body.length - 1].trim()) body.pop()
    return body.join('\n')
  }
  const indent = open[1].length
  const fence = open[2]
  const closing = new RegExp(`^ {0,3}${fence[0] === '`' ? '`' : '~'}{${fence.length},}[ \\t]*$`)
  let end = lines.findIndex((line, i) => i > 0 && closing.test(line))
  if (end === -1) {
    end = lines.length
    while (end > 1 && lines[end - 1] === '') end--
  }
  return lines
    .slice(1, end)
    .map((line) => stripColumns(line, indent))
    .join('\n')
}

/** Removes up to `columns` columns of leading indentation (tabs stop every 4). */
function stripColumns(line: string, columns: number): string {
  let col = 0
  let i = 0
  while (i < line.length && col < columns) {
    if (line[i] === ' ') {
      col++
      i++
    } else if (line[i] === '\t') {
      const width = 4 - (col % 4)
      if (col + width > columns) return ' '.repeat(col + width - columns) + line.slice(i + 1)
      col += width
      i++
    } else break
  }
  return line.slice(i)
}

function nodesOf(node: PMNode): PMNode[] {
  const out: PMNode[] = []
  node.forEach((child) => out.push(child))
  return out
}

/**
 * The item's checkbox and its other tokens. marked puts the checkbox first in a
 * tight item, but inside the first paragraph of a loose one.
 */
function splitCheckbox(item: Tokens.ListItem): { checkbox?: Tokens.Checkbox; tokens: Token[] } {
  const top = item.tokens.find((t) => t.type === 'checkbox') as Tokens.Checkbox | undefined
  if (top) return { checkbox: top, tokens: item.tokens.filter((t) => t !== top) }
  const first = item.tokens[0] as AnyToken | undefined
  const inner = first?.tokens?.[0]
  if (first && (first.type === 'paragraph' || first.type === 'text') && inner?.type === 'checkbox') {
    const raw = first.raw.startsWith(inner.raw) ? first.raw.slice(inner.raw.length) : first.raw
    const rest = { ...first, raw, text: raw, tokens: first.tokens!.slice(1) } as Token
    return { checkbox: inner as Tokens.Checkbox, tokens: [rest, ...item.tokens.slice(1)] }
  }
  return { tokens: item.tokens }
}

function isTaskItem(item: Tokens.ListItem): boolean {
  return item.task || bareCheckbox(item) !== null
}

/** "[ ]" / "[x]" alone as the item's first line (GFM needs text after it). */
function bareCheckbox(item: Tokens.ListItem): string | null {
  if (item.task) return null
  const first = item.tokens[0]
  if (!first || (first.type !== 'text' && first.type !== 'paragraph')) return null
  const raw = first.raw.trim()
  return /^\[[ xX]\]$/.test(raw) ? raw : null
}

/** Finds the `</tag>` that closes the `<tag>` at `index` among sibling tokens. */
function findClosingTag(tokens: Token[], index: number, tag: string): number {
  const openRe = new RegExp(`^<${tag}>$`, 'i')
  const closeRe = new RegExp(`^</${tag}\\s*>$`, 'i')
  let depth = 0
  for (let j = index + 1; j < tokens.length; j++) {
    const t = tokens[j]
    if (t.type !== 'html') continue
    if (openRe.test(t.raw)) depth++
    else if (closeRe.test(t.raw)) {
      if (depth === 0) return j
      depth--
    }
  }
  return -1
}

/**
 * CommonMark drops spaces around a soft line break; the "\n" itself is kept.
 * (A paragraph never holds a blank line, but marked can produce "\n\n" after
 * a failed table interrupt.)
 */
function normalizeSoftBreaks(text: string): string {
  return text.includes('\n') ? text.replace(/[ \t]*\n[ \t\n]*/g, '\n') : text
}

/** Raw HTML that starts an HTML block when it begins a line (CommonMark types 1-6). */
export const BLOCK_HTML_START =
  /^(?:<(?:script|pre|style|textarea)(?:\s|>|$)|<!--|<\?|<![A-Za-z]|<!\[CDATA\[|<\/?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul)(?:\s|\/?>|$))/i

/** Leading/trailing spaces of a paragraph are not content in Markdown. */
function trimInline(tokens: Token[]): Token[] {
  if (!tokens.length) return tokens
  const out = tokens.slice()
  const first = out[0]
  if (first.type === 'text' && !(first as Tokens.Text).tokens) {
    const raw = first.raw.replace(/^[ \t\n]+/, '')
    out[0] = { ...first, raw, text: raw } as Token
  }
  const lastIndex = out.length - 1
  const last = out[lastIndex]
  if (last.type === 'text' && !(last as Tokens.Text).tokens) {
    const raw = last.raw.replace(/[ \t\n]+$/, '')
    out[lastIndex] = { ...last, raw, text: raw } as Token
  }
  return out
}
