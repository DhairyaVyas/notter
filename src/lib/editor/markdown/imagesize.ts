// Picture sizes in Markdown, written the way Obsidian does: "![Cat|300](cat.png)"
// is the picture 300 px wide. Other Markdown apps still show the picture (with
// "Cat|300" as its description), and every scan for links and attachments
// still finds it, since only the text inside [ ] changes.
//
// - "|300x200" (width x height) is read too; only the width is kept.
// - A "|" that isn't followed by just a size stays part of the description.
// - A description that really ends like a size ("Score|100") is written with
//   "&#124;" for its last "|", so it isn't read back as one (serialize.ts).

import { Marked, Renderer, type MarkedExtension, type Tokens } from 'marked'

/** Narrowest width a picture can be dragged to (px). */
export const MIN_IMAGE_WIDTH = 48
/** Widest width that can be saved (px); anything wider is shown at the text width anyway. */
const MAX_SAVED_WIDTH = 99999

/** "|300" or "|300x200" at the end of a description. */
export const SIZE_AT_END = /\|([1-9]\d{0,4})(?:x\d{1,5})?$/

/** A width that can be saved: a whole number of pixels (1 to 99999), else null. */
export function imageWidth(value: unknown): number | null {
  const n = typeof value === 'string' && /^\s*\d+(?:\.\d+)?\s*(?:px)?\s*$/.test(value) ? parseFloat(value) : value
  if (typeof n !== 'number' || !Number.isFinite(n)) return null
  const w = Math.round(n)
  return w >= 1 && w <= MAX_SAVED_WIDTH ? w : null
}

/** An odd number of backslashes right before `i`: the character there is escaped. */
function escapedAt(text: string, i: number): boolean {
  let n = 0
  while (i - n - 1 >= 0 && text[i - n - 1] === '\\') n++
  return n % 2 === 1
}

/**
 * Splits the size off an image label as written in the file (escapes still
 * in it): "Cat|300" -> { label: 'Cat', width: 300 }. An escaped "\|" is text.
 */
export function splitImageSize(label: string): { label: string; width: number | null } {
  const m = SIZE_AT_END.exec(label)
  if (!m || escapedAt(label, m.index)) return { label, width: null }
  return { label: label.slice(0, m.index), width: Number(m[1]) }
}

/**
 * The description without its size, for plain text (previews, Copy as Text).
 * "\|300" counts as a size here: in a table that's how the size is written.
 */
export function withoutImageSize(alt: string): string {
  return alt.replace(/\\?\|[1-9]\d{0,4}(?:x\d{1,5})?$/, '')
}

/**
 * For HTML made with marked (web page export, printing a folder): pictures
 * with a size get width="…" and lose the size from their description.
 */
export const sizedImages: MarkedExtension = {
  renderer: {
    image(token: Tokens.Image) {
      const { label, width } = splitImageSize(token.text)
      if (width === null) return false
      // The description as text, as marked makes it ("*Cat*|300" -> "Cat"), without the size.
      const text = token.tokens ? this.parser.parseInline(token.tokens, this.parser.textRenderer) : label
      const alt = text.replace(SIZE_AT_END, '')
      const html = Renderer.prototype.image.call(this, { ...token, text: alt, tokens: undefined } as unknown as Tokens.Image)
      return html.replace(/^<img /, `<img width="${width}" `)
    },
  },
}

/** marked with sized pictures, for HTML made from a note. */
export const htmlMarked = new Marked(sizedImages)
