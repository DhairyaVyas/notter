// Keeps *emphasis* and _emphasis_ linear on a long line of openers that never
// close (".*a .*a .*a …", which a note arriving by sync or a share can hold).
//
// marked skips an opener when no closing run could follow it, but it counts any
// `*`/`_` run that isn't after a space as a possible closer, so in ".*a" every
// run qualifies and each opener scans the rest of the line: quadratic (40 KB
// took about 8 seconds). A closing run must be right-flanking (CommonMark): not
// after whitespace, and after punctuation only when followed by whitespace,
// punctuation or the end. Every closer marked accepts is one, so an opener with
// no right-flanking run of its character after it can't match: it's skipped
// without the scan.

import type { MarkedExtension } from 'marked'

const WS = /\s/u
/** Punctuation before a run: marked's GFM rules don't count "~". */
const PUNCT_BEFORE = /(?!~)[\p{P}\p{S}]/u
const PUNCT_AFTER = /[\p{P}\p{S}]/u

/** Where the last right-flanking run of `*` and of `_` starts (-1: none). */
export function lastRightFlanking(text: string): { '*': number; _: number } {
  const last = { '*': -1, _: -1 }
  for (let i = 0; i < text.length; i++) {
    const c = text[i]
    if (c !== '*' && c !== '_') continue
    let end = i + 1
    while (end < text.length && text[end] === c) end++
    const before = i === 0 ? '\n' : text[i - 1]
    const after = end < text.length ? text[end] : '\n'
    if (!WS.test(before) && (!PUNCT_BEFORE.test(before) || WS.test(after) || PUNCT_AFTER.test(after))) last[c] = i
    i = end - 1
  }
  return last
}

let seen: string | null = null
let seenLast = { '*': -1, _: -1 }

/** Add to every Marked instance that reads notes. */
export const linearEmphasis: MarkedExtension = {
  tokenizer: {
    emStrong(src: string, maskedSrc: string) {
      const c = src[0]
      if (c !== '*' && c !== '_') return false
      // The same text is asked about once per opener: worked out once.
      if (maskedSrc !== seen) {
        seen = maskedSrc
        seenLast = lastRightFlanking(maskedSrc)
      }
      // No closing run after this opener: not emphasis (marked's own check
      // would scan the rest of the line to find that out).
      if (seenLast[c] <= maskedSrc.length - src.length) return undefined
      return false
    },
  },
}
