// Off-the-UI-thread half of the CSV viewer (see csvSource.ts): counts the rows
// of a big file once, then sorts and filters it on request.

import { CsvTable, indexRows, type SortBy } from './csv'

export type ToWorker =
  | { type: 'open'; text: string; delimiter: string }
  | { type: 'view'; seq: number; sort: SortBy | null; filter: string }

export type FromWorker =
  | { type: 'index'; starts: Uint32Array; rows: number; cols: number }
  | { type: 'view'; seq: number; rows: Uint32Array | null }
  | { type: 'error'; seq: number | null; message: string }

let table: CsvTable | null = null

const post = (msg: FromWorker, transfer: Transferable[] = []) => (self as unknown as Worker).postMessage(msg, transfer)

self.onmessage = (e: MessageEvent<ToWorker>) => {
  const msg = e.data
  try {
    if (msg.type === 'open') {
      const index = indexRows(msg.text, msg.delimiter)
      table = new CsvTable(msg.text, msg.delimiter, index)
      // A copy goes to the UI thread; this one stays for sorting and filtering.
      const starts = index.starts.slice()
      post({ type: 'index', starts, rows: index.rows, cols: index.cols }, [starts.buffer])
    } else if (msg.type === 'view') {
      if (!table) throw new Error('No file open')
      const rows = table.view(msg.sort, msg.filter)
      post({ type: 'view', seq: msg.seq, rows }, rows ? [rows.buffer] : [])
    }
  } catch (err) {
    post({ type: 'error', seq: msg.type === 'view' ? msg.seq : null, message: err instanceof Error ? err.message : String(err) })
  }
}
