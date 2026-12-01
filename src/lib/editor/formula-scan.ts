// Finding LaTeX formulas in text: inline "$…$" and "$$…$$", plus "$$" blocks
// (a "$$" line, the formula, a closing "$$" line).
//
// The rules follow Pandoc, so money stays money:
// - an opening "$" is followed by a non-space character, and a closing "$" is
//   preceded by one ("$5 and $10" is not a formula: the second "$" has a space
//   before it, which ends the attempt);
// - a closing "$" must not be followed by a digit ("$5/$10");
// - an inline formula stays on one line; "\$" inside it is not the end.
// One extra rule against false alarms: an opening "$" right after a letter,
// a digit or a backslash doesn't count ("5$ or 10$", "US$5", "\$x$").
//
// Used by the Markdown reader (formula text is kept exactly as written, so
// "\{", "\\" and "_" survive), the writer (no escaping inside formulas) and
// the editor's formula drawing (visuals.ts). Code and links are skipped by
// the callers (they pass a BREAK character for them, see linkscan.ts).

import type { TokenizerExtension, Tokens } from 'marked'
import { BREAK, OBJECT } from './linkscan'

export interface Formula {
  /** Offsets in the text: the formula with its "$" / "$$" delimiters. */
  from: number
  to: number
  /** The LaTeX between the delimiters. */
  tex: string
  /** "$$…$$": shown on its own line, centred. */
  display: boolean
}

const isSpace = (c: string | undefined) => c !== undefined && /\s/.test(c)
const isDigit = (c: string | undefined) => c !== undefined && c >= '0' && c <= '9'
/** Characters that can't be part of a formula (code, links, pictures). */
const isStop = (c: string) => c === BREAK || c === OBJECT

/** Whether a "$" after `prev` (undefined = start of the text) may open a formula. */
export function mayOpen(prev: string | undefined): boolean {
  return prev === undefined || !/[A-Za-z0-9\\$]/.test(prev)
}

/**
 * The formula starting at `text[i]` (a "$"), or null. `prev` is the character
 * before it (undefined at the start of the text).
 */
export function formulaAt(text: string, i: number, prev: string | undefined = i > 0 ? text[i - 1] : undefined): Formula | null {
  if (text[i] !== '$' || !mayOpen(prev)) return null
  if (text[i + 1] === '$') {
    // "$$…$$": may span lines, but not a blank line; no "$" right after the
    // opening (that would be "$$$").
    if (text[i + 2] === '$') return null
    for (let j = i + 2; j < text.length; j++) {
      const c = text[j]
      if (isStop(c)) return null
      if (c === '\n' && /^\n[^\S\n]*\n/.test(text.slice(j, j + 40))) return null
      if (c === '\\') {
        j++
        continue
      }
      if (c === '$') {
        if (text[j + 1] !== '$') return null
        const tex = text.slice(i + 2, j)
        return tex.trim() ? { from: i, to: j + 2, tex, display: true } : null
      }
    }
    return null
  }
  const first = text[i + 1]
  if (first === undefined || isSpace(first)) return null
  for (let j = i + 1; j < text.length; j++) {
    const c = text[j]
    if (c === '\n' || isStop(c)) return null
    if (c === '\\') {
      if (j + 1 < text.length && (text[j + 1] === '\n' || isStop(text[j + 1]))) return null
      j++
      continue
    }
    if (isSpace(c)) {
      let k = j
      while (k < text.length && isSpace(text[k]) && text[k] !== '\n') k++
      if (text[k] === '$') return null // "$5 and $": a closing "$" needs a non-space before it
      j = k - 1
      continue
    }
    if (c === '$') {
      if (isDigit(text[j + 1])) return null // "$5/$10"
      return { from: i, to: j + 1, tex: text.slice(i + 1, j), display: false }
    }
  }
  return null
}

/** All formulas in `text`, left to right. `before`: the character before the text, if any. */
export function scanFormulas(text: string, before?: string): Formula[] {
  const out: Formula[] = []
  if (!text.includes('$')) return out
  let i = text.indexOf('$')
  while (i !== -1) {
    const f = formulaAt(text, i, i > 0 ? text[i - 1] : before)
    if (f) {
      out.push(f)
      i = text.indexOf('$', f.to)
    } else {
      // Skip a whole "$$" run that didn't open anything.
      let k = i + 1
      while (text[k] === '$') k++
      i = text.indexOf('$', k)
    }
  }
  return out
}

// ------------------------------------------------------------ "$$" blocks

const FENCE = /^( {0,3})\$\$[ \t]*$/

/** Removes up to `columns` spaces of indentation. */
const unindent = (line: string, columns: number) => line.replace(new RegExp(`^ {0,${columns}}`), '')

/**
 * A "$$" block at the start of `src`: an opening line "$$", the formula, and
 * a closing line "$$". Returns its length in `src` (including the newline
 * after the closing line) and the formula, or null.
 */
export function mathBlockAt(src: string): { length: number; tex: string } | null {
  const firstEnd = src.indexOf('\n')
  if (firstEnd === -1) return null
  const open = FENCE.exec(src.slice(0, firstEnd))
  if (!open) return null
  const indent = open[1].length
  const lines: string[] = []
  let pos = firstEnd + 1
  while (pos <= src.length) {
    let end = src.indexOf('\n', pos)
    if (end === -1) end = src.length
    const line = src.slice(pos, end)
    if (FENCE.test(line)) return { length: Math.min(src.length, end + 1), tex: lines.join('\n') }
    lines.push(unindent(line, indent))
    if (end === src.length) break
    pos = end + 1
  }
  return null
}

/**
 * Where a "$$" block starts on a later line of the paragraph at the start of
 * `src` (to end the paragraph there), or -1. (marked passes the paragraph
 * without its first character, so only lines after a newline count.)
 */
export function mathBlockStart(src: string): number {
  // Only the paragraph about to be read matters: up to the first blank line
  // (looking further would make reading a long note slow).
  const blank = src.search(/\n[^\S\n]*\n/)
  const scope = blank === -1 ? src : src.slice(0, blank)
  if (!scope.includes('$$')) return -1
  const re = /\n( {0,3}\$\$[ \t]*)(?=\n|$)/g
  for (let m = re.exec(scope); m; m = re.exec(scope)) {
    if (mathBlockAt(src.slice(m.index + 1))) return m.index + 1
  }
  return -1
}

// ------------------------------------------------------- marked extensions

/**
 * The last character of the text a previous inline token shows (for the
 * opening-"$" rule), as the editor sees it: "*bold*$x$" ends in "d"; code,
 * links and pictures count as no character (the editor skips them).
 */
function lastChar(tokens: Tokens.Generic[] | undefined): string | undefined {
  const t = tokens?.[tokens.length - 1]
  if (!t || t.type === 'codespan' || t.type === 'link' || t.type === 'image') return undefined
  const shown = ['text', 'escape', 'em', 'strong', 'del'].includes(t.type)
  if (shown && Array.isArray(t.tokens) && t.tokens.length) return lastChar(t.tokens as Tokens.Generic[])
  const s = shown ? String(t.text ?? t.raw) : String(t.raw ?? '')
  return s ? s[s.length - 1] : undefined
}

const LOOK_AHEAD = 2048

/**
 * For an inline extension's `start`: where `needle` next appears in `src`,
 * looking only a little way ahead. Marked asks again from every place where
 * the text could change, and searching to the end each time made one long
 * line take seconds to minutes. When the needle isn't near, it says "maybe
 * here" at a space near the end of the window (so no word, link or address is
 * split): the plain text is only cut in two there and the search goes on.
 */
export function startWithin(src: string, needle: string): number | undefined {
  if (src.length <= LOOK_AHEAD) {
    const i = src.indexOf(needle)
    return i === -1 ? undefined : i
  }
  const head = src.slice(0, LOOK_AHEAD)
  const i = head.indexOf(needle)
  if (i !== -1) return i
  const space = head.lastIndexOf(' ')
  return space > 0 ? space : LOOK_AHEAD - needle.length
}

const longestSeen = new WeakMap<object, string>()

/**
 * The source character just before `src` (the rest of the text being read;
 * `tokens` is what was read before it), or undefined at its start. Marked keeps
 * adding plain text to one growing token, and reading a character of that token
 * copies all of it, so a long line took seconds: an earlier, longer `src` of
 * the same text has the character instead.
 */
export function charBefore(src: string, tokens: Tokens.Generic[]): string | undefined {
  const seen = longestSeen.get(tokens)
  if (seen !== undefined && seen.length > src.length) return seen[seen.length - src.length - 1]
  longestSeen.set(tokens, src)
  const raw = tokens[tokens.length - 1]?.raw
  return raw ? raw[raw.length - 1] : undefined
}

/** Inline "$…$" / "$$…$$": kept as literal text (the reader turns unknown tokens into their raw text). */
export const inlineFormulaExtension: TokenizerExtension = {
  name: 'notterFormula',
  level: 'inline',
  start(src: string) {
    return startWithin(src, '$')
  },
  tokenizer(src: string, tokens: Tokens.Generic[]) {
    if (src[0] !== '$') return undefined
    // After plain text the character before is that text's last one (see charBefore).
    const prev = tokens[tokens.length - 1]?.type === 'text' ? charBefore(src, tokens) : lastChar(tokens)
    const f = formulaAt(src, 0, prev)
    if (!f) return undefined
    const raw = src.slice(0, f.to)
    return { type: 'notterFormula', raw, text: raw }
  },
}

/** A "$$" line, the formula, a "$$" line: the editor's formula block. */
export const blockFormulaExtension: TokenizerExtension = {
  name: 'notterMathBlock',
  level: 'block',
  start(src: string) {
    const i = mathBlockStart(src)
    return i === -1 ? undefined : i
  },
  tokenizer(src: string) {
    const b = mathBlockAt(src)
    if (!b) return undefined
    return { type: 'notterMathBlock', raw: src.slice(0, b.length), text: b.tex }
  },
}
