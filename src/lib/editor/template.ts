// Note templates: a template is an ordinary note; a new note made from it
// gets its text with the placeholders filled in, like a snippet:
// {date}, {time}, {datetime}, {title} and {cursor} (where the caret goes).
//
// Placeholders are filled in after parsing the Markdown, so a value can never
// turn into Markdown syntax (a date like "29. November" at the start of a line
// stays text, it doesn't become a numbered list).

import { Fragment, type Node as PMNode } from '@tiptap/pm/model'
import { getHeadlessSchema, parseMarkdown, serializeMarkdown } from './markdown'
import { CURSOR, mapText, placeholderFiller } from './slash'

/** The title {title} gets when the template's user didn't choose one. */
export const DEFAULT_TEMPLATE_TITLE = 'New Note'

/**
 * Where the caret goes in the new note: in its `block`-th text block (lines,
 * headings, list items and table cells count, in document order), from
 * `from` to `to` characters into it (equal: no selection). `end`: the end of
 * the note.
 */
export type TemplateCaret = { block: number; from: number; to: number } | 'end'

export interface TemplateOptions {
  dateFormat: string
  timeFormat: string
  /** What {title} becomes (default "New Note"). */
  title?: string
  /** Daily notes: the note's first line becomes `title`, whatever the template's first line is. */
  replaceTitle?: boolean
  now?: Date
}

export interface FilledTemplate {
  /** The new note's text. */
  markdown: string
  caret: TemplateCaret
}

/** Text blocks in document order. */
function textblocks(doc: PMNode): PMNode[] {
  const out: PMNode[] = []
  doc.descendants((node) => {
    if (node.isTextblock) {
      out.push(node)
      return false
    }
    return true
  })
  return out
}

/** The new note's text from a template's Markdown, and where its caret goes. */
export function fillTemplate(template: string, o: TemplateOptions): FilledTemplate {
  const schema = getHeadlessSchema()
  const title = o.title?.trim() || DEFAULT_TEMPLATE_TITLE
  const { fill, cursorPlaced } = placeholderFiller(o.now ?? new Date(), o, { title })
  let doc = parseMarkdown(template.replaceAll(CURSOR, ''), schema)

  // The template's title line is its own title ("Daily template"): replaced by
  // the note's title. Empty lines above it go too.
  if (o.replaceTitle) {
    const blocks: PMNode[] = []
    let dropping = true
    doc.content.forEach((node) => {
      if (dropping && node.isTextblock) {
        if (node.textContent.trim()) dropping = false
        return
      }
      dropping = false
      blocks.push(node)
    })
    const heading = schema.nodes.heading.create({ level: 1 }, schema.text('{title}'))
    doc = doc.copy(Fragment.fromArray([heading, ...blocks]))
  }

  const titleOnly = textblocks(doc)[0]?.textContent.trim() === '{title}'
  doc = doc.copy(mapText(doc.content, fill))

  let caret: TemplateCaret = 'end'
  if (cursorPlaced()) {
    textblocks(doc).some((block, index) => {
      let offset = 0
      let found = -1
      block.forEach((child) => {
        if (found === -1 && child.isText) {
          const i = child.text!.indexOf(CURSOR)
          if (i !== -1) found = offset + i
        }
        offset += child.nodeSize
      })
      if (found !== -1) caret = { block: index, from: found, to: found }
      return found !== -1
    })
    doc = doc.copy(mapText(doc.content, (t) => t.replaceAll(CURSOR, '')))
  } else if (titleOnly && !o.title?.trim()) {
    // "# {title}" and no title chosen: "New Note" is selected, ready to type over.
    caret = { block: 0, from: 0, to: DEFAULT_TEMPLATE_TITLE.length }
  }
  return { markdown: serializeMarkdown(doc), caret }
}
