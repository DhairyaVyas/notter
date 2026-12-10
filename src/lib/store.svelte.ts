// Central app state (Svelte 5 runes) and the actions the UI performs.

import { tick, untrack } from 'svelte'
import {
  api,
  listen,
  type AppInfo,
  type Changes,
  type LockStatus,
  type NoteMeta,
  type Reminder,
  type Todo,
  type ScanProgress,
  type SearchHit,
  type Settings,
  type SmartStatus,
  type TagCount,
  type Snapshot,
  type AddonStatus,
} from './api'
import { hiddenBy } from './hiddenFolders'
import { groupLabel } from './dates'
import { matchesFilters, parseQuery, type FilterContext } from './searchFilters'
import { fillTemplate, noteLinkKey, parseDue, reminderLabel, type NotterEditor, type TemplateCaret } from './editor'
import { dailyFolder, dailyTitle, findDailyNote, folderTemplate, relinkAttachments, templateSettingsAfterFolderMove } from './templates'
import { textStats, type TextStats } from './wordcount'
import { listenToOtherWindows, soloNoteId, WindowNewsSender, type WindowNews } from './windows'

export type View =
  | { kind: 'all' }
  | { kind: 'folder'; path: string }
  | { kind: 'trash' }
  | { kind: 'tag'; tag: string }
  | { kind: 'reminders' }
  /** A month with the reminders, countdowns and daily notes of each day (CalendarView). */
  | { kind: 'calendar' }
  /** Every note's open to-dos (TodosView). */
  | { kind: 'todos' }

export type ListItem =
  | { kind: 'header'; key: string; label: string }
  | { kind: 'note'; key: string; note: NoteMeta; snippet: string | null; when?: ReminderLabel }

/** The Reminders list: when a note's next reminder goes off. */
export interface ReminderLabel {
  /** "Tue 1 Dec, 9:00". */
  label: string
  overdue: boolean
}

/** NoteMeta.flags: has a reminder not ticked off. */
const HAS_REMINDER = 32
/** NoteMeta.flags: has a checklist (ticked or not). */
const HAS_CHECKLIST = 1

export interface MenuItem {
  label: string
  icon?: string
  /** Shows a colour dot instead of an icon (folder colours). */
  color?: string
  danger?: boolean
  disabled?: boolean
  /** A line between groups of items (label and action are ignored). */
  separator?: boolean
  action: () => void
}

export interface DialogRequest {
  title: string
  message?: string
  input?: string
  placeholder?: string
  confirm: string
  danger?: boolean
  resolve: (value: string | null) => void
}

export interface PasswordRequest {
  mode: 'create' | 'enter' | 'change'
  title: string
  message?: string
  hint?: string | null
  confirm: string
  /** Does the work; returns an error message to show (dialog stays open), or null when done. */
  submit: (v: { password: string; newPassword: string; hint: string }) => Promise<string | null>
  resolve: (ok: boolean) => void
}

export interface FolderNode {
  path: string
  name: string
  depth: number
  children: FolderNode[]
}

/** A CSV/TSV file for the viewer: linked from note `noteId` as `href`. */
export interface CsvRequest {
  noteId: string
  href: string
  /** Shown as the title (default: the file name in `href`). */
  name?: string
  /** The file's contents when they're at hand already (just imported). */
  bytes?: Uint8Array
}

export type Pane = 'folders' | 'list' | 'editor'

export type SettingsTab = 'general' | 'editor' | 'snippets' | 'sync' | 'lock' | 'ai' | 'addons' | 'backup' | 'about'

/** One step of Back/Forward history: what was on screen. */
export interface NavEntry {
  view: View
  noteId: string | null
  settings: boolean
}

function sameView(a: View, b: View): boolean {
  if (a.kind !== b.kind) return false
  if (a.kind === 'folder') return b.kind === 'folder' && a.path === b.path
  if (a.kind === 'tag') return b.kind === 'tag' && a.tag === b.tag
  return true
}

function sameEntry(a: NavEntry, b: NavEntry): boolean {
  return a.noteId === b.noteId && a.settings === b.settings && sameView(a.view, b.view)
}

const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })

/** Folder icon colours offered in the folder menu. */
export const FOLDER_COLORS: { name: string; value: string }[] = [
  { name: 'Red', value: '#e5484d' },
  { name: 'Orange', value: '#f76b15' },
  { name: 'Yellow', value: '#e2a400' },
  { name: 'Green', value: '#30a46c' },
  { name: 'Teal', value: '#12a594' },
  { name: 'Blue', value: '#0090ff' },
  { name: 'Purple', value: '#8e4ec6' },
  { name: 'Pink', value: '#d6409f' },
  { name: 'Grey', value: '#8b8d98' },
]

/** `hidden`: folders All Notes leaves out (not given when searching: search finds every note). */
function inView(m: NoteMeta, view: View, tagged?: Set<string>, reminded?: Set<string>, hidden?: ReadonlySet<string>): boolean {
  if (view.kind === 'trash') return m.deleted != null
  if (m.deleted != null) return false
  if (view.kind === 'tag') return tagged?.has(m.id) ?? false
  if (view.kind === 'reminders') return reminded?.has(m.id) ?? false
  // The Calendar and To-dos search like All Notes.
  if (view.kind === 'all' || view.kind === 'calendar' || view.kind === 'todos') return !hidden?.size || !hiddenBy(hidden, m.folder)
  return m.folder === view.path
}

export function folderName(path: string): string {
  return path.split('/').pop() || path
}

export function viewTitle(view: View): string {
  if (view.kind === 'all') return 'All Notes'
  if (view.kind === 'trash') return 'Recently Deleted'
  if (view.kind === 'tag') return `#${view.tag}`
  if (view.kind === 'reminders') return 'Reminders'
  if (view.kind === 'calendar') return 'Calendar'
  if (view.kind === 'todos') return 'To-dos'
  return folderName(view.path)
}

function buildTree(paths: string[]): FolderNode[] {
  const roots: FolderNode[] = []
  const byPath = new Map<string, FolderNode>()
  for (const path of [...paths].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true }))) {
    const parts = path.split('/')
    const node: FolderNode = { path, name: parts[parts.length - 1], depth: parts.length - 1, children: [] }
    byPath.set(path, node)
    const parent = byPath.get(parts.slice(0, -1).join('/'))
    if (parent) parent.children.push(node)
    else roots.push(node)
  }
  return roots
}

const RECENT_KEY = 'notter.recentSearches'

function loadRecent(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]')
    return Array.isArray(v) ? v.filter((x) => typeof x === 'string').slice(0, 8) : []
  } catch {
    return []
  }
}

class Store {
  info = $state<AppInfo | null>(null)
  settings = $state<Settings | null>(null)
  defaultFolder = $state('')
  loaded = $state(false)
  hasLibrary = $state(false)
  notes = $state.raw(new Map<string, NoteMeta>())
  folders = $state.raw<string[]>([])
  /** Folder path -> icon colour (#rrggbb), kept with the notes and synced. */
  folderColors = $state.raw<Record<string, string>>({})
  /** Folders whose notes All Notes leaves out (see hiddenFolders.ts). */
  hiddenFolders = $state.raw<ReadonlySet<string>>(new Set())
  view = $state<View>({ kind: 'all' })
  selectedId = $state<string | null>(null)
  query = $state('')
  hits = $state.raw<SearchHit[] | null>(null)
  narrow = $state(false)
  pane = $state<Pane>('list')
  /** Ids changed by something other than this window (other program, sync). */
  externalChanges = $state.raw<{ ids: Set<string>; seq: number }>({ ids: new Set(), seq: 0 })
  toast = $state<{ text: string; seq: number } | null>(null)
  /** A newer version Notter found (offered at the bottom of the window). */
  update = $state<{ version: string; busy: boolean } | null>(null)
  /** `above`: the menu's bottom edge goes at y (for buttons at the bottom of the screen). */
  menu = $state<{ x: number; y: number; above?: boolean; items: MenuItem[] } | null>(null)
  dialog = $state<DialogRequest | null>(null)
  /** Note(s) the "Move to…" picker is open for. */
  moveTarget = $state<string | string[] | null>(null)
  /** A folder being moved with "Move to…" (the folder picker). */
  folderMoveTarget = $state<string | null>(null)
  /** Several notes picked with Ctrl/Cmd-click or Shift-click (2 or more = bulk actions). */
  multi = $state.raw<Set<string>>(new Set())
  /** Phones: ticking notes for Move / Pin / Delete ("Select" in a note's menu). */
  selecting = $state(false)
  private anchor: string | null = null
  settingsOpen = $state(false)
  settingsTab = $state<SettingsTab>('general')
  /** Milliseconds from launch until the first screen was ready. */
  startupMs = $state<number | null>(null)
  findOpen = $state(false)
  /** The find bar also shows its Replace row (Ctrl+H, Mac ⌘⌥F). */
  replaceOpen = $state(false)
  /** The Ctrl+/ command list. */
  paletteOpen = $state(false)
  /** All #tags with how many notes use them (tree order). */
  tags = $state.raw<TagCount[]>([])
  /** Notes in the tag view that's open. */
  tagIds = $state.raw<Set<string>>(new Set())
  /** Reminders not ticked off, soonest first (the Reminders list). */
  reminders = $state.raw<Reminder[]>([])
  /** Every note's open to-dos (the To-dos list), read again a moment after notes change. */
  todos = $state.raw<Todo[]>([])
  /** Ctrl/⌘+K: the command list showing only notes (a quick switcher). */
  paletteNotes = $state(false)
  /** Focus mode (F11, ••• → Focus Mode): only the open note's text. */
  focus = $state(false)
  /** Notes with a reminder not ticked off. */
  reminderIds = $derived(new Set(this.reminders.map((r) => r.id)))
  /** The time, updated every minute (reminders going from upcoming to overdue). */
  clock = $state(Date.now())
  /** Reminders still to come (the sidebar's count). */
  upcomingReminders = $derived(this.reminders.filter((r) => (parseDue(r.due)?.getTime() ?? 0) > this.clock).length)
  private remindersTimer: ReturnType<typeof setTimeout> | undefined
  private askedNotifications = false
  /** Folded titles of all notes, so the editor can dim [[links]] to notes that don't exist. */
  linkKeys = $derived(new Set([...this.notes.values()].filter((m) => m.deleted == null && m.title).map((m) => noteLinkKey(m.title))))
  private tagsTimer: ReturnType<typeof setTimeout> | undefined
  /** The version history window: one note's versions, or notes deleted permanently. */
  history = $state<{ kind: 'note'; id: string } | { kind: 'deleted' } | null>(null)
  /** The CSV viewer (a CSV file clicked in a note, or one just imported). */
  csv = $state.raw<CsvRequest | null>(null)
  /** Smart (meaning) search add-on. */
  smart = $state<SmartStatus | null>(null)
  /** Formulas / Diagrams add-ons (null until known). */
  addons = $state<AddonStatus[] | null>(null)
  /** Locked notes: is there a password, is the session unlocked. */
  lockStatus = $state<LockStatus | null>(null)
  passwordDialog = $state<PasswordRequest | null>(null)
  /** Progress of a big scan (a newly opened notes folder); null when idle. */
  scan = $state<ScanProgress | null>(null)
  /** Set by the search box so shortcuts can focus it. */
  focusSearch: (() => void) | null = null
  /** Set by the editor pane: saves pending edits now. */
  flushEditor: (() => Promise<void>) | null = null
  /** Opens the note in the editor again (it was just locked or unlocked). */
  reopenNote: ((id: string) => void) | null = null
  /** Set by the editor pane: lets the user pick a file to attach to the open note. */
  attachFile: (() => void) | null = null
  /** Set by the editor pane: "Import CSV…" into the open note. */
  importCsv: (() => void) | null = null
  /** The open note's editor (set by the editor pane), for commands like "Insert date". */
  activeEditor: NotterEditor | null = null
  /** The Word Count window: the open note's counts, and the selection's when text is selected. */
  wordCount = $state.raw<{ title: string; note: TextStats; selection: TextStats | null } | null>(null)
  /** Where the caret goes once a note made from a template is open (taken by the editor pane). */
  private pendingCaret: { id: string; caret: TemplateCaret } | null = null

  private searchSeq = 0
  private createdHere = new Set<string>()
  private nav: NavEntry[] = []
  private navIndex = -1
  private navigating = false
  private refreshing: Promise<void> | null = null
  /** Tells notes opened in their own windows (and the main window) about changes made here. */
  private news = new WindowNewsSender()
  /** This window shows only this note (opened with "Open in New Window"); null in the main window. */
  readonly solo = soloNoteId()
  private refreshAgain = false
  private changedIds = new Set<string>()

  selected = $derived(this.selectedId ? (this.notes.get(this.selectedId) ?? null) : null)

  tree = $derived(buildTree(this.folders))

  counts = $derived.by(() => {
    const folder = new Map<string, number>()
    let all = 0
    let trash = 0
    let hidden = 0
    for (const m of this.notes.values()) {
      if (m.deleted != null) {
        trash++
        continue
      }
      if (this.hiddenFolders.size && hiddenBy(this.hiddenFolders, m.folder)) hidden++
      else all++
      // A folder's count includes the notes in its subfolders.
      let f = m.folder
      while (f) {
        folder.set(f, (folder.get(f) ?? 0) + 1)
        const cut = f.lastIndexOf('/')
        f = cut < 0 ? '' : f.slice(0, cut)
      }
    }
    return { all, trash, folder, hidden }
  })

  items = $derived.by((): ListItem[] => {
    const view = this.view
    const out: ListItem[] = []
    if (this.hits) {
      const top: ListItem[] = []
      const rest: ListItem[] = []
      const meaning: ListItem[] = []
      for (const h of this.hits) {
        const note = this.notes.get(h.id)
        if (!note || !inView(note, view, this.tagIds, this.reminderIds)) continue
        ;(h.meaning ? meaning : h.titleMatch ? top : rest).push({ kind: 'note', key: note.id, note, snippet: h.snippet })
      }
      if (top.length) out.push({ kind: 'header', key: 'h-top', label: 'Top Hits' }, ...top)
      if (rest.length) out.push({ kind: 'header', key: 'h-rest', label: top.length ? 'Other Notes' : 'Notes' }, ...rest)
      if (meaning.length) out.push({ kind: 'header', key: 'h-meaning', label: 'Similar Meaning' }, ...meaning)
      return out
    }
    if (view.kind === 'reminders') return this.reminderItems()
    // CalendarView and TodosView show theirs instead (search results above work as usual).
    if (view.kind === 'calendar' || view.kind === 'todos') return out
    const list = [...this.notes.values()].filter((m) => inView(m, view, this.tagIds, undefined, this.hiddenFolders))
    const sortBy = this.settings?.sortBy ?? 'updated'
    const sign = this.settings?.sortReverse ? -1 : 1
    let grouped = this.settings?.groupByDate ?? true
    let dateOf = (m: NoteMeta) => m.updated
    if (view.kind === 'trash') {
      dateOf = (m) => m.deleted ?? m.updated
      list.sort((a, b) => dateOf(b) - dateOf(a))
      grouped = true
    } else {
      if (sortBy === 'title') {
        grouped = false
        list.sort((a, b) => sign * collator.compare(a.title || 'New Note', b.title || 'New Note') || b.updated - a.updated)
      } else {
        if (sortBy === 'created') dateOf = (m) => m.created
        list.sort((a, b) => sign * (dateOf(b) - dateOf(a)))
      }
      const pinned = list.filter((m) => m.pinned)
      if (pinned.length) {
        out.push({ kind: 'header', key: 'h-pinned', label: 'Pinned' })
        for (const note of pinned) out.push({ kind: 'note', key: note.id, note, snippet: null })
        if (!grouped) out.push({ kind: 'header', key: 'h-notes', label: 'Notes' })
      }
    }
    let last = ''
    const now = Date.now()
    for (const note of list) {
      if (view.kind !== 'trash' && note.pinned) continue
      if (grouped) {
        const label = groupLabel(dateOf(note), now)
        if (label !== last) {
          out.push({ kind: 'header', key: `h-${label}`, label })
          last = label
        }
      }
      out.push({ kind: 'note', key: note.id, note, snippet: null })
    }
    return out
  })

  /** The Reminders list: each note once, at its next reminder (overdue ones first), soonest first. */
  private reminderItems(): ListItem[] {
    const out: ListItem[] = []
    const now = new Date(this.clock)
    const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
    const day = 86_400_000
    const timeFormat = this.settings?.timeFormat ?? 'HH:mm'
    const seen = new Set<string>()
    let last = ''
    for (const r of this.reminders) {
      const note = this.notes.get(r.id)
      const due = parseDue(r.due)
      if (!note || note.deleted != null || !due || seen.has(r.id)) continue
      seen.add(r.id)
      const t = due.getTime()
      const overdue = t <= now.getTime()
      // Calendar days (a clock change makes one 23 or 25 hours long).
      const days = Math.round((new Date(due.getFullYear(), due.getMonth(), due.getDate()).getTime() - today) / day)
      const group = overdue ? 'Overdue' : days === 0 ? 'Today' : days === 1 ? 'Tomorrow' : days < 7 ? 'Next 7 Days' : 'Later'
      if (group !== last) {
        out.push({ kind: 'header', key: `h-${group}`, label: group })
        last = group
      }
      const label = reminderLabel(due, now, timeFormat)
      out.push({ kind: 'note', key: note.id, note, snippet: r.text || null, when: { label, overdue } })
    }
    return out
  }

  /** Note ids in list order (for keyboard navigation). */
  orderedIds = $derived(this.items.flatMap((i) => (i.kind === 'note' ? [i.note.id] : [])))

  // -- startup -----------------------------------------------------------------

  async init(): Promise<void> {
    const b = await api.bootstrap()
    this.info = b.info
    this.settings = b.settings
    this.defaultFolder = b.defaultFolder
    if (b.library) this.applySnapshot(b.library)
    this.hasLibrary = !!b.library
    // A note in its own window shows just that note.
    if (this.solo && this.notes.has(this.solo)) {
      this.selectedId = this.solo
      this.pane = 'editor'
    }
    this.loaded = true
    await listen<Changes>('library-changed', (c) => void this.onExternalChange(c))
    await listenToOtherWindows((n) => this.fromOtherWindow(n))
    await listen<ScanProgress>('scan-progress', (p) => (this.scan = p.finished ? null : p))
    await listen<LockStatus>('lock-status', (st) => {
      // Unlocked with a password that doesn't open every locked note: say so once.
      if (st.otherPassword && !this.lockStatus?.otherPassword)
        this.notify('Some locked notes use a different password, maybe one changed on another device. They stay locked until you enter it.')
      this.lockStatus = st
    })
    await listen<SmartStatus>('smart-status', (st) => (this.smart = st))
    // Settings asked for in a note's own window open here.
    if (!this.solo) await listen<SettingsTab | null>('open-settings', (tab) => this.openSettings(tab ?? undefined))
    this.refreshTags(0) // and the reminders
    setInterval(() => (this.clock = Date.now()), 60_000)
    void api.smartStatus().then((st) => (this.smart = st)).catch(() => {})
    await listen<AddonStatus[]>('addons-status', (st) => (this.addons = st))
    void api.addonsStatus().then((st) => (this.addons = st)).catch(() => {})
    this.lockStatus = await api.lockStatus().catch(() => null)
    const p = await api.scanProgress().catch(() => null)
    if (p && !p.finished) this.scan = p
  }

  /** A snapshot after a change made in this window (the other windows reload theirs). */
  private applyLocal(s: Snapshot): void {
    this.applySnapshot(s)
    this.news.everything()
  }

  /** Another window changed notes, folders or settings. */
  private fromOtherWindow(n: WindowNews): void {
    if (n.settings) this.settings = n.settings
    if (n.refresh) {
      void this.onExternalChange({ changed: n.metas.map((m) => m.id), removed: n.removed, foldersChanged: true })
      return
    }
    if (!n.metas.length && !n.removed.length) return
    n.metas.forEach((m) => this.put(m))
    n.removed.forEach((id) => this.drop(id))
    this.externalChanges = { ids: new Set(n.metas.map((m) => m.id)), seq: this.externalChanges.seq + 1 }
    this.refreshTags()
    if (this.query) void this.runSearch(this.query)
  }

  applySnapshot(s: Snapshot): void {
    this.notes = new Map(s.notes.map((m) => [m.id, m]))
    this.folders = s.folders
    this.folderColors = s.folderColors ?? {}
    const hidden = s.hiddenFolders ?? []
    if (hidden.length !== this.hiddenFolders.size || hidden.some((f) => !this.hiddenFolders.has(f)))
      this.hiddenFolders = new Set(hidden)
    if (this.view.kind === 'folder' && !s.folders.includes(this.view.path)) this.view = { kind: 'all' }
    if (this.selectedId && !this.notes.has(this.selectedId)) this.selectedId = null
  }

  /** Notes changed outside this window. Refreshes are coalesced, so a big scan
   * sending many batches doesn't queue up many reloads of the whole list. */
  private onExternalChange(c: Changes): Promise<void> {
    c.changed.forEach((id) => this.changedIds.add(id))
    if (this.refreshing) {
      this.refreshAgain = true
      return this.refreshing
    }
    this.refreshing = (async () => {
      do {
        this.refreshAgain = false
        const ids = this.changedIds
        this.changedIds = new Set()
        try {
          const snap = await api.listNotes()
          this.applySnapshot(snap)
          this.externalChanges = { ids, seq: this.externalChanges.seq + 1 }
          this.refreshTags()
          if (this.query) void this.runSearch(this.query)
        } catch (e) {
          this.showError(e)
        }
      } while (this.refreshAgain)
      this.refreshing = null
    })()
    return this.refreshing
  }

  /** Opens the notes folder just chosen in the folder picker (pickNotesFolder; first start: the suggested one).
   *  Returns whether its pictures show only after a restart (it was open earlier in this session). */
  async chooseFolder(): Promise<boolean> {
    const snap = await api.setNotesFolder()
    // History belongs to the old folder.
    this.nav = []
    this.navIndex = -1
    this.applyLocal(snap)
    this.hasLibrary = true
    if (this.settings) this.settings = { ...this.settings, notesFolder: snap.notesFolder }
    return snap.picturesAfterRestart
  }

  /** Settings, at `tab`. A note in its own window opens them in the main window. */
  openSettings(tab?: SettingsTab): void {
    if (this.solo) {
      void api.openSettings(tab).catch((e) => this.showError(e))
      return
    }
    if (tab) this.settingsTab = tab
    this.settingsOpen = true
  }

  // -- helpers -------------------------------------------------------------------

  /** A note changed in this window (the other windows are told). */
  upsert(meta: NoteMeta): void {
    this.put(meta)
    this.news.note(meta)
  }

  private put(meta: NoteMeta): void {
    const old = this.notes.get(meta.id)
    const next = new Map(this.notes)
    next.set(meta.id, meta)
    this.notes = next
    // A reminder added, changed, ticked off or moved to Recently Deleted.
    if (((old?.flags ?? 0) | meta.flags) & HAS_REMINDER || untrack(() => this.reminderIds.has(meta.id))) this.refreshReminders()
    // A checklist item added, changed or ticked, or its note moved (archived) or deleted.
    if (((old?.flags ?? 0) | meta.flags) & HAS_CHECKLIST) this.refreshTodos()
  }

  private remove(id: string): void {
    this.drop(id)
    this.news.gone(id)
  }

  private drop(id: string): void {
    if ((this.notes.get(id)?.flags ?? 0) & HAS_CHECKLIST) this.refreshTodos()
    const next = new Map(this.notes)
    next.delete(id)
    this.notes = next
    if (this.selectedId === id) this.selectedId = null
    if (untrack(() => this.reminderIds.has(id))) this.refreshReminders()
  }

  showError(e: unknown): void {
    const text = e instanceof Error ? e.message : String(e)
    this.toast = { text, seq: (this.toast?.seq ?? 0) + 1 }
  }

  notify(text: string): void {
    this.toast = { text, seq: (this.toast?.seq ?? 0) + 1 }
  }

  private async guard<T>(p: Promise<T>): Promise<T | undefined> {
    try {
      return await p
    } catch (e) {
      this.showError(e)
      return undefined
    }
  }

  ask(req: Omit<DialogRequest, 'resolve'>): Promise<string | null> {
    return new Promise((resolve) => {
      this.dialog = { ...req, resolve }
    })
  }

  // -- navigation ----------------------------------------------------------------

  /** Remembers what's on screen for Back/Forward (called whenever it changes). */
  recordNav(entry: NavEntry): void {
    const cur = this.nav[this.navIndex]
    if (cur && sameEntry(cur, entry)) return
    if (this.navigating && cur) {
      this.nav[this.navIndex] = entry
      return
    }
    this.nav = this.nav.slice(0, this.navIndex + 1)
    // Opening a note in the folder you just picked replaces the "folder, no note" step.
    if (cur && cur.noteId === null && !cur.settings && !entry.settings && sameView(cur.view, entry.view)) {
      this.nav[this.navIndex] = entry
      return
    }
    this.nav.push(entry)
    if (this.nav.length > 100) this.nav.shift()
    this.navIndex = this.nav.length - 1
  }

  get canGoBack(): boolean {
    return this.navIndex > 0
  }

  get canGoForward(): boolean {
    return this.navIndex < this.nav.length - 1
  }

  async goBack(): Promise<void> {
    if (this.navIndex > 0) await this.applyNav(this.navIndex - 1)
  }

  async goForward(): Promise<void> {
    if (this.navIndex < this.nav.length - 1) await this.applyNav(this.navIndex + 1)
  }

  private async applyNav(index: number): Promise<void> {
    const e = this.nav[index]
    if (!e || this.navigating) return
    this.navigating = true
    try {
      await this.leaveCurrentNote()
      this.navIndex = index
      let view = e.view
      if (view.kind === 'folder' && !this.folders.includes(view.path)) view = { kind: 'all' }
      const note = e.noteId ? this.notes.get(e.noteId) : undefined
      if (view.kind === 'tag') await this.loadTag(view.tag)
      if (note && !inView(note, view, this.tagIds, this.reminderIds, this.hiddenFolders)) view = this.homeView(note)
      this.view = view
      this.selectedId = note ? note.id : null
      this.findOpen = false
      this.settingsOpen = e.settings
      // A note that isn't among the search results: show the whole list again.
      if (note && this.hits && !this.hits.some((h) => h.id === note.id)) this.setQuery('')
      if (this.narrow) this.pane = note ? 'editor' : 'list'
      await tick()
    } finally {
      this.navigating = false
    }
  }

  /** Reloads the tag list (and the open tag view) a moment after notes change. */
  refreshTags(delay = 800): void {
    clearTimeout(this.tagsTimer)
    this.tagsTimer = setTimeout(async () => {
      const tags = await api.listTags().catch(() => null)
      if (tags) this.tags = tags
      if (this.view.kind === 'tag') await this.loadTag(this.view.tag)
    }, delay)
    this.refreshReminders(delay)
  }

  /** Reloads the reminders (and to-dos) a moment after notes change. */
  refreshReminders(delay = 600): void {
    clearTimeout(this.remindersTimer)
    this.remindersTimer = setTimeout(async () => {
      const list = await api.listReminders().catch(() => null)
      if (list) this.reminders = list
    }, delay)
    this.refreshTodos(delay)
  }

  private todosTimer: ReturnType<typeof setTimeout> | undefined

  /** Reloads the To-dos list a moment after a note with a checklist changes. */
  refreshTodos(delay = 600): void {
    clearTimeout(this.todosTimer)
    this.todosTimer = setTimeout(async () => {
      const todos = await api.listTodos().catch(() => null)
      if (todos) this.todos = todos
    }, delay)
  }

  /**
   * Ticks a to-do from the To-dos list (a repeating one moves to its next
   * time). The open note is saved first, and shows the change after.
   */
  async tickTodo(t: Todo): Promise<boolean> {
    await this.flushEditor?.()
    const meta = await this.guard(api.tickTodo(t.id, t.line, t.text))
    if (meta === undefined) return false
    if (meta === null) {
      this.notify('That to-do changed meanwhile. The list is up to date now.')
    } else {
      this.upsert(meta)
      this.externalChanges = { ids: new Set([meta.id]), seq: this.externalChanges.seq + 1 }
    }
    this.refreshTodos(0)
    return meta !== null
  }

  /** A reminder notification was clicked (or tapped): open its note. */
  async openReminderNote(id: string): Promise<void> {
    let m = this.notes.get(id)
    if (!m) {
      const snap = await this.guard(api.listNotes())
      if (snap) this.applySnapshot(snap)
      m = this.notes.get(id)
    }
    if (!m) return this.notify('That note isn’t here any more.')
    this.settingsOpen = false
    this.paletteOpen = false
    this.menu = null
    if (!inView(m, this.view, this.tagIds, this.reminderIds, this.hiddenFolders)) {
      await this.leaveCurrentNote()
      this.view = this.homeView(m)
    }
    if (this.query) this.setQuery('')
    await this.selectNote(id)
  }

  /** The editor set a reminder with its picker: on a phone, make sure it can pop up (asked once per session). */
  reminderSet(): void {
    this.refreshReminders()
    if (this.info?.platform !== 'android' || !this.settings?.reminderNotifications || this.askedNotifications) return
    this.askedNotifications = true
    void this.ensureNotifications()
  }

  /**
   * Android: asks for the notification permission if it isn't granted (Android
   * 13+ shows its question at most twice); when notifications stay off, says
   * how to turn them on. Returns whether reminders can pop up.
   */
  async ensureNotifications(): Promise<boolean> {
    const p = await this.guard(api.reminderPermission(true))
    if (!p || p.granted) return !!p?.granted
    const open = await this.ask({
      title: 'Turn on notifications?',
      message:
        'Notifications are off for Notter on this phone, so your reminders can’t pop up. In the settings that open next, turn on “Allow notifications” for Notter.',
      confirm: 'Open Settings',
    })
    if (open !== null && p.canOpenSettings) await this.guard(api.openNotificationSettings())
    return false
  }

  private async loadTag(tag: string): Promise<void> {
    const ids = await this.guard(api.notesWithTag(tag))
    if (ids) this.tagIds = new Set(ids)
  }

  /** Opens the note a [[link]] points to, or offers to create it. */
  async openNoteLink(title: string): Promise<void> {
    const id = await this.guard(api.resolveLink(title))
    if (id) {
      const m = this.notes.get(id)
      if (m && !inView(m, this.view, this.tagIds, this.reminderIds, this.hiddenFolders)) {
        this.view = this.homeView(m)
        if (this.query) this.setQuery('')
      }
      await this.selectNote(id)
      return
    }
    const ok = await this.ask({
      title: `Create “${title}”?`,
      message: 'There is no note with this title yet.',
      confirm: 'Create Note',
    })
    if (ok === null) return
    await this.leaveCurrentNote()
    const folder = this.view.kind === 'folder' ? this.view.path : ''
    const meta = await this.guard(api.createNote(folder, `# ${title}\n\n`))
    if (!meta) return
    this.upsert(meta)
    if (this.view.kind === 'trash' || this.view.kind === 'tag' || this.view.kind === 'reminders' || this.view.kind === 'calendar' || this.view.kind === 'todos') this.view = { kind: 'all' }
    await this.selectNote(meta.id)
  }

  /**
   * Ctrl+Shift+F and "Search All Notes": the search box, searching every note
   * whichever folder or tag was open (the open note stays open).
   */
  async searchAllNotes(): Promise<void> {
    if (this.view.kind !== 'all') {
      const open = this.selectedId ? this.notes.get(this.selectedId) : undefined
      if (open && open.deleted == null) {
        this.clearMulti()
        this.view = { kind: 'all' }
        if (this.query) void this.runSearch(this.query)
      } else {
        await this.selectView({ kind: 'all' })
      }
    }
    if (this.narrow) this.pane = 'list'
    if (this.settings?.listCollapsed) void this.updateSettings({ listCollapsed: false })
    await tick()
    this.focusSearch?.()
  }

  async selectView(view: View): Promise<void> {
    this.clearMulti()
    if (view.kind === 'tag') await this.loadTag(view.tag)
    await this.leaveCurrentNote()
    this.view = view
    this.selectedId = null
    if (this.query) void this.runSearch(this.query)
    if (this.narrow) this.pane = 'list'
  }

  /** A click on a note in the list: plain, Ctrl/Cmd (add/remove) or Shift (range). */
  async clickNote(id: string, add: boolean, range: boolean): Promise<void> {
    if (range && (this.anchor ?? this.selectedId)) {
      const ids = this.orderedIds
      const from = ids.indexOf((this.anchor ?? this.selectedId)!)
      const to = ids.indexOf(id)
      if (from >= 0 && to >= 0) {
        const [a, b] = from < to ? [from, to] : [to, from]
        this.multi = new Set(ids.slice(a, b + 1))
        return
      }
    }
    if (add) {
      const next = new Set(this.multi.size ? this.multi : this.selectedId ? [this.selectedId] : [])
      if (next.has(id)) next.delete(id)
      else next.add(id)
      this.anchor = id
      if (next.size <= 1) {
        this.multi = new Set()
        const only = [...next][0]
        if (only) await this.selectNote(only)
      } else {
        this.multi = next
      }
      return
    }
    this.anchor = id
    await this.selectNote(id)
  }

  clearMulti(): void {
    if (this.multi.size) this.multi = new Set()
    this.selecting = false
  }

  /** Phones: "Select" on a note starts ticking notes, with this one ticked. */
  startSelecting(id: string): void {
    this.multi = new Set([id])
    this.selecting = true
  }

  /** Phones, while selecting: a tap ticks or unticks a note. */
  toggleSelected(id: string): void {
    const next = new Set(this.multi)
    if (next.has(id)) next.delete(id)
    else next.add(id)
    this.multi = next
  }

  /** Phones, while selecting: every note in the list, or none if they all are. */
  selectAllShown(): void {
    const ids = this.orderedIds
    this.multi = ids.length && ids.every((id) => this.multi.has(id)) ? new Set() : new Set(ids)
  }

  /** The notes a bulk action applies to: the multi-selection, else just `id`. */
  targetsFor(id: string): string[] {
    return this.multi.size > 1 && this.multi.has(id) ? [...this.multi] : [id]
  }

  async moveNotes(ids: string[], folder: string): Promise<void> {
    if (ids.length === 1) return this.moveNote(ids[0], folder)
    await this.flushEditor?.()
    let n = 0
    for (const id of ids) {
      const meta = await this.guard(api.moveNote(id, folder))
      if (meta) {
        this.upsert(meta)
        n++
      }
    }
    this.clearMulti()
    this.notify(`Moved ${n} notes to ${folder ? folderName(folder) : 'Notes'}`)
  }

  async pinNotes(ids: string[], pinned: boolean): Promise<void> {
    for (const id of ids) {
      const meta = await this.guard(api.setPinned(id, pinned))
      if (meta) this.upsert(meta)
    }
    this.clearMulti()
  }

  /** Moves to Recently Deleted, or (already there) deletes permanently after asking. */
  async deleteNotes(ids: string[]): Promise<void> {
    if (ids.length === 1) return this.deleteNote(ids[0])
    const inTrash = ids.every((id) => this.notes.get(id)?.deleted != null)
    if (inTrash) {
      const ok = await this.ask({
        title: `Delete ${ids.length} notes permanently?`,
        message: "They will be deleted immediately. This can't be undone.",
        confirm: 'Delete',
        danger: true,
      })
      if (ok === null) return
    }
    await this.flushEditor?.()
    for (const id of ids) {
      if (inTrash) {
        if (await this.guard(api.purgeNote(id).then(() => true))) this.remove(id)
      } else {
        const meta = await this.guard(api.trashNote(id))
        if (meta) this.upsert(meta)
      }
    }
    if (this.selectedId && ids.includes(this.selectedId)) this.selectedId = null
    this.clearMulti()
    this.notify(inTrash ? `Deleted ${ids.length} notes` : `Moved ${ids.length} notes to Recently Deleted`)
  }

  async restoreNotes(ids: string[]): Promise<void> {
    if (ids.length === 1) return this.restoreNote(ids[0])
    for (const id of ids) {
      const meta = await this.guard(api.restoreNote(id))
      if (meta) this.upsert(meta)
    }
    const snap = await this.guard(api.listNotes())
    if (snap) this.applyLocal(snap)
    this.clearMulti()
    this.notify(`Restored ${ids.length} notes`)
  }

  async selectNote(id: string | null): Promise<void> {
    this.clearMulti()
    if (id && this.query.trim()) this.rememberSearch(this.query)
    if (id === this.selectedId) {
      if (this.narrow && id) this.pane = 'editor'
      return
    }
    await this.leaveCurrentNote()
    this.selectedId = id
    this.findOpen = false
    if (this.narrow && id) this.pane = 'editor'
  }

  /** Saves pending edits and drops a brand-new note that was left empty. */
  private async leaveCurrentNote(): Promise<void> {
    await this.flushEditor?.()
    const cur = this.selected
    if (cur && this.createdHere.has(cur.id) && !cur.title && !cur.preview && cur.deleted == null) {
      this.createdHere.delete(cur.id)
      await this.guard(api.purgeNote(cur.id))
      this.remove(cur.id)
    }
  }

  /**
   * Phone or narrow window: from the open note back to the list (the "Notes"
   * button, Back, Esc Esc). A new note left empty is dropped, as on a computer
   * when another note is opened.
   */
  async backToList(): Promise<void> {
    this.findOpen = false
    await this.leaveCurrentNote()
    this.pane = 'list'
  }

  /** The note Esc Esc closed last: the list's arrow keys go on from there. */
  closedId: string | null = null

  /**
   * Closes the open note (Esc twice): back to the list on a phone or in a narrow
   * window, otherwise no note is open and the list shows again.
   */
  async closeNote(): Promise<void> {
    const id = this.selectedId
    if (!id) return
    this.findOpen = false
    if (this.narrow) {
      // Like the "Notes" back button.
      await this.backToList()
      return
    }
    await this.leaveCurrentNote()
    if (this.selectedId !== id) return
    this.selectedId = null
    this.closedId = id
    if (this.settings?.listCollapsed) void this.updateSettings({ listCollapsed: false })
  }

  moveSelection(delta: number): void {
    const ids = this.orderedIds
    if (!ids.length) return
    const at = this.selectedId ?? this.closedId
    const i = at ? ids.indexOf(at) : -1
    const next = ids[Math.min(ids.length - 1, Math.max(0, i + delta))]
    void this.selectNote(next)
  }

  // -- search ----------------------------------------------------------------------

  setQuery(q: string): void {
    this.query = q
    void this.runSearch(q)
  }

  /** The search box's ☆: keeps the search in the sidebar, or takes it out again. */
  async toggleSavedSearch(q: string): Promise<void> {
    const query = q.trim()
    if (!query) return
    const saved = this.settings?.savedSearches ?? []
    const next = saved.includes(query) ? saved.filter((s) => s !== query) : [...saved, query]
    await this.updateSettings({ savedSearches: next })
  }

  /** A saved search in the sidebar: search every note for it. */
  async runSavedSearch(q: string): Promise<void> {
    if (this.view.kind !== 'all') await this.selectView({ kind: 'all' })
    this.setQuery(q)
    if (this.narrow) this.pane = 'list'
  }

  /** The words of the search (without filters like in:Work), for highlighting. */
  searchText = $derived(parseQuery(this.query).text)
  recentSearches = $state<string[]>(loadRecent())

  private async runSearch(q: string): Promise<void> {
    const seq = ++this.searchSeq
    if (!q.trim()) {
      this.hits = null
      return
    }
    const { text, filters } = parseQuery(q)
    const ctx = filters.length
      ? await this.filterContext(filters.filter((f) => f.kind === 'tag').map((f) => f.tag))
      : null
    const keep = (m: NoteMeta) => !ctx || matchesFilters(m, filters, ctx)
    let hits: SearchHit[] | undefined
    if (text.trim()) {
      // Smart search only ranks the notes that can be shown here (the open folder or
      // tag, and the filters), so similar notes elsewhere don't crowd them out.
      const view = this.view
      const only =
        view.kind === 'all' && !ctx
          ? undefined
          : [...this.notes.values()]
              .filter((m) => inView(m, view, this.tagIds, this.reminderIds) && keep(m))
              .map((m) => m.id)
      const smart = this.smart?.ready && text.trim().length >= 3 && only?.length !== 0
      // Words first; smart search (if installed) adds notes with a similar meaning.
      const [words, meaning] = await Promise.all([
        this.guard(api.search(text)),
        smart ? api.smartSearch(text, 30, only).catch(() => []) : Promise.resolve([]),
      ])
      hits = words
      if (hits && meaning.length) {
        const seen = new Set(hits.map((h) => h.id))
        hits = [...hits, ...meaning.filter((m) => !seen.has(m.id)).map((m) => ({ id: m.id, titleMatch: false, snippet: null, meaning: true }))]
      }
    } else {
      // Only filters: every note, newest first, then filtered.
      hits = [...this.notes.values()]
        .sort((a, b) => b.updated - a.updated)
        .map((m) => ({ id: m.id, titleMatch: false, snippet: null }))
    }
    if (!hits) return
    if (ctx) {
      hits = hits.filter((h) => {
        const m = this.notes.get(h.id)
        return !!m && keep(m)
      })
    }
    if (seq === this.searchSeq) this.hits = hits
  }

  /** Data the filters need beyond the note list: notes having each #tag, and content markers. */
  protected async filterContext(tags: string[]): Promise<FilterContext> {
    const tagged = new Map<string, Set<string>>()
    await Promise.all(
      tags.map(async (t) => tagged.set(t, new Set((await api.notesWithTag(t).catch(() => [])) as string[]))),
    )
    const bits: Record<string, number> = { checklist: 1, todo: 2, image: 4, link: 8, attachment: 16, reminder: HAS_REMINDER }
    return {
      tagged: (t) => tagged.get(t),
      has: (id, what) => {
        const m = this.notes.get(id)
        return m ? (m.flags & (bits[what] ?? 0)) !== 0 : undefined
      },
    }
  }

  /** Remembers a search that led somewhere (shown under the search box). */
  rememberSearch(q: string): void {
    const t = q.trim()
    if (!t) return
    this.recentSearches = [t, ...this.recentSearches.filter((x) => x !== t)].slice(0, 8)
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify(this.recentSearches))
    } catch {
      /* storage unavailable */
    }
  }

  clearRecentSearches(): void {
    this.recentSearches = []
    try {
      localStorage.removeItem(RECENT_KEY)
    } catch {
      /* storage unavailable */
    }
  }

  // -- notes -------------------------------------------------------------------------

  async newNote(): Promise<void> {
    const folder = this.view.kind === 'folder' ? this.view.path : ''
    // "Template for New Notes…" was set for this folder.
    const template = folderTemplate(this.notes, this.settings, folder)
    if (template) return this.newNoteFromTemplate(template.id, folder)
    await this.leaveCurrentNote()
    if (this.view.kind === 'trash' || this.view.kind === 'tag' || this.view.kind === 'reminders' || this.view.kind === 'calendar' || this.view.kind === 'todos') this.view = { kind: 'all' }
    if (this.query) this.setQuery('')
    const meta = await this.guard(api.createNote(folder, ''))
    if (!meta) return
    this.createdHere.add(meta.id)
    this.upsert(meta)
    this.selectedId = meta.id
    if (this.narrow) this.pane = 'editor'
  }

  /** Placeholder formats for templates: the same as for snippets. */
  private templateOptions() {
    return { dateFormat: this.settings?.dateFormat || 'D MMM YYYY', timeFormat: this.settings?.timeFormat || 'HH:mm' }
  }

  /** A new note in `folder` (default: the open folder) with the text of the template note `templateId`. */
  async newNoteFromTemplate(templateId: string, folder = this.view.kind === 'folder' ? this.view.path : ''): Promise<void> {
    await this.leaveCurrentNote()
    const template = await this.guard(api.readNote(templateId))
    if (!template) return
    const filled = fillTemplate(relinkAttachments(template.body, template.folder, folder), this.templateOptions())
    const meta = await this.guard(api.createNote(folder, filled.markdown))
    if (!meta) return
    this.upsert(meta)
    await this.openCreated(meta, filled.caret)
  }

  /** Shows a note just made (from a template, or today's note), its caret where the template says. */
  private async openCreated(meta: NoteMeta, caret: TemplateCaret): Promise<void> {
    if (this.query) this.setQuery('')
    if (!inView(meta, this.view, this.tagIds, undefined, this.hiddenFolders)) {
      this.clearMulti()
      this.view = meta.folder ? { kind: 'folder', path: meta.folder } : { kind: 'all' }
    }
    this.pendingCaret = { id: meta.id, caret }
    await this.selectNote(meta.id)
    if (this.narrow) this.pane = 'editor'
  }

  /** For the editor pane, once note `id` is open: where its caret goes (once), if it was just made from a template. */
  takeCaret(id: string): TemplateCaret | null {
    const p = this.pendingCaret
    if (!p || p.id !== id) return null
    this.pendingCaret = null
    return p.caret
  }

  /**
   * The folder `path` ("Journal/Daily"), made if it isn't there yet (an
   * existing folder with another case counts). Returns its path, or null if it
   * couldn't be made.
   */
  async ensureFolder(path: string): Promise<string | null> {
    let parent = ''
    for (const name of path.split('/').filter(Boolean)) {
      const want = parent ? `${parent}/${name}` : name
      const existing = this.folders.find((f) => f.toLowerCase() === want.toLowerCase())
      if (existing) {
        parent = existing
        continue
      }
      const before = new Set(this.folders)
      const snap = await this.guard(api.createFolder(parent, name))
      if (!snap) return null
      this.applyLocal(snap)
      parent = snap.folders.find((f) => !before.has(f)) ?? want
    }
    return parent
  }

  private makingDaily = false

  /** Ctrl/⌘+D, "Today's Note": opens today's daily note, or makes it (from the daily template, if one is set). */
  async openDailyNote(): Promise<void> {
    // Pressed twice quickly: one note, not two.
    if (this.makingDaily) return
    this.makingDaily = true
    try {
      await this.openOrMakeDailyNote()
    } finally {
      this.makingDaily = false
    }
  }

  private async openOrMakeDailyNote(): Promise<void> {
    const s = this.settings
    const title = dailyTitle(new Date(), s)
    const wanted = dailyFolder(s)
    const folder = this.folders.find((f) => f.toLowerCase() === wanted.toLowerCase()) ?? wanted
    const existing = findDailyNote(this.notes.values(), folder, title)
    if (existing) {
      this.settingsOpen = false
      if (this.query) this.setQuery('')
      if (!inView(existing, this.view, this.tagIds, undefined, this.hiddenFolders))
        await this.selectView({ kind: 'folder', path: existing.folder })
      await this.selectNote(existing.id)
      return
    }
    await this.leaveCurrentNote()
    const path = await this.ensureFolder(folder)
    if (path === null) return
    let template = ''
    const t = s?.dailyTemplate ? this.notes.get(s.dailyTemplate) : undefined
    if (t && t.deleted == null && !t.locked) {
      const doc = await this.guard(api.readNote(t.id))
      if (doc) template = relinkAttachments(doc.body, doc.folder, path)
    }
    const filled = fillTemplate(template, { ...this.templateOptions(), title, replaceTitle: true })
    const meta = await this.guard(api.createNote(path, filled.markdown))
    if (!meta) return
    this.upsert(meta)
    this.settingsOpen = false
    await this.openCreated(meta, filled.caret)
  }

  /** "Word Count" (••• menu): counts the open note, and the selection if there is one. */
  showWordCount(): void {
    const ed = this.activeEditor
    const note = this.selected
    if (!ed || !note) return
    const selection = ed.textBlocks(true)
    this.wordCount = {
      title: note.title || 'New Note',
      note: textStats(ed.textBlocks() ?? []),
      selection: selection ? textStats(selection) : null,
    }
  }

  async duplicateNote(id: string): Promise<void> {
    await this.flushEditor?.()
    const meta = await this.guard(api.duplicateNote(id))
    if (!meta) return
    this.upsert(meta)
    await this.selectNote(meta.id)
    this.notify('Duplicated')
  }

  // -- locked notes -------------------------------------------------------------------

  askPassword(req: Omit<PasswordRequest, 'resolve'>): Promise<boolean> {
    return new Promise((resolve) => {
      this.passwordDialog = { ...req, resolve }
    })
  }

  private async attempt(f: () => Promise<unknown>): Promise<string | null> {
    try {
      await f()
      return null
    } catch (e) {
      return e instanceof Error ? e.message : String(e)
    }
  }

  /** Locks a note, creating the password first if there isn't one yet. */
  async lockNote(id: string): Promise<void> {
    await this.flushEditor?.()
    const st = await this.guard(api.lockStatus())
    if (!st) return
    this.lockStatus = st
    const lock = async (password?: string) => {
      const meta = await api.lockNote(id, password)
      this.upsert(meta)
      this.lockStatus = await api.lockStatus()
      // Its pictures and files are encrypted now: the editor loads the new links.
      this.reopenNote?.(id)
    }
    let ok = true
    if (!st.hasPassword) {
      ok = await this.askPassword({
        mode: 'create',
        title: 'Create a Password',
        message: 'One password protects all your locked notes. You only need to set it up once.',
        confirm: 'Lock Note',
        submit: ({ password, hint }) =>
          this.attempt(async () => {
            this.lockStatus = await api.setLockPassword(password, hint)
            await lock()
          }),
      })
    } else if (!st.unlocked) {
      ok = await this.askPassword({
        mode: 'enter',
        title: 'Lock Note',
        message: 'Enter the password for locked notes.',
        hint: st.hint,
        confirm: 'Lock Note',
        submit: ({ password }) => this.attempt(() => lock(password)),
      })
    } else {
      const err = await this.attempt(() => lock())
      if (err) return this.showError(err)
    }
    if (ok) this.notify('Note locked. It stays open until you lock again or leave it for 15 minutes.')
  }

  async removeLock(id: string): Promise<void> {
    await this.flushEditor?.()
    const st = this.lockStatus
    const remove = async (password?: string) => {
      this.upsert(await api.removeNoteLock(id, password))
      this.reopenNote?.(id)
    }
    if (st?.unlocked) {
      const err = await this.attempt(() => remove())
      if (!err) return this.notify('Lock removed')
      if (!/password/i.test(err)) return this.showError(err)
    }
    const ok = await this.askPassword({
      mode: 'enter',
      title: 'Remove Lock',
      message: 'Enter the password to turn this back into a normal note.',
      hint: st?.hint,
      confirm: 'Remove Lock',
      submit: ({ password }) => this.attempt(() => remove(password)),
    })
    if (ok) this.notify('Lock removed')
  }

  /** "Lock Now": closes every open locked note. */
  async lockNow(): Promise<void> {
    await this.flushEditor?.()
    const st = await this.guard(api.lockSession())
    if (st) this.lockStatus = st
  }

  async changeLockPassword(): Promise<void> {
    let result = ''
    const ok = await this.askPassword({
      mode: 'change',
      title: 'Change Password',
      message: 'All locked notes are re-encrypted with the new password.',
      confirm: 'Change',
      submit: ({ password, newPassword, hint }) =>
        this.attempt(async () => {
          const r = await api.changeLockPassword(password, newPassword, hint)
          this.lockStatus = await api.lockStatus()
          result = r.skipped.length
            ? `Password changed for ${r.reencrypted} notes. ${r.skipped.length} note(s) use a different, older password and were left as they were.`
            : `Password changed for ${r.reencrypted} note${r.reencrypted === 1 ? '' : 's'}.`
        }),
    })
    if (!ok) return
    // Fingerprint unlock kept the old password: it's turned off, to be turned
    // on again with the new one.
    if (this.info?.platform === 'android') {
      const bio = await api.biometricStatus().catch(() => null)
      if (bio?.enabled) {
        await api.biometricDisable().catch(() => {})
        result += ' Fingerprint unlock was turned off: turn it on again in Settings → Locked Notes with the new password.'
      }
    }
    this.notify(result)
  }

  async togglePin(id: string): Promise<void> {
    const m = this.notes.get(id)
    if (!m) return
    const meta = await this.guard(api.setPinned(id, !m.pinned))
    if (meta) this.upsert(meta)
  }

  /** Moves to Recently Deleted, or deletes permanently when already there. */
  async deleteNote(id: string): Promise<void> {
    const m = this.notes.get(id)
    if (!m) return
    const ids = this.orderedIds
    const nextId = ids[ids.indexOf(id) + 1] ?? ids[ids.indexOf(id) - 1] ?? null
    if (m.deleted != null) {
      const ok = await this.ask({
        title: 'Delete permanently?',
        message: `"${m.title || 'New Note'}" will be deleted immediately. This can't be undone.`,
        confirm: 'Delete',
        danger: true,
      })
      if (ok === null) return
      if (this.selectedId === id) this.selectedId = null
      await this.guard(api.purgeNote(id))
      this.remove(id)
    } else {
      await this.flushEditor?.()
      const meta = await this.guard(api.trashNote(id))
      if (!meta) return
      this.createdHere.delete(id)
      this.upsert(meta)
      this.notify('Moved to Recently Deleted')
    }
    if (this.selectedId === id || this.selectedId === null) {
      this.selectedId = this.narrow ? null : nextId
    }
  }

  async restoreNote(id: string): Promise<void> {
    const meta = await this.guard(api.restoreNote(id))
    if (!meta) return
    this.upsert(meta)
    if (meta.folder && !this.folders.includes(meta.folder)) {
      const snap = await this.guard(api.listNotes())
      if (snap) this.applyLocal(snap)
    }
    this.notify(`Restored to ${meta.folder ? folderName(meta.folder) : 'Notes'}`)
  }

  async emptyTrash(): Promise<void> {
    const ok = await this.ask({
      title: 'Empty Recently Deleted?',
      message: `${this.counts.trash} notes will be deleted immediately. This can't be undone.`,
      confirm: 'Delete All',
      danger: true,
    })
    if (ok === null) return
    const ids = await this.guard(api.emptyTrash())
    if (!ids) return
    const next = new Map(this.notes)
    ids.forEach((i) => next.delete(i))
    this.notes = next
    if (this.selectedId && !next.has(this.selectedId)) this.selectedId = null
    ids.forEach((i) => this.news.gone(i))
  }

  async moveNote(id: string, folder: string): Promise<void> {
    await this.flushEditor?.()
    const meta = await this.guard(api.moveNote(id, folder))
    if (meta) {
      this.upsert(meta)
      this.notify(`Moved to ${folder ? folderName(folder) : 'Notes'}`)
    }
  }

  /** Notes in the Archive folder (or a folder inside it). */
  isArchived(m: NoteMeta): boolean {
    return m.folder.toLowerCase() === 'archive' || m.folder.toLowerCase().startsWith('archive/')
  }

  /**
   * ••• → Archive: moves the note to the Archive folder (made the first
   * time), which is kept out of All Notes (Hide from All Notes, synced).
   */
  async archiveNote(id: string): Promise<void> {
    await this.flushEditor?.()
    let folder = this.folders.find((f) => f.toLowerCase() === 'archive')
    if (!folder) {
      const snap = await this.guard(api.createFolder('', 'Archive'))
      if (!snap) return
      this.applyLocal(snap)
      folder = snap.folders.find((f) => f.toLowerCase() === 'archive') ?? 'Archive'
    }
    if (!hiddenBy(this.hiddenFolders, folder)) {
      const snap = await this.guard(api.setFolderHidden(folder, true))
      if (snap) this.applyLocal(snap)
    }
    const meta = await this.guard(api.moveNote(id, folder))
    if (!meta) return
    this.upsert(meta)
    this.notify('Archived: it’s in the Archive folder, out of All Notes and the To-dos (its reminders still go off).')
  }

  /** ••• → Move Out of Archive: back to Notes (the top level). */
  async unarchiveNote(id: string): Promise<void> {
    await this.moveNote(id, '')
  }

  async setNoteMath(id: string, math: boolean | null): Promise<void> {
    const meta = await this.guard(api.setNoteMath(id, math))
    if (meta) this.upsert(meta)
  }

  // -- folders ---------------------------------------------------------------------

  async newFolder(parent = ''): Promise<void> {
    const name = await this.ask({
      title: parent ? `New folder in “${folderName(parent)}”` : 'New Folder',
      input: 'New Folder',
      placeholder: 'Folder name',
      confirm: 'Create',
    })
    if (!name?.trim()) return
    const before = new Set(this.folders)
    const snap = await this.guard(api.createFolder(parent, name.trim()))
    if (!snap) return
    this.applyLocal(snap)
    const created = snap.folders.find((f) => !before.has(f))
    if (created) void this.selectView({ kind: 'folder', path: created })
  }

  folderColor(path: string): string | null {
    return this.folderColors[path] ?? null
  }

  /** Hides a folder's notes (and its subfolders') from All Notes, or shows them again. */
  async setFolderHidden(path: string, hidden: boolean): Promise<void> {
    const snap = await this.guard(api.setFolderHidden(path, hidden))
    if (!snap) return
    this.applyLocal(snap)
    const name = folderName(path)
    this.notify(hidden ? `Notes in “${name}” aren’t shown in All Notes now.` : `Notes in “${name}” are shown in All Notes again.`)
  }

  /** Where to show a note that isn't in the open list. */
  private homeView(m: NoteMeta): View {
    if (m.deleted != null) return { kind: 'trash' }
    if (this.hiddenFolders.size && hiddenBy(this.hiddenFolders, m.folder)) return { kind: 'folder', path: m.folder }
    return { kind: 'all' }
  }

  async setFolderColor(path: string, color: string | null): Promise<void> {
    const snap = await this.guard(api.setFolderColor(path, color))
    if (snap) this.applyLocal(snap)
  }

  isFavorite(path: string): boolean {
    return this.settings?.favoriteFolders?.includes(path) ?? false
  }

  toggleFavorite(path: string): void {
    const favs = this.settings?.favoriteFolders ?? []
    void this.updateSettings({ favoriteFolders: favs.includes(path) ? favs.filter((f) => f !== path) : [...favs, path] })
  }

  /** Favourites and per-folder templates (this device's settings) follow a folder
   *  (and its subfolders) when it's renamed or moved, and go away when it's
   *  deleted (to = null). So do the daily notes and templates folders (not
   *  deleted with it). Folder colours are kept with the notes and follow by
   *  themselves. */
  private moveFolderSettings(from: string, to: string | null): void {
    const inside = (path: string) => path === from || path.startsWith(from + '/')
    const moved = (path: string) => (to === null ? null : to + path.slice(from.length))
    const patch: Record<string, unknown> = {}
    const favs = this.settings?.favoriteFolders ?? []
    if (favs.some(inside)) {
      patch.favoriteFolders = favs.flatMap((f) => (inside(f) ? (moved(f) === null ? [] : [moved(f) as string]) : [f]))
    }
    if (this.settings) Object.assign(patch, templateSettingsAfterFolderMove(this.settings, from, to))
    if (Object.keys(patch).length) void this.updateSettings(patch)
  }

  async renameFolder(path: string): Promise<void> {
    const name = await this.ask({
      title: 'Rename Folder',
      input: folderName(path),
      placeholder: 'Folder name',
      confirm: 'Rename',
    })
    if (!name?.trim() || name.trim() === folderName(path)) return
    await this.flushEditor?.()
    const before = new Set(this.folders)
    const snap = await this.guard(api.renameFolder(path, name.trim()))
    if (!snap) return
    const renamed = snap.folders.find((f) => !before.has(f) && f.split('/').length === path.split('/').length)
    const wasViewing = this.view.kind === 'folder' && this.view.path === path
    this.applyLocal(snap)
    if (renamed) this.moveFolderSettings(path, renamed)
    if (wasViewing && renamed) this.view = { kind: 'folder', path: renamed }
  }

  async moveFolder(path: string, parent: string): Promise<void> {
    await this.flushEditor?.()
    const before = new Set(this.folders)
    const snap = await this.guard(api.moveFolder(path, parent))
    if (!snap) return
    const depth = (parent ? parent.split('/').length : 0) + 1
    const moved = snap.folders.find((f) => !before.has(f) && f.split('/').length === depth)
    const v = this.view
    this.applyLocal(snap)
    if (moved) {
      this.moveFolderSettings(path, moved)
      // Viewing the moved folder (or one inside it): keep showing it.
      if (v.kind === 'folder' && (v.path === path || v.path.startsWith(path + '/')))
        this.view = { kind: 'folder', path: moved + v.path.slice(path.length) }
    }
  }

  async deleteFolder(path: string): Promise<void> {
    const count = [...this.notes.values()].filter(
      (m) => m.deleted == null && (m.folder === path || m.folder.startsWith(path + '/')),
    ).length
    const ok = await this.ask({
      title: `Delete “${folderName(path)}”?`,
      message: count
        ? `The folder and its subfolders will be removed. Its ${count} note${count === 1 ? '' : 's'} will move to Recently Deleted.`
        : 'The folder will be removed.',
      confirm: 'Delete Folder',
      danger: true,
    })
    if (ok === null) return
    await this.flushEditor?.()
    const snap = await this.guard(api.deleteFolder(path))
    if (snap) {
      this.moveFolderSettings(path, null)
      if (this.view.kind === 'folder' && (this.view.path === path || this.view.path.startsWith(path + '/')))
        this.view = { kind: 'all' }
      this.applyLocal(snap)
    }
  }

  // -- settings ----------------------------------------------------------------------

  async updateSettings(patch: Partial<Settings> | Record<string, unknown>): Promise<void> {
    const s = await this.guard(api.updateSettings(patch))
    if (s) {
      this.settings = s
      this.news.setting(s)
    }
  }
}

export const store = new Store()
