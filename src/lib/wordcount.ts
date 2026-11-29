// Word count for a note (or the selected part): words, characters,
// paragraphs and reading time. Computed once when asked, never while typing.
//
// Words are runs of letters and digits between spaces ("don't", "e-mail" and
// "3.14" are one word each; a lone "–" is none). Chinese and Japanese are
// written without spaces, so each of their characters counts as a word, as in
// word processors. Korean uses spaces and is counted like English.

export interface TextStats {
  words: number
  /** User-perceived characters (an emoji with a skin tone is one), spaces included. */
  characters: number
  charactersNoSpaces: number
  /** Lines (paragraphs, headings, list items, table cells) with any text. */
  paragraphs: number
  /** At about 230 words a minute. */
  readingMinutes: number
}

export const WORDS_PER_MINUTE = 230

// Han (Chinese characters, kanji), hiragana and katakana, plus the marks used
// inside their words (ー long vowel, 々 repetition).
const CJK_CHAR = '\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}\\u30fc\\u3005'
const TOKEN = new RegExp(`[${CJK_CHAR}]|[^\\s${CJK_CHAR}]+`, 'gu')
const CJK = new RegExp(`^[${CJK_CHAR}]$`, 'u')
const WORDLIKE = /[\p{L}\p{N}]/u

export function countWords(text: string): number {
  let n = 0
  for (const [token] of text.matchAll(TOKEN)) if (CJK.test(token) || WORDLIKE.test(token)) n++
  return n
}

type Segmenter = { segment(text: string): Iterable<{ segment: string }> }
let graphemes: Segmenter | null | undefined

/** Characters as people count them: "é" written as e + accent, or 👍🏽, is one. */
function characters(text: string): { all: number; noSpaces: number } {
  if (graphemes === undefined) {
    const Seg = (Intl as unknown as { Segmenter?: new (l?: string, o?: object) => Segmenter }).Segmenter
    graphemes = Seg ? new Seg(undefined, { granularity: 'grapheme' }) : null
  }
  let all = 0
  let noSpaces = 0
  const parts: Iterable<string> = graphemes ? [...graphemes.segment(text)].map((s) => s.segment) : Array.from(text)
  for (const g of parts) {
    all++
    if (!/^\s+$/u.test(g)) noSpaces++
  }
  return { all, noSpaces }
}

/** Stats for a note given as its text blocks (see NotterEditor.textBlocks). */
export function textStats(blocks: readonly string[]): TextStats {
  const s: TextStats = { words: 0, characters: 0, charactersNoSpaces: 0, paragraphs: 0, readingMinutes: 0 }
  for (const block of blocks) {
    if (!block.trim()) continue
    s.paragraphs++
    s.words += countWords(block)
    const c = characters(block)
    s.characters += c.all
    s.charactersNoSpaces += c.noSpaces
  }
  s.readingMinutes = s.words / WORDS_PER_MINUTE
  return s
}

/** "Less than a minute", "4 minutes", "1 hour 5 minutes". */
export function readingTime(minutes: number): string {
  if (minutes <= 0) return '—'
  if (minutes < 1) return 'Less than a minute'
  const total = Math.round(minutes)
  const h = Math.floor(total / 60)
  const m = total % 60
  const part = (n: number, unit: string) => `${n} ${unit}${n === 1 ? '' : 's'}`
  if (!h) return part(m, 'minute')
  return m ? `${part(h, 'hour')} ${part(m, 'minute')}` : part(h, 'hour')
}
