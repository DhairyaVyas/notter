// Case- and accent-insensitive matching helpers (same folding as the Rust search).

import { withoutImageSize } from './editor/markdown/imagesize'

/** "Café" -> "cafe" */
export function fold(s: string): string {
  return s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
}

export function searchTerms(query: string): string[] {
  return fold(query).split(/\s+/).filter(Boolean)
}

export interface Segment {
  text: string
  match: boolean
}

/** Splits `text` into matching / non-matching pieces for highlighting. */
export function highlight(text: string, terms: string[]): Segment[] {
  if (!terms.length || !text) return [{ text, match: false }]
  // Fold character by character, remembering where each folded char came from.
  let folded = ''
  const map: number[] = []
  let i = 0
  for (const ch of text) {
    const f = fold(ch)
    folded += f
    for (let k = 0; k < f.length; k++) map.push(i)
    i += ch.length
  }
  map.push(text.length)
  const marks = new Array<boolean>(text.length).fill(false)
  for (const t of terms) {
    let from = 0
    for (;;) {
      const at = folded.indexOf(t, from)
      if (at < 0) break
      const start = map[at]
      const end = map[Math.min(at + t.length, map.length - 1)]
      for (let k = start; k < Math.max(end, start + 1); k++) marks[k] = true
      from = at + Math.max(t.length, 1)
    }
  }
  const out: Segment[] = []
  for (let k = 0; k < text.length; k++) {
    const last = out[out.length - 1]
    if (last && last.match === marks[k]) last.text += text[k]
    else out.push({ text: text[k], match: marks[k] })
  }
  return out
}

/** Markdown -> readable plain text (for "Copy as Text" and .txt exports). */
export function markdownToPlain(md: string): string {
  let fence = false
  const out: string[] = []
  for (const line of md.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) {
      fence = !fence
      continue
    }
    if (fence) {
      out.push(line)
      continue
    }
    if (/^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/.test(line) && line.includes('-')) continue // table rule
    if (/^\s*(?:<div class="columns">|<!-- column -->|<\/div>)\s*$/.test(line)) continue // columns
    let l = line
      .replace(/^(\s*)#{1,6}\s+/, '$1')
      .replace(/^(\s*)[-*+]\s+\[[xX]\]\s+/, '$1☑ ')
      .replace(/^(\s*)[-*+]\s+\[ \]\s+/, '$1☐ ')
      .replace(/^(\s*)[*+]\s+/, '$1• ')
      .replace(/^(\s*)>\s?/, '$1')
      .replace(/^\s*([-*_])(\s*\1){2,}\s*$/, '———')
      // Callouts: "[!WARNING] Title" -> "Warning: Title".
      .replace(/^(\s*)\[!([A-Za-z][\w-]*)\][-+]?[ \t]*(.*)$/, (_m, s: string, t: string, title: string) =>
        `${s}${t[0].toUpperCase()}${t.slice(1).toLowerCase()}${title ? `: ${title}` : ''}`,
      )
    l = l
      .replace(/!\[([^\]]*)\]\([^)]*\)/g, (_m, alt: string) => withoutImageSize(alt)) // "Cat|300": no size
      .replace(/\[([^\]]+)\]\(<?([^)\s>]+)>?[^)]*\)/g, (_m, t: string, u: string) => (t === u ? t : `${t} (${u})`))
      .replace(/<\/?u>/g, '')
      .replace(/<mark(?:\s[^>]*)?>|<\/mark>|<span style="[^"]*">|<\/span>/g, '')
      .replace(/(^|[^\w=])==(?=[^\s=])(.*?[^\s=])==(?![\w=])/g, '$1$2')
      .replace(/(\*\*|__)(?=\S)(.+?)(?<=\S)\1/g, '$2')
      .replace(/(?<![\w*])\*(?=\S)(.+?)(?<=\S)\*(?!\*)/g, '$1')
      .replace(/(?<![\w_])_(?=\S)(.+?)(?<=\S)_(?![\w_])/g, '$1')
      .replace(/~~(.+?)~~/g, '$1')
      .replace(/`([^`]+)`/g, '$1')
      .replace(/\\([\\`*_{}[\]()#+\-.!|~<>])/g, '$1')
    out.push(l)
  }
  return out.join('\n').replace(/\n{3,}/g, '\n\n').trim() + '\n'
}
