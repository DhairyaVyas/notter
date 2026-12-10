// Typed wrappers around the Rust commands. All calls into Rust go through here.
// In a plain browser (no Tauri), an in-memory mock backend is used instead so
// the UI can be developed and tested quickly.

import type { InvokeArgs, InvokeOptions } from '@tauri-apps/api/core'
import { toBase64 } from './locked'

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
  /** Widths of the Folders and Notes columns in pixels (dragged by their edges). */
  sidebarWidth: number
  listWidth: number
  sync: SyncSettings
  sortBy: 'updated' | 'created' | 'title'
  sortReverse: boolean
  groupByDate: boolean
  selectAll: 'progressive' | 'all'
  /** A web address pasted on its own becomes a link showing the page's title. */
  linkTitles: boolean
  /** Dates written in words or numbers can be turned into reminders, countdowns or "days since". */
  smartDates: boolean
  outlineVisible: boolean
  /** Formatting bar: list types and inserting grouped behind one button each ('simple'), or every button. */
  toolbar: 'simple' | 'full'
  outlineSide: 'left' | 'right'
  dateFormat: string
  timeFormat: string
  weekStartsOn: 0 | 1
  snippets: Snippet[]
  /** Searches kept in the sidebar (the ☆ in the search box). */
  savedSearches: string[]
  /** A zip of every note once a day in a chosen folder. */
  autoBackup: boolean
  aiAllowEdits: boolean
  showNotePath: boolean
  listFolderLabels: 'auto' | 'always' | 'never'
  noteFontSize: number
  /** One of NOTE_FONTS (lib/fonts.ts): 'system', 'inter', 'legible', 'rounded', 'serif', 'lora', 'handwriting', 'mono'. */
  noteFont: string
  noteWidth: 'narrow' | 'normal' | 'wide' | 'full'
  zoom: number
  favoriteFolders: string[]
  /** Quick Note (desktop): system-wide shortcut, e.g. "CmdOrCtrl+Alt+N". */
  captureShortcut: string
  captureEnabled: boolean
  /** Folder for quick notes and text shared from other apps ("" = top level). */
  captureFolder: string
  /** Desktop: closing the window only hides it; Notter stays in the tray (menu bar on a Mac). */
  keepRunning: boolean
  /** Desktop: start Notter hidden in the tray at sign-in (only with keepRunning). */
  openAtLogin: boolean
  /** Today's Note: its folder (made when needed), title pattern and template (note id, "" = none). */
  dailyFolder: string
  dailyTitleFormat: string
  dailyTemplate: string
  /** Notes in this folder (and its subfolders) are templates. */
  templatesFolder: string
  /** Folder path -> template (note id) that New Note in that folder starts from. */
  folderTemplates: Record<string, string>
  /** Reminders (⏰ in a note) pop up as system notifications. */
  reminderNotifications: boolean
  /** Countdowns (⏳) pop up when they reach zero (with reminder notifications on). */
  countdownNotifications: boolean
}

/** A finished zip file (backup or folder export). */
export interface ZipSummary {
  notes: number
  files: number
  /** Size of the zip file. */
  bytes: number
}

/** Payload of the `backup-progress` event while a zip is written: files done of total. */
export interface ZipProgress {
  done: number
  total: number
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
  /** Password-locked: `preview` is empty, only the title is searchable.
   *  Open it with `api.readLockedNote`, save with `api.saveLockedNote`
   *  (`api.saveNote` refuses locked notes). */
  locked: boolean
  /** Content markers for has: filters (1 checklist, 2 unticked item, 4 image, 8 web link, 16 attachment,
   *  32 a reminder not ticked off). */
  flags: number
}

export interface NoteDoc extends NoteMeta {
  body: string
  dir: string
  /** Locked notes: something to show when it opens (its encrypted part was made for another note). */
  warning?: string
}

export interface Snapshot {
  notes: NoteMeta[]
  folders: string[]
  /** Folder path -> icon colour (#rrggbb). Kept with the notes and synced. */
  folderColors: Record<string, string>
  /** Folders whose notes All Notes leaves out (with their subfolders). Synced. */
  hiddenFolders?: string[]
}

/** The notes folder just opened (`setNotesFolder`). */
export interface FolderOpened extends Snapshot {
  notesFolder: string
  /** It was open earlier in this session: its pictures show again after Notter restarts. */
  picturesAfterRestart: boolean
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
  /** Found by smart search (similar meaning), not by matching words. */
  meaning?: boolean
}

export interface SmartStatus {
  installed: boolean
  ready: boolean
  busy: 'downloading' | 'indexing' | null
  indexed: number
  done: number
  total: number
  downloadSize: number
  error: string | null
}

/** An optional add-on that draws something in notes: Formulas (KaTeX) or Diagrams (Mermaid). */
export interface AddonStatus {
  id: 'katex' | 'mermaid'
  /** "Formulas" / "Diagrams". */
  name: string
  version: string
  license: string
  /** Download size in bytes. */
  size: number
  installed: boolean
  /** Downloading now; `done` bytes so far. */
  busy: boolean
  done: number
  error: string | null
}

/** Sent while an add-on downloads, and after it's installed or removed. */
export const ADDONS_EVENT = 'addons-status'

export interface Changes {
  changed: string[]
  removed: string[]
  foldersChanged: boolean
}

/** Locked notes: one password for all of them. Also the payload of the
 *  `lock-status` event (sent whenever the session locks or unlocks, including
 *  the automatic relock after 15 minutes without locked-note activity). */
export interface LockStatus {
  /** A password exists (set on this device, or locked notes synced from another one). */
  hasPassword: boolean
  /** Locked notes open without asking for the password. */
  unlocked: boolean
  hint: string | null
  /** Unlocked with a password shorter than 8 characters (set before that rule): suggest changing it. */
  shortPassword?: boolean
  /** Unlocked, but some locked notes use a different (maybe newer) password: they stay closed until it is entered. */
  otherPassword?: boolean
}

export interface Reencrypted {
  reencrypted: number
  /** Ids of locked notes that use yet another password (left as they were). */
  skipped: string[]
}

/** A tag (display form, without "#") and the number of notes using it.
 *  Nested tags also count for their parents: `#work/meetings` counts under
 *  "work/meetings" and "work" (once per note). */
export interface TagCount {
  tag: string
  count: number
}

/** A note linking to another one. */
export interface Backlink {
  id: string
  title: string
  folder: string
  /** The line with the link, as plain text (links shown as their text). */
  snippet: string
}

/** A [[link]] in a note: the title as written, and the note it opens (null: no such note yet). */
export interface OutgoingLink {
  target: string
  id: string | null
}

export const LOCK_STATUS_EVENT = 'lock-status'

/** Why a version was saved:
 *  - `edit`: your text while editing in Notter (one version per 10 minutes of
 *    editing, updated as you type, so the newest is usually the current text),
 *    or the text from just before you started editing;
 *  - `ai`: the same for edits by an AI app (the notter-mcp add-on);
 *  - `external`: the text another program wrote, as Notter found it;
 *  - `sync` / `restore` / `delete`: the text from just before sync changed the
 *    note / an older version was restored / the note was deleted permanently. */
export type VersionReason = 'edit' | 'ai' | 'external' | 'sync' | 'restore' | 'delete'

/** One saved version of a note (newest first in `api.listVersions`). */
export interface NoteVersion {
  /** When it was saved (ms). Identifies the version within its note. */
  ts: number
  /** Bytes of the whole file. */
  size: number
  reason: VersionReason
  /** The note's title in that version (the visible title for locked notes). */
  title: string
  /** Encrypted: show it with `api.readLockedVersion`. */
  locked: boolean
  /** Same text as the note has now (the list can skip or label it). */
  current: boolean
}

export interface VersionDoc {
  ts: number
  reason: VersionReason
  title: string
  /** Markdown without front matter, image links fixed for where the note is
   *  now. For a locked version from `api.readVersion`: the encrypted text. */
  body: string
  locked: boolean
  /** Folder to resolve relative image links against (like `NoteDoc.dir`). */
  dir: string
}

/** A note deleted permanently (or deleted outside the app) whose versions are
 *  still kept (90 days after the deletion). `api.restoreVersion(id, ts)` brings
 *  it back; `api.listVersions(id)` lists its versions. */
export interface DeletedNoteWithHistory {
  id: string
  /** Title of its newest version. */
  title: string
  /** When it was deleted. */
  deleted: number
  /** When its newest version was saved. */
  updated: number
  locked: boolean
  versions: number
}
/** A reminder (`⏰ 2026-12-01 09:00` in a note) not ticked off yet. */
export interface Reminder {
  /** The note's id. */
  id: string
  title: string
  folder: string
  /** Local date and time, "2026-12-01 09:00". */
  due: string
  /** A time was written (otherwise it goes off at 9:00). */
  timed: boolean
  /** Its line as plain text. */
  text: string
  done: boolean
  /** A countdown reaching zero (the list has none). */
  countdown: boolean
  /** Its repeat rule ("every week"), or "": the list shows a repeating one at its next time. */
  repeat: string
  /** On a checklist line. */
  todo: boolean
}

/** An unticked checklist item of a note (the To-dos list). */
export interface Todo {
  /** The note's id. */
  id: string
  title: string
  folder: string
  /** Its line in the note's body (from 0). */
  line: number
  /** As plain text, without its reminder. */
  text: string
  /** When the reminder on its line goes off ("2026-12-01 09:00"), if it has one. */
  due: string | null
  timed: boolean
  /** Its reminder's repeat rule ("every week"), or "". */
  repeat: string
}

/** Settings → Backup: the daily automatic backups. */
export interface BackupStatus {
  /** They work on this device. */
  supported: boolean
  enabled: boolean
  /** Where they go ("" not chosen yet). */
  folder: string
  /** The last one that worked: when (ms, 0 none) and its file name. */
  last: number
  file: string
  error: string | null
}

/** Android: unlocking locked notes with a fingerprint. */
export interface BiometricStatus {
  /** A fingerprint (or other strong biometric) is set up on this phone. */
  available: boolean
  enabled: boolean
}

/** Whether reminders can pop up on this device. */
export interface NotificationPermission {
  /** Always true on desktop (the system settings can still turn them off). */
  granted: boolean
  /** Android: `api.openNotificationSettings` opens the system's settings for Notter. */
  canOpenSettings: boolean
}

/** Settings → Sync on Android: syncing while Notter is closed. */
export interface BackgroundSyncStatus {
  /** Only phones have it (computers sync from the tray or menu bar). */
  supported: boolean
  /** Android has the job (sync is set up). */
  scheduled: boolean
  /** When it last ran, ms since 1970 (0: not yet). */
  lastRun: number
  /** It synced then; otherwise `message` says why not. */
  ran: boolean
  message: string
  /** Android doesn't hold Notter back in the background to save battery. */
  unrestricted: boolean
}

/** Desktop: a reminder notification was clicked; the payload is the note's id. */
export const OPEN_NOTE_EVENT = 'open-note'
/** Android: a reminder notification was tapped while Notter runs (call `api.takeReminderTap`). */
export const REMINDER_TAP_EVENT = 'reminder-tapped'
/** Android: a home-screen widget was tapped while Notter runs (call `api.takeWidgetAction`). */
export const WIDGET_TAP_EVENT = 'widget-tapped'
/** Android: a notes list widget now shows another folder (send the widgets their notes again). */
export const WIDGETS_CHANGED_EVENT = 'widgets-changed'

/** Android: which notes the home-screen widgets need. */
export interface WidgetSources {
  /** A notes list widget is on the home screen. */
  lists: boolean
  /** Folders shown by notes list widgets. */
  folders: string[]
}

/** Android: what a tapped widget asked for. */
export interface WidgetAction {
  what: 'new' | 'today' | 'last' | 'search' | 'open'
  note?: string | null
  folder?: string | null
}

/** Android: the status bar, navigation bar or keyboard changed; the payload is the new `SystemInsets`. */
export const SYSTEM_INSETS_EVENT = 'system-insets'

/** Android: room to leave for the status bar, navigation bar and camera cut-out, in CSS pixels. */
export interface SystemInsets {
  top: number
  right: number
  bottom: number
  left: number
}

/** The Quick Note shortcut (desktop), for Settings. */
export interface CaptureStatus {
  /** This device has system-wide shortcuts (false on Android). */
  supported: boolean
  enabled: boolean
  /** As saved (standard spelling when valid), e.g. "CmdOrCtrl+Alt+N". */
  shortcut: string
  /** Works right now. */
  registered: boolean
  /** Why not: invalid, or used by another app. */
  error: string | null
}

/** The tray icon and "open at sign-in" (desktop), for Settings. */
export interface BackgroundStatus {
  /** This device can keep Notter running in the background (false on Android). */
  supported: boolean
  /** The tray icon is there: closing the window keeps Notter running. */
  tray: boolean
  /** Why the tray icon couldn't be added (closing the window quits then). */
  trayError: string | null
  /** Why "open at sign-in" couldn't be set up. */
  loginError: string | null
}

/** What the Quick Note window loads each time it opens. */
export interface CaptureInit {
  settings: Settings
  folders: string[]
  platform: string
  hasLibrary: boolean
}

/** Sent to the Quick Note window when it opens again (it clears itself). */
export const CAPTURE_OPEN_EVENT = 'capture-open'
/** Android: something was shared to Notter while it's open (call `api.takeShare`). */
export const SHARE_EVENT = 'share-received'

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

/** Android's webview (raw request bodies don't reach the app there). */
export function isAndroid(): boolean {
  return /Android/i.test(globalThis.navigator?.userAgent ?? '')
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
  /** Desktop: the system's folder picker for the notes folder (shown by Rust: the page never
   *  sends a path). The choice is remembered for `setNotesFolder`; null if cancelled. */
  pickNotesFolder: () => call<string | null>('pick_notes_folder'),
  /** Opens the folder just picked with `pickNotesFolder` (first start: the suggested one). */
  setNotesFolder: () => call<FolderOpened>('set_notes_folder'),
  /** A note in its own window: opens Settings (at `tab`) in the main window. */
  openSettings: (tab?: string) => call<void>('open_settings', { tab: tab ?? null }),
  updateSettings: (patch: Partial<Settings> | Record<string, unknown>) =>
    call<Settings>('update_settings', { patch }),
  listNotes: () => call<Snapshot>('list_notes'),
  readNote: (id: string) => call<NoteDoc>('read_note', { id }),
  /** Autosave of a note the editor opened as a plain note. If it was locked meanwhile (on another
   *  device), the text is saved as a new locked note, which is returned (its id differs). */
  saveNote: (id: string, body: string) => call<NoteMeta>('save_note', { id, body, locked: false }),
  createNote: (folder: string, body?: string) => call<NoteMeta>('create_note', { folder, body }),
  duplicateNote: (id: string) => call<NoteMeta>('duplicate_note', { id }),
  smartStatus: () => call<SmartStatus>('smart_status'),
  smartInstall: () => call<SmartStatus>('smart_install'),
  smartRemove: () => call<SmartStatus>('smart_remove'),
  /** `only`: rank just these notes (the open folder or tag); all notes when left out. */
  smartSearch: (query: string, limit?: number, only?: string[]) =>
    call<{ id: string; score: number }[]>('smart_search', { query, limit, only }),
  // Formulas / Diagrams add-ons (downloaded on demand, see addons.ts).
  addonsStatus: () => call<AddonStatus[]>('addons_status'),
  addonInstall: (id: AddonStatus['id']) => call<AddonStatus[]>('addon_install', { id }),
  addonRemove: (id: AddonStatus['id']) => call<AddonStatus[]>('addon_remove', { id }),
  /** The add-on's stylesheet with its fonts inlined (KaTeX). */
  addonCss: (id: AddonStatus['id']) => call<string>('addon_css', { id }),
  scanProgress: () => call<ScanProgress>('scan_progress'),
  /** The title of the web page at `url` (for a pasted link), or null. Google Maps links give "📍 <place>". */
  linkTitle: (url: string) => call<string | null>('link_title', { url }),
  setPinned: (id: string, pinned: boolean) => call<NoteMeta>('set_pinned', { id, pinned }),
  setNoteMath: (id: string, math: boolean | null) => call<NoteMeta>('set_note_math', { id, math }),
  moveNote: (id: string, folder: string) => call<NoteMeta>('move_note', { id, folder }),
  trashNote: (id: string) => call<NoteMeta>('trash_note', { id }),
  restoreNote: (id: string) => call<NoteMeta>('restore_note', { id }),
  purgeNote: (id: string) => call<void>('purge_note', { id }),
  emptyTrash: () => call<string[]>('empty_trash'),
  createFolder: (parent: string, name: string) => call<Snapshot>('create_folder', { parent, name }),
  renameFolder: (path: string, name: string) => call<Snapshot>('rename_folder', { path, name }),
  setFolderColor: (path: string, color: string | null) => call<Snapshot>('set_folder_color', { path, color }),
  setFolderHidden: (path: string, hidden: boolean) => call<Snapshot>('set_folder_hidden', { path, hidden }),
  moveFolder: (path: string, parent: string) => call<Snapshot>('move_folder', { path, parent }),
  deleteFolder: (path: string) => call<Snapshot>('delete_folder', { path }),
  search: (query: string) => call<SearchHit[]>('search', { query }),
  /** Saves a picture or file into `_attachments` (encrypted for a locked note) and returns the link
   *  to put in the note. Desktop sends the raw bytes (fast); Android's webview can't, so there they go
   *  as base64 in JSON. */
  saveAttachment: (noteId: string, bytes: Uint8Array, ext: string) =>
    isAndroid()
      ? call<string>('save_attachment', { noteId, ext, data: toBase64(bytes) })
      : call<string>('save_attachment', bytes, { headers: { 'x-note-id': noteId, 'x-ext': ext } }),
  /** A plain copy, for plain note `noteId`, of an encrypted file from a locked note (`href` with its
   *  key, e.g. pasted): returns the link to use instead. Needs the session to be unlocked. */
  unlockedFileCopy: (noteId: string, href: string) => call<string>('unlocked_file_copy', { id: noteId, href }),
  /** The bytes of a file linked from note `noteId` (`href` as in the note), up to 200 MB. A file of a
   *  locked note is decrypted in memory (the session must be unlocked). */
  readAttachment: (noteId: string, href: string) =>
    call<ArrayBuffer | number[]>('read_attachment', { id: noteId, href }).then((b) => new Uint8Array(b)),
  showNotesFolder: (id?: string) => call<void>('show_notes_folder', { id }),
  /** Desktop: asks where to save `name`.zip (save dialog), then writes a .zip of all notes (no `folder`)
   *  or of one folder (with its subfolders and linked attachments). Null if cancelled. Progress: `backup-progress` events. */
  exportZip: (name: string, folder?: string) => call<ZipSummary | null>('export_zip', { name, folder: folder ?? null }),
  /** Desktop: asks for a folder, then copies its Markdown files into the notes. Number of notes, null if cancelled. */
  importFolder: () => call<number | null>('import_folder'),
  /** Android: the same zip, handed to the share sheet. `name`: file name without ".zip". */
  exportZipShare: (name: string, folder?: string) => call<ZipSummary>('export_zip_share', { name, folder: folder ?? null }),

  // Locked notes. Errors are user-facing strings (e.g. "Wrong password.").
  lockStatus: () => call<LockStatus>('lock_status'),
  /** First-time setup; fails if a password already exists. Leaves the session unlocked. */
  setLockPassword: (password: string, hint: string) =>
    call<LockStatus>('set_lock_password', { password, hint }),
  unlockSession: (password: string) => call<LockStatus>('unlock_session', { password }),
  /** "Lock now". */
  lockSession: () => call<LockStatus>('lock_session'),
  /** `password` only while the session is locked (it then unlocks the session). */
  lockNote: (id: string, password?: string) => call<NoteMeta>('lock_note', { id, password }),
  /** `body` is the decrypted Markdown. `password` when the session is locked, or when
   *  the error said the note uses a different password. */
  readLockedNote: (id: string, password?: string) =>
    call<NoteDoc>('read_locked_note', { id, password }),
  /** If the note isn't locked any more (unlocked on another device meanwhile), the text goes into a
   *  new locked note, which is returned (its id differs). */
  saveLockedNote: (id: string, body: string) => call<NoteMeta>('save_locked_note', { id, body }),
  removeNoteLock: (id: string, password?: string) =>
    call<NoteMeta>('remove_note_lock', { id, password }),
  changeLockPassword: (oldPassword: string, newPassword: string, hint: string) =>
    call<Reencrypted>('change_lock_password', { oldPassword, newPassword, hint }),

  // Version history (also works for notes deleted permanently).
  listVersions: (id: string) => call<NoteVersion[]>('list_versions', { id }),
  /** A locked version comes back encrypted (`locked: true`). */
  readVersion: (id: string, ts: number) => call<VersionDoc>('read_version', { id, ts }),
  /** Decrypts a locked version. `password` when the session is locked, or when the
   *  error says the version uses a different password (one from before a change). */
  readLockedVersion: (id: string, ts: number, password?: string) =>
    call<VersionDoc>('read_locked_version', { id, ts, password }),
  /** Puts a version back (the current text is kept in history first, so this can be
   *  undone). Brings back a note deleted permanently. Refuses a version whose lock
   *  state differs from the note's, with a message saying what to do. */
  restoreVersion: (id: string, ts: number) => call<NoteMeta>('restore_version', { id, ts }),
  deletedNotesWithHistory: () => call<DeletedNoteWithHistory[]>('deleted_notes_with_history'),
  // [[Note links]] and #tags. Notes in Recently Deleted and locked notes have
  // none; notes in Recently Deleted are never link targets.
  /** Every tag with its note count, in tree order ("work", "work/meetings", "work-x"). */
  listTags: () => call<TagCount[]>('list_tags'),
  /** Ids of the notes tagged `tag` (with or without "#", any case/accents) or a tag nested under it, most recent first. */
  notesWithTag: (tag: string) => call<string[]>('notes_with_tag', { tag }),
  /** Notes whose links open note `id`, most recent first (empty when another note
   *  with the same title was edited more recently: the links open that one). */
  backlinks: (id: string) => call<Backlink[]>('backlinks', { id }),
  /** The distinct links in note `id`, in order. */
  outgoingLinks: (id: string) => call<OutgoingLink[]>('outgoing_links', { id }),
  /** The note `[[title]]` opens (case/accent-insensitive; the most recently edited
   *  if several notes have the title), or null. */
  resolveLink: (title: string) => call<string | null>('resolve_link', { title }),
  /** After a note's title changed (and was saved): points `[[oldTitle]]` links in
   *  other notes to `newTitle`, keeping their shown text. Returns the notes that
   *  changed (update the list; reload the open note if it is one of them). Does
   *  nothing if another note still has the old title. */
  renameLinks: (oldTitle: string, newTitle: string) => call<NoteMeta[]>('rename_links', { oldTitle, newTitle }),
  // Quick capture.
  captureStatus: () => call<CaptureStatus>('capture_status'),
  /** Applies captureShortcut / captureEnabled. `pause`: off for now (while recording a new one). */
  captureReregister: (pause = false) => call<CaptureStatus>('capture_reregister', { pause }),
  /** Opens the Quick Note window (desktop). */
  captureOpen: () => call<void>('capture_open'),
  // Used by the Quick Note window itself:
  captureInit: () => call<CaptureInit>('capture_init'),
  captureReady: () => call<void>('capture_ready'),
  /** Hides the window; `savedId` (the note just made) refreshes the main window's list. */
  captureClose: (savedId?: string) => call<void>('capture_close', { savedId: savedId ?? null }),
  /** Android: saves text shared from other apps as notes and returns them (each share once). */
  takeShare: () => call<NoteMeta[]>('take_share'),
  // Reminders.
  /** Reminders not ticked off yet, soonest first (notes in Recently Deleted and locked notes have none). */
  listReminders: () => call<Reminder[]>('list_reminders'),
  /** The Calendar: reminders and countdowns from `from` to `to` ("2026-12-01 00:00"), each time of a repeating one. */
  calendarReminders: (from: string, to: string) => call<Reminder[]>('calendar_reminders', { from, to }),
  /** Settings → Backup: the daily backups. */
  backupStatus: () => call<BackupStatus>('backup_status'),
  /** The system's folder picker for them; the status afterwards. */
  backupChooseFolder: () => call<BackupStatus>('backup_choose_folder'),
  backupNow: () => call<BackupStatus>('backup_now'),
  /** Android: fingerprint unlock for locked notes. */
  biometricStatus: () => call<BiometricStatus>('biometric_status'),
  /** Turns it on for `password` (check it with unlockSession first), after a fingerprint check. */
  biometricEnable: (password: string) => call<void>('biometric_enable', { password }),
  /** The password after a fingerprint check; null when the person chose to type it. */
  biometricUnlock: () => call<{ password?: string | null }>('biometric_unlock').then((r) => r.password ?? null),
  biometricDisable: () => call<void>('biometric_disable'),
  /** The To-dos list: every note's open to-dos. */
  listTodos: () => call<Todo[]>('list_todos'),
  /** Ticks a to-do from the list ([x], or a repeating reminder's next time); null when that line changed meanwhile. */
  tickTodo: (id: string, line: number, text: string) => call<NoteMeta | null>('tick_todo', { id, line, text }),
  /** Android: `request` asks for the notification permission (Android 13+) if it isn't granted. */
  reminderPermission: (request = false) => call<NotificationPermission>('reminder_permission', { request }),
  /** Android: opens the system's notification settings for Notter. */
  openNotificationSettings: () => call<void>('open_notification_settings'),
  /** Android: how the sync while Notter is closed is doing. */
  backgroundSyncStatus: () => call<BackgroundSyncStatus>('background_sync_status'),
  /** Android: asks the phone not to hold the background sync back (battery); the status afterwards. */
  allowBackgroundSync: () => call<BackgroundSyncStatus>('allow_background_sync'),
  /** Android: Back on the top screen puts Notter in the background (it keeps running), like other apps. */
  moveToBackground: () => call<void>('move_to_background'),
  /** Android: the note of the reminder notification tapped since the last call. */
  takeReminderTap: () => call<string | null>('take_reminder_tap'),
  /** Android: hands the home-screen widgets what their lists show (JSON). */
  widgetsUpdate: (data: string) => call<void>('widgets_update', { data }),
  /** Android: which notes the home-screen widgets need. */
  widgetSources: () => call<WidgetSources>('widget_sources'),
  /** Android: the widget tap since the last call, if any. */
  takeWidgetAction: () => call<WidgetAction | null>('take_widget_action'),
  /** Android: room to leave for the system bars (null elsewhere, or not known yet). */
  systemInsets: () => call<SystemInsets | null>('system_insets'),
  /** Android: a locked note is open: no screenshots or recent-apps preview while `secure`. */
  setSecureScreen: (secure: boolean) => call<void>('set_secure_screen', { secure }),
  /** Android: the app's theme, so the status and navigation bar icons stay readable. */
  setSystemBarsDark: (dark: boolean) => call<void>('set_system_bars_dark', { dark }),
  // Keep running in the tray (desktop).
  backgroundStatus: () => call<BackgroundStatus>('background_status'),
  /** After the main window was asked to close and the open note is saved: quits,
   *  or (Notter keeps running in the tray) locks the locked notes. */
  closeMainWindow: () => call<void>('close_main_window'),
}

export async function openExternal(url: string): Promise<void> {
  if (!isTauri) {
    window.open(url, '_blank', 'noopener')
    return
  }
  const { openUrl } = await import('@tauri-apps/plugin-opener')
  await openUrl(url)
}
