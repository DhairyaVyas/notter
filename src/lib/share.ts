// Sharing one note: copy it, save it as a file, print it, or (Android) send it
// to another app through the share sheet.

import { htmlMarked } from './editor/markdown/imagesize'
import { api, call, isTauri } from './api'
import { store, type MenuItem } from './store.svelte'
import { markdownToPlain } from './text'
import { safeDecodeURI, sanitizeHtml } from './safehtml'

/** `exact`: the Markdown exactly as it is in the note's file (else as the editor writes it). */
async function contentOf(id: string, exact = false): Promise<{ title: string; body: string }> {
  const meta = store.notes.get(id)
  if (store.selectedId === id && store.activeEditor) {
    await store.flushEditor?.()
    // A locked note's file is scrambled: the editor has the text.
    if (!exact || meta?.locked) return { title: meta?.title || 'Note', body: store.activeEditor.getMarkdown() }
  } else if (meta?.locked) throw new Error('Open and unlock the note first.')
  const doc = await api.readNote(id)
  return { title: doc.title || 'Note', body: doc.body }
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text)
  } catch {
    // Older WebViews: fall back to a hidden text area.
    const ta = document.createElement('textarea')
    ta.value = text
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    document.body.appendChild(ta)
    ta.select()
    document.execCommand('copy')
    ta.remove()
  }
}

function escapeHtml(s: string): string {
  return s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!)
}

/** A picture address that's fine in a saved web page: on the web, inside the page, or next to it. */
function exportImage(src: string): string {
  src = src.trim()
  if (/^(https?:|data:image\/)/i.test(src)) return src
  // No other schemes, and no "\\server\share" or "//server/share" paths (opening
  // the page would send the Windows login to that server).
  const plain = safeDecodeURI(src)
  return /^[a-z][a-z0-9+.-]*:/i.test(src) || /^[\\/]{2}/.test(plain) || /[\\:]/.test(plain) ? '' : src
}

export function noteHtml(title: string, body: string): string {
  const raw = htmlMarked.parse(body, { gfm: true, async: false }) as string
  // Only formatting, pictures and web links: whoever opens the page runs nothing from the note.
  const html = sanitizeHtml(raw, { image: exportImage, links: true })
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src * data:; style-src 'unsafe-inline'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escapeHtml(title)}</title>
<style>
  body { font: 16px/1.6 system-ui, -apple-system, "Segoe UI", sans-serif; max-width: 720px; margin: 40px auto; padding: 0 20px; color: #1d1d1f; }
  h1, h2, h3 { line-height: 1.25; }
  table { border-collapse: collapse; } td, th { border: 1px solid #ccc; padding: 6px 10px; }
  pre, code { font-family: ui-monospace, Consolas, monospace; background: #f4f4f4; border-radius: 6px; }
  pre { padding: 12px; overflow: auto; } code { padding: 1px 4px; }
  blockquote { margin-left: 0; padding-left: 14px; border-left: 3px solid #ccc; color: #555; }
  ul:has(> li > input[type=checkbox]) { list-style: none; padding-left: 4px; }
  img { max-width: 100%; }
</style>
</head>
<body>
${html}
</body>
</html>
`
}

export async function copyNote(id: string, as: 'text' | 'markdown'): Promise<void> {
  try {
    const { body } = await contentOf(id, as === 'markdown')
    await copyText(as === 'text' ? markdownToPlain(body) : body)
    store.notify(as === 'text' ? 'Copied as text' : 'Copied as Markdown')
  } catch (e) {
    store.showError(e)
  }
}

/** The open note's selected text as Markdown (as it's written in the note), or null if nothing is selected. */
export function selectedMarkdown(id: string): string | null {
  return store.selectedId === id ? (store.activeEditor?.selectionMarkdown() ?? null) || null : null
}

/** Ctrl/Cmd+Shift+C: the selected text as Markdown, or the whole note when nothing is selected. */
export async function copyAsMarkdown(id: string): Promise<void> {
  const part = selectedMarkdown(id)
  if (!part) return copyNote(id, 'markdown')
  try {
    await copyText(part)
    store.notify('Copied selection as Markdown')
  } catch (e) {
    store.showError(e)
  }
}

export async function exportNote(id: string, ext: 'md' | 'txt' | 'html'): Promise<void> {
  try {
    const { title, body } = await contentOf(id, ext === 'md')
    const contents = ext === 'md' ? body : ext === 'txt' ? markdownToPlain(body) : noteHtml(title, body)
    if (!isTauri) {
      const a = document.createElement('a')
      a.href = URL.createObjectURL(new Blob([contents], { type: 'text/plain' }))
      a.download = `${title}.${ext}`
      a.click()
      return
    }
    const done = await call<boolean>('export_note', { name: title, ext, contents })
    if (done && store.info?.platform !== 'android') store.notify('Saved')
  } catch (e) {
    store.showError(e)
  }
}

let appTitle: string | null = null

/** Prints the open note (the print dialog also offers "Save as PDF"). */
export async function printNote(id: string): Promise<void> {
  try {
    if (store.selectedId !== id) await store.selectNote(id)
    await store.flushEditor?.()
    // Left over from printing a folder (backup.ts) if the webview never said it was done.
    document.documentElement.classList.remove('printing-folder')
    // The page title is the print header and the PDF's suggested file name.
    appTitle ??= document.title
    const restore = () => {
      document.title = appTitle ?? document.title
      window.removeEventListener('afterprint', restore)
    }
    // Android's print dialog lays the page out again for each preview (with an
    // "afterprint" each time): there the page is restored when print_page
    // returns, which is once Android is done with it.
    const android = store.info?.platform === 'android'
    if (!android) window.addEventListener('afterprint', restore)
    const title = store.notes.get(id)?.title.trim() || 'Note'
    document.title = title
    // Give the editor a moment to show the note.
    await new Promise((r) => setTimeout(r, 150))
    const margins = android ? androidPageMargins() : null
    try {
      if (isTauri) await call('print_page', { title })
      else window.print()
    } finally {
      margins?.remove()
      if (android) restore()
    }
  } catch (e) {
    store.showError(e)
  }
}

/**
 * Android prints with no page margins of its own (the system dialog has no
 * setting for them): the page sets them while it's printed. Remove the
 * returned style when done. Computers keep their print dialog's margins.
 */
export function androidPageMargins(): HTMLStyleElement {
  const style = document.createElement('style')
  style.textContent = '@page { margin: 12mm; }'
  document.head.append(style)
  return style
}

/** Computers print with the system's dialog, Android with its own (printers and "Save as PDF"). */
export const canPrint = (): boolean => true

/** The "Share" submenu for a note. */
export function shareMenu(id: string, x: number, y: number): void {
  const android = store.info?.platform === 'android'
  const items: MenuItem[] = [
    { label: 'Copy as Text', icon: 'clipboard', action: () => void copyNote(id, 'text') },
    { label: 'Copy as Markdown', icon: 'copy', action: () => void copyNote(id, 'markdown') },
    { label: android ? 'Send as Text File…' : 'Save as Text File…', icon: 'download', action: () => void exportNote(id, 'txt') },
    { label: android ? 'Send as Markdown File…' : 'Save as Markdown File…', icon: 'download', action: () => void exportNote(id, 'md') },
    { label: android ? 'Send as Web Page…' : 'Save as Web Page…', icon: 'download', action: () => void exportNote(id, 'html') },
    ...(canPrint() ? [{ label: 'Print or Save as PDF…', icon: 'print', action: () => void printNote(id) }] : []),
  ]
  store.menu = { x, y, items }
}
