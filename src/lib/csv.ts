// CSV and TSV files: decoding, a one-pass row index, and rows parsed on demand.
//
// Built for big files (hundreds of thousands of rows). The text is scanned once
// for where each row starts (no strings are made), and only the rows on screen
// are split into cells. Sorting and filtering work from the same index. For big
// files csv.worker.ts runs the scan, sorts and filters off the UI thread (see
// csvSource.ts); small ones are handled right here.
//
// Parsing follows RFC 4180: fields in double quotes may hold delimiters, line
// breaks and "" (a quote); rows end with CRLF, LF or CR. Leniently, a quote that
// doesn't start a field is an ordinary character, and empty lines are skipped.

/** Bigger files are refused (they'd need several times this much memory). */
export const MAX_BYTES = 200 * 1024 * 1024
/** Up to this size everything runs on the UI thread (a few milliseconds). */
export const SYNC_BYTES = 1024 * 1024
/**
 * What fits in a note as a table: data rows (after the header row), columns,
 * and cells in all (typing in a bigger table gets sluggish).
 */
export const NOTE_TABLE = { rows: 500, cols: 50, cells: 10_000 }

/** Whether a table of `rows` data rows (plus the header) and `cols` columns fits in a note. */
export const fitsInNote = (rows: number, cols: number) =>
  rows <= NOTE_TABLE.rows && cols <= NOTE_TABLE.cols && (rows + 1) * cols <= NOTE_TABLE.cells

export type Delimiter = ',' | ';' | '\t' | '|'
const DELIMITERS: Delimiter[] = [',', ';', '\t', '|']

export const isCsvName = (name: string) => /\.(csv|tsv)$/i.test(name.split(/[?#]/)[0])

/** "../_attachments/01abc.csv" -> "01abc.csv" */
export function fileNameOf(href: string): string {
  const last = href.split(/[?#]/)[0].split('/').pop() ?? ''
  try {
    return decodeURIComponent(last)
  } catch {
    return last
  }
}

/** "Too big" message for files over MAX_BYTES. */
export const tooBigMessage = (bytes: number) =>
  `This file is too big to open in Notter (${Math.round(bytes / 1048576)} MB; the limit is 200 MB). Open it in another app instead.`

// ------------------------------------------------------------------ text

/**
 * Bytes -> text. UTF-8 (the usual), UTF-16 when the file starts with its byte
 * order mark (Excel's "Unicode Text"), otherwise Windows-1252 (older Excel
 * exports), which can decode anything.
 */
export function decode(bytes: Uint8Array): { text: string; encoding: string } {
  let encoding = bytes[0] === 0xff && bytes[1] === 0xfe ? 'utf-16le' : bytes[0] === 0xfe && bytes[1] === 0xff ? 'utf-16be' : 'utf-8'
  let text: string
  if (encoding === 'utf-8') {
    try {
      text = new TextDecoder('utf-8', { fatal: true }).decode(bytes)
    } catch {
      encoding = 'windows-1252'
      text = new TextDecoder('windows-1252').decode(bytes)
    }
  } else {
    text = new TextDecoder(encoding).decode(bytes)
  }
  // TextDecoder drops a byte order mark already; this catches a doubled one.
  if (text.charCodeAt(0) === 0xfeff) text = text.slice(1)
  return { text, encoding }
}

/** Text files don't contain NUL characters; images, spreadsheets (.xlsx) and the like do. */
export const looksBinary = (text: string) => text.slice(0, 8192).includes('\0')

/**
 * The delimiter: `.tsv` means tab; otherwise whichever of , ; tab | splits the
 * first rows into the same number (2 or more) of fields most consistently.
 */
export function detectDelimiter(text: string, name = ''): Delimiter {
  if (/\.(tsv|tab)$/i.test(name)) return '\t'
  const sample = text.slice(0, 64 * 1024)
  let best: Delimiter = ','
  let bestScore = 0
  for (const d of DELIMITERS) {
    const index = indexRows(sample, d, 20)
    // A row cut off by the end of the sample would count wrong.
    const n = index.complete && sample.length < text.length ? Math.max(1, index.rows - 1) : index.rows
    const counts = new Map<number, number>()
    for (let r = 0; r < n; r++) {
      const k = parseRow(sample, index.starts[r], d).length
      counts.set(k, (counts.get(k) ?? 0) + 1)
    }
    for (const [fields, rows] of counts) {
      // More rows agreeing wins; then more fields.
      const score = fields > 1 ? rows * 1000 + Math.min(fields, 999) : 0
      if (score > bestScore) {
        bestScore = score
        best = d
      }
    }
  }
  return best
}

// ----------------------------------------------------------------- index

export interface RowIndex {
  /** Where each row starts in the text; starts[rows] is where the last one ends. */
  starts: Uint32Array
  /** Rows found, the header row included. */
  rows: number
  /** The most fields in any row. */
  cols: number
  /** False when `limit` stopped the scan early. */
  complete: boolean
}

/** One pass over the text: row starts and the column count. Stops after `limit` rows. */
export function indexRows(text: string, delimiter: string, limit = Infinity): RowIndex {
  const len = text.length
  const d = delimiter.charCodeAt(0)
  let starts = new Uint32Array(Math.min(Math.max(64, len >>> 5), 1 << 22, limit + 1))
  let rows = 0
  let cols = 0
  let fields = 1
  let rowStart = 0
  let fieldStart = true
  let i = 0
  const push = (at: number) => {
    if (rows + 1 >= starts.length) {
      const grown = new Uint32Array(starts.length * 2)
      grown.set(starts)
      starts = grown
    }
    starts[rows++] = at
    if (fields > cols) cols = fields
  }
  while (i < len) {
    const c = text.charCodeAt(i)
    if (c === 34 && fieldStart) {
      // A quoted field: jump to its closing quote ("" is a quote inside).
      i++
      for (;;) {
        const q = text.indexOf('"', i)
        if (q < 0) {
          i = len
          break
        }
        if (text.charCodeAt(q + 1) === 34) {
          i = q + 2
          continue
        }
        i = q + 1
        break
      }
      fieldStart = false
    } else if (c === d) {
      fields++
      fieldStart = true
      i++
    } else if (c === 10 || c === 13) {
      const empty = i === rowStart
      if (!empty) push(rowStart)
      i += c === 13 && text.charCodeAt(i + 1) === 10 ? 2 : 1
      rowStart = i
      fields = 1
      fieldStart = true
      if (!empty && rows >= limit) {
        starts[rows] = i
        return { starts: starts.subarray(0, rows + 1), rows, cols, complete: i >= len }
      }
    } else {
      fieldStart = false
      i++
    }
  }
  if (len > rowStart) push(rowStart)
  starts[rows] = len
  return { starts: starts.subarray(0, rows + 1), rows, cols, complete: true }
}

// ------------------------------------------------------------------ rows

/** Index just past the field starting at `i` (at its delimiter, line break or the end). */
function skipField(text: string, i: number, d: number): number {
  const len = text.length
  if (text.charCodeAt(i) === 34) {
    i++
    for (;;) {
      const q = text.indexOf('"', i)
      if (q < 0) return len
      if (text.charCodeAt(q + 1) === 34) i = q + 2
      else {
        i = q + 1
        break
      }
    }
  }
  while (i < len) {
    const c = text.charCodeAt(i)
    if (c === d || c === 10 || c === 13) break
    i++
  }
  return i
}

/** The value of the field from `i` to `end` (quotes removed, "" -> "). */
function fieldValue(text: string, i: number, end: number): string {
  if (text.charCodeAt(i) !== 34) return text.slice(i, end)
  let value = ''
  i++
  for (;;) {
    const q = text.indexOf('"', i)
    if (q < 0 || q >= end) return value + text.slice(i, end)
    value += text.slice(i, q)
    if (text.charCodeAt(q + 1) === 34 && q + 1 < end) {
      value += '"'
      i = q + 2
    } else {
      // Anything between the closing quote and the delimiter is kept.
      return value + text.slice(q + 1, end)
    }
  }
}

/** The fields of the row starting at `start`. */
export function parseRow(text: string, start: number, delimiter: string): string[] {
  const d = delimiter.charCodeAt(0)
  const out: string[] = []
  let i = start
  for (;;) {
    const end = skipField(text, i, d)
    out.push(fieldValue(text, i, end))
    if (text.charCodeAt(end) !== d) return out
    i = end + 1
  }
}

/** Field `col` of the row starting at `start` ("" when the row is shorter). */
export function fieldAt(text: string, start: number, delimiter: string, col: number): string {
  const d = delimiter.charCodeAt(0)
  let i = start
  for (let k = 0; k < col; k++) {
    i = skipField(text, i, d)
    if (text.charCodeAt(i) !== d) return ''
    i++
  }
  return fieldValue(text, i, skipField(text, i, d))
}

/**
 * Rows (header first) as cells, padded to the same length, for a table in a
 * note; null when it doesn't fit NOTE_TABLE. A file that's too wide loses its
 * columns with nothing below the header (`dropped` of them): exports often
 * have hundreds of columns, most of them empty.
 */
export function tableForNote(text: string, delimiter: string): { rows: string[][]; dropped: number } | null {
  const index = indexRows(text, delimiter, NOTE_TABLE.rows + 2)
  if (!index.complete || !index.rows || index.rows - 1 > NOTE_TABLE.rows || index.cols > 5000) return null
  const rows: string[][] = []
  for (let r = 0; r < index.rows; r++) {
    const cells = parseRow(text, index.starts[r], delimiter)
    while (cells.length < index.cols) cells.push('')
    rows.push(cells)
  }
  if (fitsInNote(rows.length - 1, index.cols)) return { rows, dropped: 0 }
  const used = usedColumns(rows)
  if (!used || !fitsInNote(rows.length - 1, used.length)) return null
  return { rows: rows.map((r) => used.map((c) => r[c] ?? '')), dropped: index.cols - used.length }
}

/** Columns with something below the header row; null when there are no data rows or nothing would be dropped. */
export function usedColumns(rows: string[][]): number[] | null {
  const width = Math.max(0, ...rows.map((r) => r.length))
  if (rows.length < 2) return null
  const used: number[] = []
  for (let c = 0; c < width; c++) if (rows.some((r, i) => i > 0 && !!r[c]?.trim())) used.push(c)
  return used.length && used.length < width ? used : null
}

// --------------------------------------------------------------- numbers

const PLAIN_NUMBER = /^[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?$/
const CURRENCY = /^([-+]?)\s*[$€£¥₹]\s*|\s*[$€£¥₹%]$/g

/**
 * A cell as a number, or NaN: "1234.5", "-3", "1e6", "1,234.50", "$12", "12 €",
 * "45%", "(12)" (accounting negative). With `decimalComma` (semicolon files,
 * common in Europe) "1.234,5" and "1 234,5" are 1234.5.
 */
export function toNumber(raw: string, decimalComma = false): number {
  let s = raw.trim()
  if (!s) return NaN
  if (PLAIN_NUMBER.test(s) && !decimalComma) return +s
  let sign = 1
  if (s.charCodeAt(0) === 40 && s.endsWith(')')) {
    sign = -1
    s = s.slice(1, -1).trim()
  }
  s = s.replace(CURRENCY, '$1')
  if (decimalComma) {
    // "1.234,5", "1 234,5", "0,25", "1 234"; a lone "1.5" stays 1.5.
    if (/^[-+]?(?:\d+|\d{1,3}(?:[.\s  ]\d{3})+),\d+$/.test(s) || /^[-+]?\d{1,3}(?:[\s  ]\d{3})+$/.test(s)) {
      s = s.replace(/[.\s  ]/g, '').replace(',', '.')
    }
  } else if (/^[-+]?\d{1,3}(?:,\d{3})+(?:\.\d+)?$/.test(s)) {
    s = s.replace(/,/g, '')
  }
  return PLAIN_NUMBER.test(s) ? sign * +s : NaN
}

/** Columns whose non-empty sample cells are all numbers (shown right-aligned). */
export function numericColumns(sample: string[][], cols: number, decimalComma: boolean): boolean[] {
  const out: boolean[] = []
  for (let c = 0; c < cols; c++) {
    let any = false
    let all = true
    for (const row of sample) {
      const v = row[c]?.trim()
      if (!v) continue
      any = true
      if (Number.isNaN(toNumber(v, decimalComma))) {
        all = false
        break
      }
    }
    out.push(any && all)
  }
  return out
}

// ------------------------------------------------------- sort and filter

const NON_ASCII = /[^\x00-\x7f]/
const NON_ASCII_ALL = /[^\x00-\x7f]/g
const folds = new Map<string, string>()

/**
 * "Café" -> "cafe", like fold() in text.ts, but one character for one, so the
 * folded text keeps the offsets of the original: a character whose folded form
 * isn't a single character (a lone accent, a Korean syllable) stays as it is.
 */
function foldSameLength(s: string): string {
  if (!NON_ASCII.test(s)) return s.toLowerCase()
  return s
    .replace(NON_ASCII_ALL, (ch) => {
      let f = folds.get(ch)
      if (f === undefined) {
        f = ch.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
        if (f.length !== 1) f = ch
        folds.set(ch, f)
      }
      return f
    })
    .toLowerCase()
}

const EMPTY = 0xffffffff
/** Up to this many different values, text is ordered by Intl.Collator; above, by a faster key. */
const COLLATOR_MAX = 50_000
let collator: Intl.Collator | null = null

/**
 * A key that sorts like a numeric, accent- and case-insensitive collator under
 * plain string comparison ("item 9" < "item 10"): folded text, with each run of
 * digits prefixed by its length. About 10x faster than Intl.Collator for
 * hundreds of thousands of different values.
 */
function naturalKey(s: string): string {
  const f = foldSameLength(s)
  if (!/\d/.test(f)) return f
  return f.replace(/\d+/g, (run) => {
    const digits = run.replace(/^0+(?=\d)/, '')
    const n = digits.length
    return (n < 10 ? String.fromCharCode(48 + n) : '9' + String.fromCharCode(48 + n)) + digits
  })
}

interface Ranks {
  /** Per row: equal values get equal ranks, empty cells (and the header row) EMPTY. */
  ranks: Uint32Array
  max: number
  numeric: boolean
}

/**
 * Ranks of one column: numbers if every non-empty cell is a number, else text.
 * Only the different values are sorted; each row then takes its value's rank.
 */
function columnRanks(text: string, index: RowIndex, delimiter: string, col: number): Ranks {
  const n = index.rows
  const values: string[] = new Array(n)
  const ranks = new Uint32Array(n).fill(EMPTY)
  let filled = 0
  for (let r = 1; r < n; r++) {
    const v = fieldAt(text, index.starts[r], delimiter, col).trim()
    values[r] = v
    if (v) filled++
  }
  const ids = new Uint32Array(filled)
  for (let r = 1, k = 0; r < n; r++) if (values[r]) ids[k++] = r

  const decimalComma = delimiter === ';'
  const nums = new Float64Array(filled)
  let numeric = filled > 0
  for (let k = 0; k < filled && numeric; k++) {
    nums[k] = toNumber(values[ids[k]], decimalComma)
    if (Number.isNaN(nums[k])) numeric = false
  }
  if (numeric) {
    // A native sort of the numbers, then each row's rank by binary search.
    const sorted = nums.slice().sort()
    let m = 0
    for (let k = 0; k < filled; k++) if (!m || sorted[k] !== sorted[m - 1]) sorted[m++] = sorted[k]
    for (let k = 0; k < filled; k++) {
      let lo = 0
      let hi = m - 1
      while (lo < hi) {
        const mid = (lo + hi) >>> 1
        if (sorted[mid] < nums[k]) lo = mid + 1
        else hi = mid
      }
      ranks[ids[k]] = lo
    }
    return { ranks, max: m - 1, numeric }
  }

  const slotOf = new Map<string, number>()
  const distinct: string[] = []
  const slots = new Uint32Array(filled)
  for (let k = 0; k < filled; k++) {
    const v = values[ids[k]]
    let s = slotOf.get(v)
    if (s === undefined) {
      s = distinct.length
      slotOf.set(v, s)
      distinct.push(v)
    }
    slots[k] = s
  }
  const order = Array.from(distinct, (_, k) => k)
  let same: (a: number, b: number) => boolean
  if (distinct.length <= COLLATOR_MAX) {
    const c = (collator ??= new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' }))
    order.sort((a, b) => c.compare(distinct[a], distinct[b]))
    same = (a, b) => c.compare(distinct[a], distinct[b]) === 0
  } else {
    const keys = distinct.map(naturalKey)
    order.sort((a, b) => (keys[a] < keys[b] ? -1 : keys[a] > keys[b] ? 1 : 0))
    same = (a, b) => keys[a] === keys[b]
  }
  const rankOf = new Uint32Array(distinct.length)
  let rank = 0
  for (let k = 0; k < order.length; k++) {
    if (k > 0 && !same(order[k - 1], order[k])) rank++
    rankOf[order[k]] = rank
  }
  for (let k = 0; k < filled; k++) ranks[ids[k]] = rankOf[slots[k]]
  return { ranks, max: rank, numeric }
}

/** Data rows (1…rows-1) ordered by rank (counting sort, so ties keep file order); empty cells last. */
function orderByRanks({ ranks, max }: Ranks, desc: boolean): Uint32Array {
  const n = ranks.length
  const buckets = new Uint32Array(max + 3)
  const key = (r: number) => (ranks[r] === EMPTY ? max + 1 : desc ? max - ranks[r] : ranks[r])
  for (let r = 1; r < n; r++) buckets[key(r) + 1]++
  for (let k = 1; k < buckets.length; k++) buckets[k] += buckets[k - 1]
  const out = new Uint32Array(Math.max(0, n - 1))
  for (let r = 1; r < n; r++) out[buckets[key(r)]++] = r
  return out
}

export interface SortBy {
  col: number
  desc: boolean
}

/**
 * Sorting and filtering over a row index. Used directly for small files and
 * inside csv.worker.ts for big ones. Rows are numbered as in the index: 0 is the
 * header row, 1… the data rows.
 */
export class CsvTable {
  private ranks = new Map<number, Ranks>()
  /** The text folded for filtering (same length, so row starts still apply). */
  private folded: string | null = null

  constructor(
    readonly text: string,
    readonly delimiter: string,
    readonly index: RowIndex,
  ) {}

  /** The data rows to show, in order; null means all of them in file order. */
  view(sort: SortBy | null, filter: string): Uint32Array | null {
    const terms = foldSameLength(filter.normalize('NFC')).split(/\s+/).filter(Boolean).slice(0, 16)
    if (!sort && !terms.length) return null
    const matches = terms.length ? this.match(terms) : null
    if (!sort) return matches
    const order = orderByRanks(this.columnRanks(sort.col), sort.desc)
    if (!matches) return order
    const keep = new Uint8Array(this.index.rows)
    for (const r of matches) keep[r] = 1
    return order.filter((r) => keep[r] === 1)
  }

  /** Whether the column sorted as numbers (after a view() sorted by it). */
  numeric(col: number): boolean {
    return this.ranks.get(col)?.numeric ?? false
  }

  private columnRanks(col: number): Ranks {
    let r = this.ranks.get(col)
    if (!r) {
      if (this.ranks.size >= 4) this.ranks.delete(this.ranks.keys().next().value!)
      r = columnRanks(this.text, this.index, this.delimiter, col)
      this.ranks.set(col, r)
    }
    return r
  }

  /** Data rows containing every term (case- and accent-insensitive). */
  private match(terms: string[]): Uint32Array {
    // In pieces, so the copy being built stays small next to the text.
    if (this.folded === null) {
      const parts: string[] = []
      for (let at = 0; at < this.text.length; at += 1 << 20) parts.push(foldSameLength(this.text.slice(at, at + (1 << 20))))
      this.folded = parts.join('')
    }
    const folded = this.folded
    const { starts, rows } = this.index
    const hits = new Uint8Array(rows)
    terms.forEach((term, k) => {
      let r = 1
      let from = starts[1] ?? folded.length
      for (;;) {
        const at = folded.indexOf(term, from)
        if (at < 0) break
        while (starts[r + 1] <= at) r++
        if (hits[r] === k) hits[r] = k + 1
        from = starts[r + 1]
      }
    })
    let count = 0
    for (let r = 1; r < rows; r++) if (hits[r] === terms.length) count++
    const out = new Uint32Array(count)
    for (let r = 1, k = 0; r < rows; r++) if (hits[r] === terms.length) out[k++] = r
    return out
  }
}
