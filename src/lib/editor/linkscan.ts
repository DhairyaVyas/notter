// Finding [[note links]] and #tags in the text the editor shows.
//
// The same rules as the Rust core (crates/notter-core/src/links.rs), applied
// to a textblock's text instead of Markdown (the editor already knows what is
// code, a link or an image):
//
// - `[[Note title]]` / `[[Note title|shown text]]`: on one line, no `[` or
//   `]` inside; the title (before `|`) must not be empty.
// - `#tag`: letters, digits, `_`, `-`, with `/` between parts (`#work/meetings`);
//   at the start of the text or after whitespace or one of ( [ { " ' “ ‘ « , ; * _ ~ > |;
//   must contain a letter (`#1` isn't a tag). URLs are skipped.
//
// Callers replace text that can't hold links (inline code, Markdown links)
// with BREAK characters and inline objects (images, raw HTML) with OBJECT, so
// positions in the string stay positions in the textblock.

/** Stands for a character of inline code or of a Markdown link. */
export const BREAK = '\u0001'
/** Stands for an inline object (image, inline HTML). */
export const OBJECT = '￼'

export interface TextLink {
  kind: 'link'
  /** The whole "[[…]]". */
  from: number
  to: number
  /** The title as typed (spaces around it excluded). */
  targetFrom: number
  targetTo: number
  /** The shown text after "|" (empty when there is none). */
  aliasFrom: number
  aliasTo: number
  /** Title with whitespace collapsed. */
  target: string
  alias: string | null
}

export interface TextTag {
  kind: 'tag'
  /** Including the "#". */
  from: number
  to: number
  /** Without "#", as typed. */
  tag: string
}

export type TextFound = TextLink | TextTag

const TAG_CHAR = /[\p{Alphabetic}\p{N}\p{M}_-]/u
const LETTER = /\p{Alphabetic}/u
const SPACE = /\s/
const TAG_PREFIXES = new Set(['(', '[', '{', '"', "'", '“', '‘', '«', ',', ';', '*', '_', '~', '>', '|', OBJECT])
const MAX_LINK = 1000

const collapse = (s: string) => s.trim().replace(/\s+/g, ' ')

/** Case- and accent-insensitive key of a note title or link target (same as the Rust `title_key`). */
export function titleKey(title: string): string {
  return fold(collapse(title))
}

/** Key of a tag (with or without "#"), as the Rust `tag_key`: "#Work/Café" -> "work/cafe". */
export function tagKey(tag: string): string {
  return fold(tag.trim().replace(/^#+/, '').replace(/^\/+|\/+$/g, ''))
}

function fold(s: string): string {
  return s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
}

/** Can `title` be written as `[[title]]` (no "[", "]", "|", line breaks, not empty)? */
export function isLinkableTitle(title: string): boolean {
  return collapse(title) !== '' && !/[[\]|\n\r]/.test(title)
}

/** Whether a tag may start right after `prev` (undefined = start of the text). */
export function tagMayFollow(prev: string | undefined): boolean {
  return prev === undefined || SPACE.test(prev) || TAG_PREFIXES.has(prev)
}

/** Length of the tag name (without "#") starting at `at`: parts of tag characters joined by single "/". */
export function tagLength(text: string, at: number): number {
  const part = (i: number) => {
    let j = i
    while (j < text.length) {
      const cp = text.codePointAt(j)!
      const ch = String.fromCodePoint(cp)
      if (!TAG_CHAR.test(ch)) break
      j += ch.length
    }
    return j
  }
  let end = part(at)
  if (end === at) return 0
  while (text[end] === '/') {
    const next = part(end + 1)
    if (next === end + 1) break
    end = next
  }
  return end - at
}

/** Every link and tag in `text`, in order. */
export function scanText(text: string): TextFound[] {
  const out: TextFound[] = []
  let i = 0
  while (i < text.length) {
    const c = text[i]
    if (c === '[' && text[i + 1] === '[') {
      const link = parseLink(text, i)
      if (link) {
        out.push(link)
        i = link.to
        continue
      }
      i++
    } else if (c === '#') {
      const tag = tagMayFollow(i > 0 ? text[i - 1] : undefined) ? tagLength(text, i + 1) : 0
      const name = text.slice(i + 1, i + 1 + tag)
      if (tag && LETTER.test(name)) {
        out.push({ kind: 'tag', from: i, to: i + 1 + tag, tag: name })
        i += 1 + tag
      } else i++
    } else if (/[A-Za-z]/.test(c)) {
      i = urlEnd(text, i) ?? i + 1
    } else i++
  }
  return out
}

function parseLink(text: string, at: number): TextLink | null {
  const start = at + 2
  const limit = Math.min(text.length, start + MAX_LINK)
  let sep = -1
  let j = start
  for (; ; j++) {
    if (j >= limit) return null
    const c = text[j]
    if (c === ']' && text[j + 1] === ']') break
    if (c === '[' || c === ']' || c === '\n' || c === BREAK || c === OBJECT) return null
    if (c === '|' && sep === -1) sep = j
  }
  const rawEnd = sep === -1 ? j : sep
  const raw = text.slice(start, rawEnd)
  const lead = raw.length - raw.trimStart().length
  const targetFrom = start + lead
  const targetTo = targetFrom + raw.trim().length
  const target = collapse(raw)
  if (!target) return null
  const alias = sep === -1 ? '' : collapse(text.slice(sep + 1, j))
  return {
    kind: 'link',
    from: at,
    to: j + 2,
    targetFrom,
    targetTo,
    aliasFrom: sep === -1 ? j : sep + 1,
    aliasTo: j,
    target,
    alias: alias || null,
  }
}

/** End of a bare URL ("https://…", "www.…") starting at `i`, or null. */
function urlEnd(text: string, i: number): number | null {
  if (i > 0 && /[\p{Alphabetic}\p{N}]/u.test(text[i - 1])) return null
  const m = /^(?:[A-Za-z0-9+.-]{2,32}:\/\/|www\.)/i.exec(text.slice(i, i + 40))
  if (!m) return null
  let j = i + m[0].length
  while (j < text.length && !SPACE.test(text[j]) && text[j] !== '<' && text[j] !== BREAK && text[j] !== OBJECT) j++
  return j
}
