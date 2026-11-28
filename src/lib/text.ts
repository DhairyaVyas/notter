// Case- and accent-insensitive matching helpers (same folding as the Rust search).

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
