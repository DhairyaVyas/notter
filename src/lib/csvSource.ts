// A CSV file opened in the viewer (CsvViewer.svelte). Small files are indexed,
// sorted and filtered right here; big ones in a worker (csv.worker.ts) so the
// app never freezes: the first rows show at once, the full row count follows a
// moment later. The text stays here too, and only rows on screen are parsed.

import { CsvTable, SYNC_BYTES, decode, detectDelimiter, indexRows, looksBinary, parseRow, type RowIndex, type SortBy } from './csv'
import type { FromWorker, ToWorker } from './csv.worker'

/** Rows indexed right away for a big file, so the first screens don't wait for the worker. */
const FIRST_ROWS = 2000
const RETRY = 'retry here'

export class CsvSource {
  readonly text: string
  readonly delimiter: string
  /** Rows known so far, the header row included. */
  rows: number
  cols: number
  /** False until every row is counted (big files: shortly after opening). */
  complete: boolean
  private index: RowIndex
  private table: CsvTable | null = null
  private worker: Worker | null = null
  private ready: Promise<void>
  private seq = 0
  private pending = new Map<number, { resolve: (rows: Uint32Array | null) => void; reject: (e: Error) => void }>()
  private cache = new Map<number, string[]>()
  private closed = false

  /** Throws a plain-English error for files that aren't text. `onIndexed`: the full row count arrived. */
  constructor(bytes: Uint8Array, name: string, onIndexed: () => void) {
    const { text } = decode(bytes)
    if (!/\S/.test(text)) throw new Error('This file is empty.')
    if (looksBinary(text)) throw new Error("This doesn't look like a CSV file.")
    this.text = text
    this.delimiter = detectDelimiter(text, name)
    const big = bytes.length > SYNC_BYTES
    this.index = indexRows(text, this.delimiter, big ? FIRST_ROWS : Infinity)
    this.rows = this.index.rows
    this.cols = this.index.cols
    this.complete = this.index.complete
    if (this.complete) {
      this.table = new CsvTable(text, this.delimiter, this.index)
      this.ready = Promise.resolve()
      return
    }
    this.ready = new Promise<void>((resolve) => {
      const done = (index: RowIndex) => {
        this.index = index
        this.rows = index.rows
        this.cols = Math.max(this.cols, index.cols)
        this.complete = true
        resolve()
        onIndexed()
      }
      // Without a worker (it failed to load): do it here, slower but correct.
      const fallback = () => {
        this.worker?.terminate()
        this.worker = null
        if (!this.table) {
          const index = this.complete ? this.index : indexRows(text, this.delimiter)
          this.table = new CsvTable(text, this.delimiter, index)
          if (!this.complete) done(index)
        }
        for (const [seq, p] of this.pending) {
          this.pending.delete(seq)
          p.reject(new Error(RETRY))
        }
      }
      const start = () => {
        if (this.closed) return
        try {
          const worker = new Worker(new URL('./csv.worker.ts', import.meta.url), { type: 'module' })
          this.worker = worker
          worker.onerror = (e) => {
            e.preventDefault()
            fallback()
          }
          worker.onmessage = (e: MessageEvent<FromWorker>) => {
            const msg = e.data
            if (msg.type === 'index') {
              done({ starts: msg.starts, rows: msg.rows, cols: msg.cols, complete: true })
            } else if (msg.type === 'view') {
              this.pending.get(msg.seq)?.resolve(msg.rows)
              this.pending.delete(msg.seq)
            } else if (msg.seq !== null) {
              this.pending.get(msg.seq)?.reject(new Error(msg.message))
              this.pending.delete(msg.seq)
            } else {
              fallback()
            }
          }
          // Copying the text to the worker takes a moment: after the first rows are on screen.
          worker.postMessage({ type: 'open', text, delimiter: this.delimiter } satisfies ToWorker)
        } catch {
          fallback()
        }
      }
      requestAnimationFrame(() => setTimeout(start))
    })
  }

  /** The cells of row `r` (0 is the header row). */
  row(r: number): string[] {
    let cells = this.cache.get(r)
    if (!cells) {
      cells = r < this.rows ? parseRow(this.text, this.index.starts[r], this.delimiter) : []
      if (this.cache.size >= 4000) {
        const keys = this.cache.keys()
        for (let k = 0; k < 1000; k++) this.cache.delete(keys.next().value!)
      }
      this.cache.set(r, cells)
    }
    return cells
  }

  /** The data rows to show, in order; null means all of them in file order. */
  async view(sort: SortBy | null, filter: string): Promise<Uint32Array | null> {
    if (!sort && !filter.trim()) return null
    await this.ready
    if (!this.table) {
      try {
        return await this.ask(sort, filter)
      } catch (e) {
        // RETRY: the worker failed meanwhile and the table here took over.
        if (!(e instanceof Error) || e.message !== RETRY) throw e
      }
    }
    return this.table!.view(sort, filter)
  }

  private ask(sort: SortBy | null, filter: string): Promise<Uint32Array | null> {
    const seq = ++this.seq
    return new Promise((resolve, reject) => {
      this.pending.set(seq, { resolve, reject })
      this.worker!.postMessage({ type: 'view', seq, sort, filter } satisfies ToWorker)
    })
  }

  close(): void {
    this.closed = true
    this.worker?.terminate()
    this.worker = null
    this.pending.clear()
    this.cache.clear()
  }
}
