// Typed wrappers around the Rust commands. All calls into Rust go through here.
// In a plain browser (no Tauri), an in-memory mock backend is used instead so
// the UI can be developed and tested quickly.

import type { InvokeArgs, InvokeOptions } from '@tauri-apps/api/core'

export interface AppInfo {
  name: string
  version: string
  platform: string
  canChooseFolder: boolean
}

export interface SyncSettings {
  provider: 'none' | 's3' | 'webdav'
  s3Endpoint: string
  s3Bucket: string
  s3Region: string
  s3AccessKey: string
  s3Prefix: string
  webdavUrl: string
  webdavUsername: string
  encryption: boolean
}

export interface Settings {
  notesFolder: string | null
  accent: string
  theme: 'system' | 'light' | 'dark'
  mathEnabled: boolean
  currencyEnabled: boolean
  deviceName: string
  sidebarCollapsed: boolean
  listCollapsed: boolean
  sync: SyncSettings
  sortBy: 'updated' | 'created' | 'title'
  sortReverse: boolean
  groupByDate: boolean
  folderColors: Record<string, string>
  selectAll: 'progressive' | 'all'
  outlineVisible: boolean
  outlineSide: 'left' | 'right'
  dateFormat: string
  timeFormat: string
  weekStartsOn: 0 | 1
  snippets: Snippet[]
  aiAllowEdits: boolean
  showNotePath: boolean
  listFolderLabels: 'auto' | 'always' | 'never'
}

export interface Snippet {
  trigger: string
  text: string
}

export interface ScanProgress {
  done: number
  total: number
  finished: boolean
}

export interface NoteMeta {
  id: string
  path: string
  folder: string
  title: string
  preview: string
  created: number
  updated: number
  pinned: boolean
  deleted: number | null
  math: boolean | null
}

export interface NoteDoc extends NoteMeta {
  body: string
  dir: string
}

export interface Snapshot {
  notes: NoteMeta[]
  folders: string[]
}

export interface Bootstrap {
  info: AppInfo
  settings: Settings
  defaultFolder: string
  library: Snapshot | null
}

export interface SearchHit {
  id: string
  titleMatch: boolean
  snippet: string | null
}

export interface Changes {
  changed: string[]
  removed: string[]
  foldersChanged: boolean
}

export const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

type Invoke = <T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions) => Promise<T>

let invokeImpl: Promise<Invoke> | null = null

function getInvoke(): Promise<Invoke> {
  if (!invokeImpl) {
    invokeImpl = isTauri
      ? import('@tauri-apps/api/core').then((m) => m.invoke as Invoke)
      : import('./mock').then((m) => m.mockInvoke as Invoke)
  }
  return invokeImpl
}

export async function call<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const invoke = await getInvoke()
  return invoke<T>(cmd, args, options)
}

/** Subscribes to an event from Rust. Returns an unsubscribe function. */
export async function listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  if (!isTauri) {
    const m = await import('./mock')
    return m.mockListen(event, handler as (p: unknown) => void)
  }
  const { listen } = await import('@tauri-apps/api/event')
  return listen<T>(event, (e) => handler(e.payload))
}

/** URL for showing a local file (images in notes). */
export async function fileUrl(path: string): Promise<string> {
  if (!isTauri) return path
  const { convertFileSrc } = await import('@tauri-apps/api/core')
  return convertFileSrc(path)
}

export const api = {
  bootstrap: () => call<Bootstrap>('bootstrap'),
  frontendReady: () => call<number>('frontend_ready'),
  setNotesFolder: (path: string) => call<Snapshot>('set_notes_folder', { path }),
  updateSettings: (patch: Partial<Settings> | Record<string, unknown>) =>
    call<Settings>('update_settings', { patch }),
  listNotes: () => call<Snapshot>('list_notes'),
  readNote: (id: string) => call<NoteDoc>('read_note', { id }),
  saveNote: (id: string, body: string) => call<NoteMeta>('save_note', { id, body }),
  createNote: (folder: string, body?: string) => call<NoteMeta>('create_note', { folder, body }),
  duplicateNote: (id: string) => call<NoteMeta>('duplicate_note', { id }),
  scanProgress: () => call<ScanProgress>('scan_progress'),
  setPinned: (id: string, pinned: boolean) => call<NoteMeta>('set_pinned', { id, pinned }),
  setNoteMath: (id: string, math: boolean | null) => call<NoteMeta>('set_note_math', { id, math }),
  moveNote: (id: string, folder: string) => call<NoteMeta>('move_note', { id, folder }),
  trashNote: (id: string) => call<NoteMeta>('trash_note', { id }),
  restoreNote: (id: string) => call<NoteMeta>('restore_note', { id }),
  purgeNote: (id: string) => call<void>('purge_note', { id }),
  emptyTrash: () => call<string[]>('empty_trash'),
  createFolder: (parent: string, name: string) => call<Snapshot>('create_folder', { parent, name }),
  renameFolder: (path: string, name: string) => call<Snapshot>('rename_folder', { path, name }),
  moveFolder: (path: string, parent: string) => call<Snapshot>('move_folder', { path, parent }),
  deleteFolder: (path: string) => call<Snapshot>('delete_folder', { path }),
  search: (query: string) => call<SearchHit[]>('search', { query }),
  saveAttachment: (noteId: string, bytes: Uint8Array, ext: string) =>
    call<string>('save_attachment', bytes, { headers: { 'x-note-id': noteId, 'x-ext': ext } }),
  showNotesFolder: (id?: string) => call<void>('show_notes_folder', { id }),
}

/** Lets the user pick a folder (desktop). Returns null if cancelled. */
export async function pickFolder(defaultPath?: string): Promise<string | null> {
  if (!isTauri) return window.prompt('Folder path', defaultPath ?? '') || null
  const { open } = await import('@tauri-apps/plugin-dialog')
  const r = await open({ directory: true, multiple: false, defaultPath })
  return typeof r === 'string' ? r : null
}

export async function openExternal(url: string): Promise<void> {
  if (!isTauri) {
    window.open(url, '_blank', 'noopener')
    return
  }
  const { openUrl } = await import('@tauri-apps/plugin-opener')
  await openUrl(url)
}
