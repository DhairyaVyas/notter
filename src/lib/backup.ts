// "Back Up All Notes…", "Export Folder as Zip…" and "Print Folder or Save as
// PDF…". The zip is written by Rust (streamed, with progress events); on a
// computer it goes where the save dialog says, on Android to the share sheet.

import { htmlMarked } from './editor/markdown/imagesize'
import { api, call, isTauri, listen, type NoteMeta, type ZipProgress, type ZipSummary } from './api'
import { formatDate } from './editor'
import { androidPageMargins, canPrint } from './share'
import { imageUrl, rootPartsOf, sanitizeHtml } from './safehtml'
import { folderName, store } from './store.svelte'

/** "24.1 MB", "830 KB". */
export function fileSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`
  if (bytes < 1_000_000) return `${Math.round(bytes / 1000)} KB`
  if (bytes < 1_000_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`
  return `${(bytes / 1_000_000_000).toFixed(2)} GB`
}

/** File name (without ".zip") for a backup, e.g. "Notter backup 2026-11-29". */
export function backupName(appName: string, date = new Date()): string {
  return `${appName || 'Notter'} backup ${formatDate(date, 'YYYY-MM-DD')}`
}

const plural = (n: number, word: string) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`

let busy = false

async function makeZip(name: string, folder: string | undefined, verb: string, done: (r: ZipSummary) => string): Promise<void> {
  if (busy) return store.notify('Still making the last zip file…')
  // On a computer the app asks where to save the zip (its own save dialog:
  // this page never names a path); on Android it goes to the share sheet.
  const share = !isTauri || store.info?.platform === 'android'
  busy = true
  let unlisten: (() => void) | undefined
  try {
    await store.flushEditor?.()
    if (share) store.notify(`${verb}…`)
    let started = share
    unlisten = await listen<ZipProgress>('backup-progress', (p) => {
      // The first progress comes once a place was chosen.
      if (!started) store.notify(`${verb}…`)
      started = true
      if (p.total >= 20 && p.done < p.total) store.notify(`${verb}… ${Math.floor((100 * p.done) / p.total)}%`)
    })
    const r = share ? await api.exportZipShare(name, folder) : await api.exportZip(name, folder)
    if (!r) return // cancelled in the save dialog
    store.notify(done(r))
  } catch (e) {
    store.showError(e)
  } finally {
    unlisten?.()
    busy = false
  }
}

/** "Back Up All Notes…": one .zip with every note, folder and attachment. */
export function backUpAllNotes(): Promise<void> {
  return makeZip(backupName(store.info?.name ?? 'Notter'), undefined, 'Backing up', (r) =>
    store.info?.platform === 'android'
      ? `Backup ready: ${plural(r.notes, 'note')} (${fileSize(r.bytes)})`
      : `Backed up ${plural(r.notes, 'note')} (${fileSize(r.bytes)})`,
  )
}

/** Folder right-click → "Export Folder as Zip…": the folder, its subfolders and the attachments its notes use. */
export function exportFolderZip(path: string): Promise<void> {
  const name = folderName(path)
  return makeZip(`${name} ${formatDate(new Date(), 'YYYY-MM-DD')}`, path, `Exporting “${name}”`, (r) =>
    `Exported “${name}”: ${plural(r.notes, 'note')} (${fileSize(r.bytes)})`,
  )
}

// ---- printing a folder ------------------------------------------------------------

/** The folder's notes, then each subfolder's, in the note list's order. */
export function notesToPrint(notes: Iterable<NoteMeta>, path: string, sortBy = 'updated', reverse = false): NoteMeta[] {
  const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })
  const sign = reverse ? -1 : 1
  const byList = (a: NoteMeta, b: NoteMeta) =>
    sortBy === 'title'
      ? sign * collator.compare(a.title || 'New Note', b.title || 'New Note')
      : sortBy === 'created'
        ? sign * (b.created - a.created)
        : sign * (b.updated - a.updated)
  return [...notes]
    .filter((m) => m.deleted == null && (m.folder === path || m.folder.startsWith(path + '/')))
    .sort(
      (a, b) =>
        Number(a.folder !== path) - Number(b.folder !== path) ||
        collator.compare(a.folder, b.folder) ||
        Number(b.pinned) - Number(a.pinned) ||
        byList(a, b),
    )
}

/** The note's text without its title line (the title is printed separately). */
export function withoutTitle(body: string): string {
  const lines = body.split('\n')
  const i = lines.findIndex((l) => l.trim() && l.trim() !== '&nbsp;')
  return i < 0 ? '' : lines.slice(i + 1).join('\n')
}

/** `[[Title|shown]]` -> `shown`, `[[Title]]` -> `Title` (links print as their text). */
const showLinks = (md: string) =>
  md.replace(/\[\[([^[\]\n|]+)(?:\|([^[\]\n]*))?\]\]/g, (_m, t: string, a?: string) => (a?.trim() || t).trim())

const escapeHtml = (s: string) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!)

let toFileUrl: ((path: string) => string) | null = null

/** A note's Markdown as HTML for printing: images shown from the notes folder, nothing that runs. */
async function noteSection(m: NoteMeta, showFolder: boolean): Promise<HTMLElement> {
  const section = document.createElement('section')
  section.className = 'print-note'
  const head = showFolder ? `<div class="print-path">${escapeHtml(m.folder.split('/').join(' › '))}</div>` : ''
  section.innerHTML = `${head}<h1 class="print-title">${escapeHtml(m.title || 'New Note')}</h1>`
  const body = document.createElement('div')
  section.append(body)
  if (m.locked) {
    body.innerHTML = '<p class="print-locked">🔒 Locked note. Open and unlock it to print it on its own.</p>'
    return section
  }
  const doc = await api.readNote(m.id)
  if (isTauri) toFileUrl ??= (await import('@tauri-apps/api/core')).convertFileSrc
  const html = htmlMarked.parse(showLinks(withoutTitle(doc.body)), { gfm: true, async: false }) as string
  const rootParts = rootPartsOf(doc.dir, doc.path)
  // Cleaned before it's put in the page, so nothing in the note loads or runs (see safehtml.ts).
  body.innerHTML = sanitizeHtml(html, { image: (src) => imageUrl(src, doc.dir, rootParts, toFileUrl), links: true })
  return section
}

const PRINT_CSS = `
.notter-print-folder { display: none; }
@media print {
  html.printing-folder #app { display: none !important; }
  html.printing-folder .notter-print-folder { display: block; color: #000; background: #fff; font: 12pt/1.55 system-ui, -apple-system, 'Segoe UI', sans-serif; }
  .notter-print-folder .print-note + .print-note { break-before: page; }
  .notter-print-folder .print-path { color: #666; font-size: 9pt; margin-bottom: 2pt; }
  .notter-print-folder .print-title { font-size: 20pt; line-height: 1.25; margin: 0 0 10pt; }
  .notter-print-folder h1, .notter-print-folder h2, .notter-print-folder h3 { line-height: 1.25; break-after: avoid; }
  .notter-print-folder table { border-collapse: collapse; margin: 8pt 0; }
  .notter-print-folder td, .notter-print-folder th { border: 1px solid #bbb; padding: 3pt 7pt; text-align: left; vertical-align: top; }
  .notter-print-folder th { background: #f2f2f2; }
  .notter-print-folder pre, .notter-print-folder code { font-family: ui-monospace, Consolas, monospace; background: #f4f4f4; border-radius: 4px; }
  .notter-print-folder pre { padding: 8pt; white-space: pre-wrap; }
  .notter-print-folder code { padding: 0 3pt; }
  .notter-print-folder pre code { padding: 0; }
  .notter-print-folder blockquote { margin: 0 0 0 2pt; padding-left: 10pt; border-left: 3px solid #ccc; color: #444; }
  .notter-print-folder ul:has(> li > input[type=checkbox]) { list-style: none; padding-left: 4pt; }
  .notter-print-folder img { max-width: 100%; }
  .notter-print-folder .print-locked { color: #666; }
}
`

/** Folder right-click → "Print Folder or Save as PDF…": all its notes on one printout, each on a new page. */
export async function printFolder(path: string): Promise<void> {
  if (!canPrint()) return
  const s = store.settings
  const list = notesToPrint(store.notes.values(), path, s?.sortBy, s?.sortReverse)
  if (!list.length) return store.notify('There are no notes in this folder to print.')
  try {
    await store.flushEditor?.()
    if (list.length > 20) store.notify(`Getting ${list.length} notes ready to print…`)
    document.querySelector('.notter-print-folder')?.remove()
    if (!document.getElementById('notter-print-folder-css')) {
      const style = document.createElement('style')
      style.id = 'notter-print-folder-css'
      style.textContent = PRINT_CSS
      document.head.append(style)
    }
    const box = document.createElement('div')
    box.className = 'notter-print-folder'
    for (const m of list) box.append(await noteSection(m, m.folder !== path))
    document.body.append(box)
    // Pictures must be loaded before the page is printed.
    await Promise.race([
      Promise.all([...box.querySelectorAll('img')].map((img) => img.decode().catch(() => {}))),
      new Promise((r) => setTimeout(r, 4000)),
    ])
    const title = document.title
    const done = () => {
      document.title = title
      document.documentElement.classList.remove('printing-folder')
      box.remove()
      window.removeEventListener('afterprint', done)
    }
    // Android lays the page out again for each preview in its print dialog
    // (an "afterprint" each time): the folder stays ready to print until
    // print_page returns, once Android is done with it.
    const android = store.info?.platform === 'android'
    if (!android) window.addEventListener('afterprint', done)
    const name = folderName(path)
    document.title = name
    document.documentElement.classList.add('printing-folder')
    const margins = android ? androidPageMargins() : null
    try {
      if (isTauri) await call('print_page', { title: name })
      else window.print()
    } finally {
      margins?.remove()
      if (android) done()
    }
  } catch (e) {
    document.documentElement.classList.remove('printing-folder')
    store.showError(e)
  }
}
