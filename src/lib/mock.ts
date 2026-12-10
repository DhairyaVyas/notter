// In-memory stand-in for the Rust backend, used only when the UI runs in a
// normal browser (development and UI tests). Never shipped in the real app.

import type {
  BackgroundStatus,
  Bootstrap,
  CaptureInit,
  CaptureStatus,
  Changes,
  DeletedNoteWithHistory,
  LockStatus,
  NoteDoc,
  NoteMeta,
  NoteVersion,
  Reencrypted,
  SearchHit,
  Settings,
  Snapshot,
  VersionDoc,
  VersionReason,
  ZipSummary,
} from './api'
import type { Backlink, BackgroundSyncStatus, NotificationPermission, OutgoingLink, Reminder, TagCount, Todo } from './api'
import { BREAK, isLinkableTitle, scanText, tagKey, titleKey as noteLinkKey, type TextLink } from './editor/linkscan'
import { formatDate } from './editor/dateformat'
import { DEFAULT_HOUR, nextTime, nextTimeAfter, parseDue, reminderText, repeatText, scanWhen, type WhenMark } from './editor/whenscan'
import { fileNameOf } from './csv'
import { MIN_PASSWORD } from './locked'
import { withoutImageSize } from './editor/markdown/imagesize'

const DAY = 86_400_000
const now = Date.now()

const settings: Settings = {
  notesFolder: '/mock/Notes',
  accent: '#d9772b',
  theme: 'system',
  mathEnabled: true,
  currencyEnabled: true,
  deviceName: 'Browser',
  sidebarCollapsed: false,
  listCollapsed: false,
  sidebarWidth: 230,
  listWidth: 320,
  sync: {
    provider: 'none',
    s3Endpoint: '',
    s3Bucket: '',
    s3Region: 'auto',
    s3AccessKey: '',
    s3Prefix: '',
    webdavUrl: '',
    webdavUsername: '',
    encryption: false,
  },
  sortBy: 'updated',
  sortReverse: false,
  groupByDate: true,
  selectAll: 'progressive',
  linkTitles: true,
  smartDates: true,
  savedSearches: [],
  autoBackup: false,
  outlineVisible: false,
  toolbar: 'simple',
  outlineSide: 'right',
  dateFormat: 'D MMM YYYY',
  timeFormat: 'HH:mm',
  weekStartsOn: 1,
  snippets: [{ trigger: 'meeting', text: '## Meeting – {date}\n\n**Attendees:** \n\n**Notes**\n\n- {cursor}\n\n**Action items**\n\n- [ ] ' }],
  aiAllowEdits: false,
  showNotePath: true,
  listFolderLabels: 'auto',
  noteFontSize: 16,
  noteFont: 'system',
  noteWidth: 'normal',
  zoom: 1,
  favoriteFolders: [],
  captureShortcut: 'CmdOrCtrl+Alt+N',
  captureEnabled: true,
  captureFolder: '',
  keepRunning: true,
  openAtLogin: false,
  dailyFolder: 'Daily',
  dailyTitleFormat: 'dddd, D MMMM YYYY',
  dailyTemplate: '',
  templatesFolder: 'Templates',
  folderTemplates: {},
  reminderNotifications: true,
  countdownNotifications: true,
}

/** Like the Rust side: nested objects merge, null removes a key. */
function mergePatch(target: Record<string, unknown>, patch: Record<string, unknown>): void {
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) delete target[k]
    else if (v && typeof v === 'object' && !Array.isArray(v) && target[k] && typeof target[k] === 'object' && !Array.isArray(target[k]))
      mergePatch(target[k] as Record<string, unknown>, v as Record<string, unknown>)
    else target[k] = v
  }
}

let folders = ['Personal', 'Recipes', 'Templates', 'Work', 'Work/Meetings']
let folderColors: Record<string, string> = {}
/** Colours follow a renamed or moved folder and go with a deleted one (to = null). */
function colorsFollow(from: string, to: string | null): void {
  const next: Record<string, string> = {}
  for (const [p, c] of Object.entries(folderColors)) {
    if (p !== from && !p.startsWith(from + '/')) next[p] = c
    else if (to !== null) next[to + p.slice(from.length)] = c
  }
  folderColors = next
  hiddenFolders = new Set(
    [...hiddenFolders].flatMap((p) =>
      p !== from && !p.startsWith(from + '/') ? [p] : to !== null ? [to + p.slice(from.length)] : [],
    ),
  )
}
let hiddenFolders = new Set<string>()
const bodies = new Map<string, string>()
const notes = new Map<string, NoteMeta>()
let seq = 0

function id(): string {
  return `MOCK${(seq++).toString().padStart(22, '0')}`
}

function strip(line: string): string {
  return line
    .replace(/^\s*(#{1,6}\s+|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+|>\s*)/, '')
    .replace(/[*_~`]|<\/?u>/g, '')
    .replace(/(!?)\[([^\]]*)\]\([^)]*\)/g, (_m, image: string, text: string) => (image ? withoutImageSize(text) : text))
    .trim()
}

function derive(body: string): { title: string; preview: string; flags: number } {
  const lines = body.split('\n').map(strip).filter(Boolean)
  // Previews show [[links]] as their text, like the Rust side.
  const shown = showLinks(body).split('\n').map(strip).filter(Boolean)
  return { title: lines[0] ?? '', preview: shown.slice(1).join(' ').slice(0, 160), flags: contentFlags(body) }
}

/** Same markers as note::flags in Rust (has:checklist/todo/image/link/attachment/reminder). */
function contentFlags(body: string): number {
  let f = 0
  if (bodyReminders(body).some((r) => !r.done)) f |= 32
  if (/^\s*[-*+] \[[ xX]\]/m.test(body)) f |= 1
  if (/^\s*[-*+] \[ \]/m.test(body)) f |= 2
  if (/!\[[^\]]*\]\(/.test(body)) f |= 4
  if (/https?:\/\/|www\./.test(body)) f |= 8
  if (/(?<!!)\[[^\]]*\]\([^)]*_attachments\//.test(body)) f |= 16
  return f
}

/** `[[Title|shown]]` -> `shown`, `[[Title]]` -> `Title`. */
function showLinks(md: string): string {
  return md.replace(/\[\[([^[\]\n|]+)(?:\|([^[\]\n]*))?\]\]/g, (_m, t: string, a?: string) => (a?.trim() || t).trim().replace(/\s+/g, ' '))
}

function add(folder: string, body: string, ageDays: number, pinned = false): NoteMeta {
  const t = now - ageDays * DAY
  const meta: NoteMeta = {
    id: id(),
    path: `${folder ? folder + '/' : ''}${derive(body).title || 'New Note'}.md`,
    folder,
    ...derive(body),
    created: t,
    updated: t,
    pinned,
    deleted: null,
    math: null,
    locked: false,
  }
  notes.set(meta.id, meta)
  bodies.set(meta.id, body)
  return meta
}

const welcome = add('', '# Welcome to Notter\n\nNotes are plain Markdown files in a folder you choose.\n\n- [x] Write a note\n- [ ] Try math: 2 + 2 =\n', 0, true)
const budget = add('Personal', '# Budget\n\nrent = 1450\nfood = 600\nrent + food =\n\n15% of 80 =\n5 km to miles =\n', 0.1)
add('Recipes', '# Crème brûlée\n\n* 4 egg yolks\n* 500 ml cream\n* vanilla\n\nBake at 150 °C for 40 minutes.\n', 2)
add('Work/Meetings', '# Weekly sync\n\n## Agenda\n\n1. Roadmap\n2. Hiring\n\n| Owner | Task |\n| --- | --- |\n| Ana | Draft plan |\n', 5)
add('Work', '# Project ideas\n\n- Faster search\n- Calm design\n\nLast quarter: [sales.csv](../_attachments/sales.csv)\n\n**Bold**, *italic*, <u>underline</u> and ~~strike~~.\n', 12)
add('', '# Groceries\n\n- [ ] Milk\n- [ ] Eggs\n- [x] Coffee\n', 20)
add('Personal', '# Trip to Lisbon\n\nVisit the Musée-like tiles museum, eat pastéis de nata.\n', 45)
add('', '# Reading list\n\n* Thinking, Fast and Slow\n* The Pragmatic Programmer\n', 75)
add('', '# Old idea\n\nSomething from last year.\n', 400)
add('Templates', '# Meeting {date}\n\n**Attendees:** \n\n## Notes\n\n- {cursor}\n\n## Action items\n\n- [ ] \n', 60)
add('Templates', '# Daily\n\n## Plan for {date}\n\n- [ ] {cursor}\n\n## Journal\n\n&nbsp;\n', 60)
const fillers = Number(new URLSearchParams(globalThis.location?.search ?? '').get('n') ?? 40)
for (let i = 0; i < fillers; i++) add(i % 2 ? 'Work' : '', `# Note ${i + 1}\n\nFiller text number ${i + 1} for scrolling.\n`, 30 + (i * 800) / fillers)

// ---- version history ---------------------------------------------------------
// The same rules as the Rust side (crates/notter-core/src/history.rs), simplified:
// edits keep one version per 10 minutes (updated as you type, so the newest is the
// current text), sync/restore/delete keep the text from just before, locking a note
// drops its plain versions, and nothing is kept twice in a row.

const EDIT_WINDOW = 10 * 60_000
interface MockVersion {
  ts: number
  /** When this version started (the 10-minute window). */
  taken: number
  reason: VersionReason
  title: string
  folder: string
  /** What the file holds (fake-encrypted for locked notes). */
  body: string
  locked: boolean
  /** The decrypted text of a locked version. */
  plain?: string
}
type NoteState = Omit<MockVersion, 'ts' | 'taken' | 'reason'>
/** id -> versions, newest first. */
const history = new Map<string, MockVersion[]>()
/** id -> when it was deleted permanently (while it still has versions). */
const gone = new Map<string, number>()

function stateOf(id: string): NoteState {
  const m = get(id)
  return { title: m.title, folder: m.folder, body: bodies.get(id) ?? '', locked: m.locked, plain: secrets.get(id) }
}

function addVersion(id: string, s: NoteState, reason: VersionReason, now = Date.now()): void {
  const list = history.get(id) ?? []
  const ts = Math.max(now, (list[0]?.ts ?? -Infinity) + 1)
  list.unshift({ ...s, ts, taken: now, reason })
  history.set(id, list.slice(0, 200))
  gone.delete(id)
}

/** Sync, restore or delete is about to change the note: keep its text. */
function keepBefore(id: string, reason: VersionReason): void {
  const s = stateOf(id)
  if (history.get(id)?.[0]?.body !== s.body) addVersion(id, s, reason)
}

function forgetPlainVersions(id: string): void {
  const list = history.get(id)
  if (list) history.set(id, list.filter((v) => v.locked))
}

/** An edit just changed the note from `before` to what it is now. */
function recordEdit(id: string, before: NoteState): void {
  const now = Date.now()
  const after = stateOf(id)
  if (after.locked) forgetPlainVersions(id)
  const newest = history.get(id)?.[0]
  if (newest?.body === after.body) return
  if (newest && newest.reason === 'edit' && now - newest.taken < EDIT_WINDOW && newest.body === before.body) {
    Object.assign(newest, after, { ts: Math.max(now, newest.ts) })
    return
  }
  if (newest?.body !== before.body && !(after.locked && !before.locked)) addVersion(id, before, 'edit', now)
  addVersion(id, after, 'edit', now)
}

function findVersion(id: string, ts: number): MockVersion {
  const v = history.get(id)?.find((x) => x.ts === ts)
  if (!v) throw new Error('version not found')
  return v
}

function versionDoc(v: MockVersion, body: string): VersionDoc {
  return { ts: v.ts, reason: v.reason, title: v.title, body, locked: v.locked, dir: '/mock/Notes' }
}

function seedHistory(id: string, versions: [ageMs: number, reason: VersionReason, body: string][]): void {
  const now = Date.now()
  for (const [age, reason, body] of versions)
    addVersion(id, { title: derive(body).title, folder: get(id).folder, body, locked: false }, reason, now - age)
}

seedHistory(welcome.id, [
  [3 * DAY, 'edit', '# Welcome\n\nNotes are plain Markdown files.\n'],
  [2 * 3_600_000, 'sync', '# Welcome to Notter\n\nNotes are plain Markdown files in a folder you choose.\n\n- [ ] Write a note\n'],
])
seedHistory(budget.id, [[40 * 60_000, 'ai', '# Budget\n\nrent = 1400\nfood = 550\nrent + food =\n']])
{
  // A note deleted permanently 3 days ago that history still has.
  const old = add('', '# Packing list\n\n- passport\n- charger\n', 4)
  seedHistory(old.id, [
    [4 * DAY, 'edit', '# Packing list\n\n- passport\n'],
    [3 * DAY, 'delete', '# Packing list\n\n- passport\n- charger\n'],
  ])
  notes.delete(old.id)
  bodies.delete(old.id)
  gone.set(old.id, now - 3 * DAY)
}

// ---- locked notes ------------------------------------------------------------
// Fake encryption (the plain text is kept in `secrets`), but the same state
// machine and error messages as the Rust side. `?lock=demo` starts with the
// password "demo" and one locked note; `?lockIdle=60` relocks after 60 s.

const params = new URLSearchParams(globalThis.location?.search ?? '')
const LOCK_NOTICE = '🔒 This note is locked. Open it in Notter to read it.'
const LOCK_IDLE_MS = Number(params.get('lockIdle') ?? 15 * 60) * 1000
const E_WRONG = 'Wrong password.'
const E_SESSION = 'Locked notes are locked. Enter the password to open them.'
const E_NO_PASSWORD = 'No password has been set up for locked notes yet.'
const lockState = { password: null as string | null, hint: '', unlocked: false, lastUsed: 0 }
/** id -> decrypted body of locked notes. */
const secrets = new Map<string, string>()
let idleTimer: ReturnType<typeof setInterval> | null = null

/** Like the Rust side: only a short title stays readable ("Locked note" for a one-line note). */
function lockedTitle(plain: string): string {
  const lines = plain.split('\n').filter((l) => strip(l))
  if (lines.length < 2) return 'Locked note'
  const title = strip(lines[0])
  if ([...title].length <= 40) return title
  const cut = [...title].slice(0, 39).join('')
  const at = cut.lastIndexOf(' ')
  return (at > 0 ? cut.slice(0, at) : cut).replace(/[\s,;:\-–—]+$/, '') + '…'
}

function lockedBody(plain: string): string {
  const titleLine = lockedTitle(plain)
  let bin = ''
  new TextEncoder().encode(plain).forEach((b) => (bin += String.fromCharCode(b)))
  const payload = (btoa(bin).match(/.{1,76}/g) ?? []).join('\n')
  return `${titleLine ? titleLine.trimEnd() + '\n\n' : ''}${LOCK_NOTICE}\n\n~~~notter-locked\nv1\n${payload}\n~~~\n`
}

function lockStatus(): LockStatus {
  return {
    hasPassword: lockState.password !== null || [...notes.values()].some((m) => m.locked),
    unlocked: lockState.unlocked,
    hint: lockState.password !== null && lockState.hint ? lockState.hint : null,
    shortPassword: lockState.unlocked && (lockState.password?.length ?? 0) < MIN_PASSWORD,
  }
}

/** Like the Rust side: new passwords need 8 characters. */
function checkNewPassword(password: string, what: string): void {
  if ([...password].length < MIN_PASSWORD) throw new Error(`Use at least ${MIN_PASSWORD} characters for the ${what}.`)
}

/** A made-up key for links to "encrypted" files (the mock keeps them as they are). */
const MOCK_KEY = 'm'.repeat(43)

function emitLock(): LockStatus {
  const s = lockStatus()
  mockEmit('lock-status', s)
  return s
}

function touchLock(): void {
  lockState.lastUsed = Date.now()
}

function expireLock(): void {
  if (lockState.unlocked && Date.now() - lockState.lastUsed >= LOCK_IDLE_MS) {
    lockState.unlocked = false
    emitLock()
  }
}

/** Checks the password and unlocks the session (a wrong one leaves it as it was). */
function unlockWith(password: string): void {
  if (lockState.password === null) throw new Error(E_NO_PASSWORD)
  if (password !== lockState.password) throw new Error(E_WRONG)
  lockState.unlocked = true
  touchLock()
  idleTimer ??= setInterval(expireLock, Math.min(15_000, LOCK_IDLE_MS / 4))
  emitLock()
}

/** For note commands: the password is only needed while the session is locked. */
function ensureUnlocked(password: string | undefined): void {
  if (lockState.unlocked) return
  if (!password) throw new Error(E_SESSION)
  unlockWith(password)
}

function lockedMeta(id: string): NoteMeta {
  const m = get(id)
  if (!m.locked) throw new Error("This note isn't locked.")
  return m
}

function lockMock(id: string): NoteMeta {
  const m = get(id)
  if (m.locked) return m
  const plain = bodies.get(id) ?? ''
  secrets.set(id, plain)
  bodies.set(id, lockedBody(plain))
  forgetPlainVersions(id)
  return update(id, { locked: true, preview: '', title: lockedTitle(plain) })
}

if (params.get('lock') === 'demo') {
  lockState.password = 'demo'
  lockState.hint = 'the word "demo"'
  const bank = lockMock(add('Personal', '# Bank details\n\nIBAN DE89 3704 0044 0532 0130 00\nPIN 4321\n', 1).id)
  const plain = '# Bank details\n\nIBAN DE89 3704 0044 0532 0130 00\nPIN 1234\n'
  addVersion(bank.id, { ...stateOf(bank.id), body: lockedBody(plain), plain }, 'edit', Date.now() - 2 * DAY)
}

const smart = { installed: false, ready: false, busy: null as string | null, indexed: 0, done: 0, total: 0, downloadSize: 30_920_628, error: null }

// Formulas / Diagrams add-ons: in the browser they load from the pinned CDN URLs (addons.ts).
const webAddons = [
  { id: 'katex', name: 'Formulas', version: '0.19.1', license: 'MIT', size: 557_666, installed: false, busy: false, done: 0, error: null as string | null },
  { id: 'mermaid', name: 'Diagrams', version: '11.17.2', license: 'MIT', size: 3_572_661, installed: false, busy: false, done: 0, error: null as string | null },
]
const addonList = () => webAddons.map((a) => ({ ...a }))
const addonById = (id: unknown) => {
  const a = webAddons.find((x) => x.id === id)
  if (!a) throw new Error(`There's no add-on called “${String(id)}”.`)
  return a
}

const listeners = new Map<string, Set<(p: unknown) => void>>()

export function mockListen(event: string, handler: (p: unknown) => void): () => void {
  if (!listeners.has(event)) listeners.set(event, new Set())
  listeners.get(event)!.add(handler)
  return () => listeners.get(event)?.delete(handler)
}

export function mockEmit(event: string, payload: unknown): void {
  listeners.get(event)?.forEach((h) => h(payload))
}

function snapshot(): Snapshot {
  return { notes: [...notes.values()], folders: [...folders].sort(), folderColors: { ...folderColors }, hiddenFolders: [...hiddenFolders].sort() }
}

function fold(s: string): string {
  return s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
}

function get(id: string): NoteMeta {
  const m = notes.get(id)
  if (!m) throw new Error(`note ${id} not found`)
  return m
}

function update(id: string, patch: Partial<NoteMeta>): NoteMeta {
  const m = { ...get(id), ...patch }
  notes.set(id, m)
  return m
}

type Args = Record<string, unknown>

// ---- attachments -----------------------------------------------------------
// Files other than images are kept in memory by name, so the CSV viewer can read
// them back; "sales.csv" (linked from "Project ideas") is a made-up sample.

const attachments = new Map<string, Uint8Array>()
let attachmentSeq = 0
/** The folder chosen with pick_notes_folder, for set_notes_folder. */
let mockPickedFolder: string | null = null

function sampleCsv(): Uint8Array {
  const regions = ['North', 'South', 'East', 'West']
  const products = ['Notebook', '"Pen, blue"', 'Desk lamp', 'Café mug', 'Stapler']
  const prices = [2.5, 1.2, 24.99, 8, 6.75]
  const lines = ['Date,Region,Product,Units,Price,Total,Note']
  for (let i = 0; i < 240; i++) {
    const units = ((i * 37) % 50) + 1
    const price = prices[i % 5]
    const day = new Date(Date.UTC(2026, 6, 1 + (i % 90))).toISOString().slice(0, 10)
    const note = i % 9 === 0 ? '"Rush order, ""priority"""' : i % 13 === 0 ? '"Two lines:\nchecked"' : ''
    lines.push([day, regions[(i * 7) % 4], products[i % 5], units, price.toFixed(2), (units * price).toFixed(2), note].join(','))
  }
  return new TextEncoder().encode(lines.join('\n') + '\n')
}

/** Deletes a note permanently, keeping its last text in history. */
function purgeMock(id: string): void {
  if (!notes.has(id)) return
  keepBefore(id, 'delete')
  gone.set(id, Date.now())
  notes.delete(id)
}

/** "?platform=android" tries the phone-only parts of the UI in a browser. */
function mockPlatform(): string {
  return new URLSearchParams(globalThis.location?.search ?? '').get('platform') ?? 'browser'
}

const handlers: Record<string, (a: Args, headers: Record<string, string>) => unknown> = {
  bootstrap: (): Bootstrap => ({
    info: { name: 'Notter (browser)', version: '0.0.0', platform: mockPlatform(), canChooseFolder: mockPlatform() === 'browser' },
    settings: structuredClone(settings),
    defaultFolder: '/mock/Notes',
    library: snapshot(),
  }),
  frontend_ready: () => undefined,
  // The folder picker is shown by Rust in the app; the browser preview asks for a path.
  pick_notes_folder: () => {
    mockPickedFolder = (typeof window !== 'undefined' && window.prompt?.('Folder path', '/mock/Notes')) || null
    return mockPickedFolder
  },
  set_notes_folder: () => {
    const notesFolder = mockPickedFolder ?? '/mock/Notes'
    mockPickedFolder = null
    return { ...snapshot(), notesFolder, picturesAfterRestart: false }
  },
  open_settings: () => undefined,
  update_settings: (a) => {
    mergePatch(settings as unknown as Record<string, unknown>, a.patch as Record<string, unknown>)
    // Like the Rust side: opening at sign-in needs "keep running".
    if (!settings.keepRunning) settings.openAtLogin = false
    return structuredClone(settings)
  },
  list_notes: () => snapshot(),
  lock_status: (): LockStatus => {
    expireLock()
    return lockStatus()
  },
  set_lock_password: (a): LockStatus => {
    const password = a.password as string
    if (!password.trim()) throw new Error('Please enter a password.')
    checkNewPassword(password, 'password')
    if (lockStatus().hasPassword) throw new Error('A password for locked notes is already set.')
    lockState.password = password
    lockState.hint = ((a.hint as string) ?? '').trim()
    unlockWith(password)
    return lockStatus()
  },
  unlock_session: (a): LockStatus => {
    expireLock()
    unlockWith(a.password as string)
    return lockStatus()
  },
  lock_session: (): LockStatus => {
    lockState.unlocked = false
    return emitLock()
  },
  lock_note: (a): NoteMeta => {
    expireLock()
    ensureUnlocked(a.password as string | undefined)
    touchLock()
    return lockMock(a.id as string)
  },
  read_locked_note: (a): NoteDoc => {
    expireLock()
    const m = lockedMeta(a.id as string)
    ensureUnlocked(a.password as string | undefined)
    touchLock()
    return { ...m, body: secrets.get(m.id) ?? '', dir: '/mock/Notes' }
  },
  save_locked_note: (a): NoteMeta => {
    expireLock()
    const m = lockedMeta(a.id as string)
    if (!lockState.unlocked) throw new Error(E_SESSION)
    touchLock()
    const body = a.body as string
    if (secrets.get(m.id) === body) return m
    const before = stateOf(m.id)
    secrets.set(m.id, body)
    bodies.set(m.id, lockedBody(body))
    const saved = update(m.id, { title: lockedTitle(body), preview: '', updated: Date.now() })
    recordEdit(m.id, before)
    return saved
  },
  remove_note_lock: (a): NoteMeta => {
    expireLock()
    const m = lockedMeta(a.id as string)
    ensureUnlocked(a.password as string | undefined)
    touchLock()
    const body = secrets.get(m.id) ?? ''
    secrets.delete(m.id)
    bodies.set(m.id, body)
    return update(m.id, { ...derive(body), locked: false })
  },
  change_lock_password: (a): Reencrypted => {
    const next = a.newPassword as string
    if (!next.trim()) throw new Error('Please enter a new password.')
    checkNewPassword(next, 'new password')
    if (lockState.password === null) throw new Error(E_NO_PASSWORD)
    if (a.oldPassword !== lockState.password) throw new Error('The current password is wrong.')
    lockState.password = next
    lockState.hint = ((a.hint as string) ?? '').trim()
    unlockWith(next)
    return { reencrypted: [...notes.values()].filter((m) => m.locked).length, skipped: [] }
  },
  read_note: (a): NoteDoc => {
    const m = get(a.id as string)
    return { ...m, body: bodies.get(m.id) ?? '', dir: '/mock/Notes' }
  },
  save_note: (a) => {
    if (get(a.id as string).locked) throw new Error('This note is locked. Open it with its password to edit it.')
    const id = a.id as string
    const body = a.body as string
    if (bodies.get(id) === body) return get(id)
    const before = stateOf(id)
    bodies.set(id, body)
    const saved = update(id, { ...derive(body), updated: Date.now() })
    recordEdit(id, before)
    return saved
  },
  create_note: (a) => add(a.folder as string, (a.body as string) ?? '', 0),
  duplicate_note: (a) => {
    const m = get(a.id as string)
    const body = (bodies.get(m.id) ?? '').replace(/^(\s*)(.*?)\s*$/m, '$1$2 (copy)')
    return add(m.folder, body, 0)
  },
  scan_progress: () => ({ done: 0, total: 0, finished: true }),
  smart_status: () => ({ ...smart }),
  smart_install: async () => {
    for (let i = 1; i <= 5; i++) {
      await new Promise((r) => setTimeout(r, 200))
      mockEmit('smart-status', { ...smart, busy: 'downloading', done: (i * smart.downloadSize) / 5, total: smart.downloadSize })
    }
    Object.assign(smart, { installed: true, ready: true, busy: null, indexed: notes.size })
    mockEmit('smart-status', { ...smart })
    return { ...smart }
  },
  smart_remove: () => Object.assign(smart, { installed: false, ready: false, indexed: 0 }) && { ...smart },
  addons_status: () => addonList(),
  addon_install: async (a) => {
    const addon = addonById(a.id)
    Object.assign(addon, { busy: true, done: 0, error: null })
    for (let i = 1; i <= 4; i++) {
      await new Promise((r) => setTimeout(r, 150))
      addon.done = Math.round((i * addon.size) / 4)
      mockEmit('addons-status', addonList())
    }
    Object.assign(addon, { busy: false, done: 0, installed: true })
    mockEmit('addons-status', addonList())
    return addonList()
  },
  addon_remove: (a) => {
    Object.assign(addonById(a.id), { installed: false })
    mockEmit('addons-status', addonList())
    return addonList()
  },
  addon_css: () => '',
  // A made-up page title, after a moment (like a real page loading).
  link_title: async (a) => {
    await new Promise((r) => setTimeout(r, 800))
    const host = new URL(String(a.url)).hostname.replace(/^www\./, '')
    return /goo\.gl$/.test(host) ? '📍 Oludeniz Beach' : `Example page on ${host}`
  },
  // Stand-in for meaning search: notes sharing a word "family" with the query.
  smart_search: (a) => {
    if (!smart.ready) return []
    const groups = [['trip', 'travel', 'holiday', 'lisbon', 'flight'], ['money', 'budget', 'rent', 'spend'], ['food', 'recipe', 'cook', 'eggs', 'cream']]
    const q = fold(a.query as string)
    const g = groups.find((w) => w.some((x) => q.includes(x)))
    if (!g) return []
    const only = a.only ? new Set(a.only as string[]) : null
    return [...notes.values()]
      .filter((m) => m.deleted == null && (!only || only.has(m.id)))
      .filter((m) => g.some((x) => fold(`${m.title} ${bodies.get(m.id) ?? ''}`).includes(x)))
      .map((m) => ({ id: m.id, score: 0.5 }))
  },
  set_pinned: (a) => update(a.id as string, { pinned: a.pinned as boolean }),
  set_note_math: (a) => update(a.id as string, { math: a.math as boolean | null }),
  move_note: (a) => update(a.id as string, { folder: a.folder as string }),
  trash_note: (a) => update(a.id as string, { deleted: Date.now() }),
  restore_note: (a) => update(a.id as string, { deleted: null }),
  purge_note: (a) => purgeMock(a.id as string),
  empty_trash: () => {
    const ids = [...notes.values()].filter((m) => m.deleted).map((m) => m.id)
    ids.forEach(purgeMock)
    return ids
  },
  create_folder: (a) => {
    const p = [a.parent, a.name].filter(Boolean).join('/')
    folders.push(p)
    return snapshot()
  },
  rename_folder: (a) => {
    const old = a.path as string
    const np = [old.split('/').slice(0, -1).join('/'), a.name].filter(Boolean).join('/')
    folders = folders.map((f) => (f === old || f.startsWith(old + '/') ? np + f.slice(old.length) : f))
    for (const m of notes.values())
      if (m.folder === old || m.folder.startsWith(old + '/')) update(m.id, { folder: np + m.folder.slice(old.length) })
    colorsFollow(old, np)
    return snapshot()
  },
  move_folder: (a) => {
    const old = a.path as string
    const np = [a.parent, old.split('/').pop()].filter(Boolean).join('/')
    folders = folders.map((f) => (f === old || f.startsWith(old + '/') ? np + f.slice(old.length) : f))
    for (const m of notes.values())
      if (m.folder === old || m.folder.startsWith(old + '/')) update(m.id, { folder: np + m.folder.slice(old.length) })
    colorsFollow(old, np)
    return snapshot()
  },
  delete_folder: (a) => {
    const old = a.path as string
    for (const m of notes.values())
      if (!m.deleted && (m.folder === old || m.folder.startsWith(old + '/'))) update(m.id, { deleted: Date.now() })
    folders = folders.filter((f) => !(f === old || f.startsWith(old + '/')))
    colorsFollow(old, null)
    return snapshot()
  },
  set_folder_hidden: (a) => {
    if (a.hidden) hiddenFolders.add(a.path as string)
    else hiddenFolders.delete(a.path as string)
    return snapshot()
  },
  set_folder_color: (a) => {
    if (a.color) folderColors[a.path as string] = a.color as string
    else delete folderColors[a.path as string]
    return snapshot()
  },
  search: (a): SearchHit[] => {
    const terms = fold(a.query as string).split(/\s+/).filter(Boolean)
    if (!terms.length) return []
    const hits: (SearchHit & { u: number })[] = []
    for (const m of notes.values()) {
      // Locked notes: only the title is searchable.
      const body = m.locked ? '' : (bodies.get(m.id) ?? '')
      const t = fold(m.title)
      const b = fold(body)
      if (!terms.every((x) => t.includes(x) || b.includes(x))) continue
      const line = body.split('\n').slice(1).find((l) => terms.some((x) => fold(l).includes(x)))
      hits.push({ id: m.id, titleMatch: terms.every((x) => t.includes(x)), snippet: line ? strip(line) : null, u: m.updated })
    }
    hits.sort((x, y) => Number(y.titleMatch) - Number(x.titleMatch) || y.u - x.u)
    return hits.map(({ u: _u, ...h }) => h)
  },
  save_attachment: (a, headers) => {
    // Android sends `{ noteId, ext, data }` (base64) instead of raw bytes with headers.
    if (typeof a.data === 'string') {
      headers = { 'x-note-id': String(a.noteId), 'x-ext': String(a.ext) }
      a = Uint8Array.from(atob(a.data), (c) => c.charCodeAt(0)) as unknown as Args
    }
    const ext = headers['x-ext'] ?? 'bin'
    // Sketches: the drawing itself, so it shows and can be edited again.
    if (/^svg$/i.test(ext)) return `data:image/svg+xml;base64,${bytesToBase64(new Uint8Array(a as unknown as Uint8Array))}`
    if (/^(png|jpe?g|gif|webp|svg|bmp|heic|avif)$/i.test(ext)) return 'data:image/gif;base64,R0lGODlhAQABAAAAACw='
    // Files of locked notes get a link like the real encrypted ones.
    const locked = get(headers['x-note-id'] ?? '').locked
    const name = `mock${++attachmentSeq}.${locked ? 'locked' : ext}`
    attachments.set(name, new Uint8Array(a as unknown as Uint8Array))
    return `../_attachments/${name}${locked ? `#k=${MOCK_KEY}` : ''}`
  },
  unlocked_file_copy: (a) => {
    const bytes = attachments.get(fileNameOf(a.href as string))
    if (!bytes) throw new Error("That file isn't there any more.")
    const name = `mock${++attachmentSeq}.bin`
    attachments.set(name, bytes)
    return `../_attachments/${name}`
  },
  open_attachment: () => undefined,
  read_attachment: (a) => {
    const name = fileNameOf(a.href as string)
    const bytes = attachments.get(name) ?? (name === 'sales.csv' ? sampleCsv() : null)
    if (!bytes) throw new Error("That file isn't there any more.")
    return bytes.slice().buffer
  },
  show_notes_folder: () => undefined,
  math_eval: (a) => mockMath(a.lines as string[]),
  sync_status: () => ({ state: 'off', message: null, lastSync: null }),
  sync_now: () => undefined,
  sync_flush: () => undefined,
  sync_secrets_saved: () => ({ secret: false, passphrase: false }),
  sync_test: () => 'Connected (browser preview: nothing was really checked).',
  sync_configure: (a) => Object.assign(settings, { sync: a.config }),
  sync_answer: () => false,
  list_versions: (a): NoteVersion[] => {
    const id = a.id as string
    const current = notes.has(id) ? bodies.get(id) : undefined
    return (history.get(id) ?? []).map((v) => ({
      ts: v.ts,
      size: new TextEncoder().encode(v.body).length + 90,
      reason: v.reason,
      title: v.title,
      locked: v.locked,
      current: v.body === current,
    }))
  },
  read_version: (a): VersionDoc => {
    const v = findVersion(a.id as string, a.ts as number)
    return versionDoc(v, v.body)
  },
  read_locked_version: (a): VersionDoc => {
    const v = findVersion(a.id as string, a.ts as number)
    if (!v.locked) throw new Error("This version isn't locked.")
    expireLock()
    ensureUnlocked(a.password as string | undefined)
    touchLock()
    return versionDoc(v, v.plain ?? '')
  },
  restore_version: (a): NoteMeta => {
    const id = a.id as string
    const v = findVersion(id, a.ts as number)
    const fields = { title: v.title, preview: v.locked ? '' : derive(v.body).preview, flags: v.locked ? 0 : derive(v.body).flags, locked: v.locked, updated: Date.now() }
    if (!notes.has(id)) {
      // Deleted permanently: bring it back, same id, in its folder.
      const meta: NoteMeta = {
        id,
        path: `${v.folder ? v.folder + '/' : ''}${v.title || 'New Note'}.md`,
        folder: v.folder,
        created: Date.now(),
        pinned: false,
        deleted: null,
        math: null,
        ...fields,
      }
      notes.set(id, meta)
      bodies.set(id, v.body)
      if (v.locked) secrets.set(id, v.plain ?? '')
      if (v.folder && !folders.includes(v.folder)) folders.push(v.folder)
      gone.delete(id)
      return meta
    }
    const m = get(id)
    if (m.locked && !v.locked)
      throw new Error("This version is from before the note was locked. Remove the note's lock first, then restore it.")
    if (!m.locked && v.locked)
      throw new Error('This version was saved while the note was locked. Lock the note again first, then restore it.')
    if (bodies.get(id) === v.body) return m
    keepBefore(id, 'restore')
    bodies.set(id, v.body)
    if (v.locked) secrets.set(id, v.plain ?? '')
    return update(id, fields)
  },
  deleted_notes_with_history: (): DeletedNoteWithHistory[] =>
    [...gone]
      .filter(([id]) => !notes.has(id) && history.get(id)?.length)
      .map(([id, deleted]) => {
        const list = history.get(id)!
        return { id, title: list[0].title, deleted, updated: list[0].ts, locked: list[0].locked, versions: list.length }
      })
      .sort((x, y) => y.deleted - x.deleted),
  check_for_update: () => 'Updates are checked in the installed app.',
  // The save dialog and the folder picker are shown by Rust in the app.
  export_zip: (a) => mockZip(a.folder as string | null),
  export_zip_share: (a) => mockZip(a.folder as string | null),
  import_folder: () => null,
  capture_status: (): CaptureStatus => captureStatus(),
  capture_reregister: (a): CaptureStatus => ({ ...captureStatus(), ...(a.pause ? { registered: false } : {}) }),
  // In the browser the Quick Note "window" is a pop-up of the same page.
  capture_open: () => void globalThis.open?.('?capture=1', 'notter-capture', 'width=460,height=300'),
  capture_init: (): CaptureInit => ({
    settings: structuredClone(settings),
    folders: [...folders].sort(),
    platform: 'browser',
    hasLibrary: true,
  }),
  capture_ready: () => undefined,
  capture_close: (a) => {
    if (a.savedId) mockEmit('library-changed', { changed: [a.savedId], removed: [], foldersChanged: true })
  },
  take_share: (): NoteMeta[] => [],
  background_status: (): BackgroundStatus => ({ supported: true, tray: settings.keepRunning, trayError: null, loginError: null }),
  close_main_window: () => undefined,
}

/** A pretend zip (all notes, or one folder with its subfolders), with progress events like the app's. */
async function mockZip(folder: string | null): Promise<ZipSummary> {
  if (folder && !folders.includes(folder)) throw new Error(`Folder "${folder}" not found`)
  const inside = (m: NoteMeta) => !folder || m.folder === folder || m.folder.startsWith(folder + '/')
  const total = [...notes.values()].filter((m) => m.deleted == null && inside(m)).length
  for (let done = 0; done < total; done += Math.max(1, Math.ceil(total / 4))) {
    mockEmit('backup-progress', { done, total })
    await new Promise((r) => setTimeout(r, 40))
  }
  mockEmit('backup-progress', { done: total, total })
  return { notes: total, files: total, bytes: total * 900 }
}

function captureStatus(): CaptureStatus {
  const enabled = settings.captureEnabled
  return { supported: true, enabled, shortcut: settings.captureShortcut, registered: enabled, error: null }
}

// ---- reminders ----------------------------------------------------------------
// Same answers as the Rust index (crates/notter-core/src/reminders.rs).

const TICKED = /^\s*(?:>\s*)*(?:[-*+]|\d{1,9}[.)])\s+\[[xX]\]/
const CHECKBOX = /^\s*(?:>\s*)*(?:[-*+]|\d{1,9}[.)])\s+\[[ xX]\]/

type BodyReminder = Omit<Reminder, 'id' | 'title' | 'folder'> & { mark: WhenMark }

/** The reminders and countdowns in a body (code and Markdown links don't count), at the time written. */
function bodyMarks(body: string): BodyReminder[] {
  if (!body.includes('\u23F0') && !body.includes('\u23F3')) return []
  const out: BodyReminder[] = []
  const blanked = linkText(body).split('\n')
  body.split('\n').forEach((line, i) => {
    const marks = scanWhen(blanked[i] ?? '')
    if (!marks.some((m) => m.kind !== 'since')) return
    let rest = line
    for (const m of [...marks].reverse()) rest = rest.slice(0, m.from) + rest.slice(m.to)
    const text = strip(showLinks(rest)).replace(/\s+/g, ' ').trim()
    const todo = CHECKBOX.test(line)
    for (const m of marks) {
      if (m.kind === 'since') continue
      // A countdown without a time notifies at 9:00.
      const at = m.kind === 'countdown' && !m.timed ? new Date(m.date.getFullYear(), m.date.getMonth(), m.date.getDate(), DEFAULT_HOUR) : m.date
      const repeat = m.repeat ? repeatText(m.repeat) : ''
      const due = formatDate(at, 'YYYY-MM-DD HH:mm')
      out.push({ due, timed: m.timed, text, done: TICKED.test(line), countdown: m.kind === 'countdown', repeat, todo, mark: m })
    }
  })
  return out
}

/** The reminders in a body; a repeating one (not a to-do) at its next time. */
function bodyReminders(body: string): Omit<Reminder, 'id' | 'title' | 'folder'>[] {
  const now = new Date()
  now.setSeconds(0, 0)
  return bodyMarks(body)
    .filter((r) => !r.countdown)
    .map(({ mark, ...r }) => (mark.repeat && !r.todo ? { ...r, due: formatDate(nextTime(mark.repeat, mark.date, now), 'YYYY-MM-DD HH:mm') } : r))
}

/** Like the Rust index's reminders_due: from `from` to `to`, each time of a repeating one (at most 100). */
function remindersBetween(from: Date, to: Date): Reminder[] {
  const out: Reminder[] = []
  for (const m of notes.values()) {
    if (m.deleted != null || m.locked) continue
    for (const { mark, ...r } of bodyMarks(bodies.get(m.id) ?? '')) {
      if (r.done) continue
      const at = (t: Date) => out.push({ ...r, id: m.id, title: m.title, folder: m.folder, due: formatDate(t, 'YYYY-MM-DD HH:mm') })
      if (mark.repeat && !r.todo) {
        let t = nextTime(mark.repeat, mark.date, from)
        for (let n = 0; n < 100 && t <= to; n++, t = nextTimeAfter(mark.repeat, mark.date, t)) at(t)
      } else {
        const due = parseDue(r.due)
        if (due && due >= from && due <= to) at(due)
      }
    }
  }
  return out.sort((x, y) => (x.due < y.due ? -1 : x.due > y.due ? 1 : x.id < y.id ? -1 : x.id > y.id ? 1 : 0))
}

// ---- to-dos (notter-core's todos.rs) ---------------------------------------------

const OPEN_ITEM = /^\s*(?:>\s*)*(?:[-*+]|\d{1,9}[.)])\s+\[ \]/

/** The unticked checklist items of a body (not in code blocks): line, text, first reminder. */
function openItems(body: string): { line: number; text: string; reminder: WhenMark | null }[] {
  const out: { line: number; text: string; reminder: WhenMark | null }[] = []
  let fence = false
  body.split('\n').forEach((raw, line) => {
    const t = raw.trimStart()
    if (t.startsWith('```') || t.startsWith('~~~')) {
      fence = !fence
      return
    }
    if (fence || !OPEN_ITEM.test(raw)) return
    const marks = scanWhen(raw)
    let rest = raw
    for (const m of [...marks].reverse()) rest = rest.slice(0, m.from) + rest.slice(m.to)
    const text = strip(showLinks(rest)).replace(/\s+/g, ' ').trim()
    out.push({ line, text, reminder: marks.find((m) => m.kind === 'reminder') ?? null })
  })
  return out
}

const todoHandlers: Record<string, (a: Args) => unknown> = {
  list_todos: (): Todo[] =>
    [...notes.values()]
      .filter((m) => m.deleted == null && !m.locked)
      .flatMap((m) =>
        openItems(bodies.get(m.id) ?? '').map(({ line, text, reminder }) => ({
          id: m.id,
          title: m.title,
          folder: m.folder,
          line,
          text,
          due: reminder ? formatDate(reminder.date, 'YYYY-MM-DD HH:mm') : null,
          timed: !!reminder?.timed,
          repeat: reminder?.repeat ? repeatText(reminder.repeat) : '',
        })),
      ),
  tick_todo: ({ id, line, text }): NoteMeta | null => {
    const m = notes.get(String(id))
    if (!m || m.locked || m.deleted != null) return null
    const lines = (bodies.get(m.id) ?? '').split('\n')
    const item = openItems(lines.join('\n')).find((i) => i.line === line)
    if (!item || item.text !== text) return null
    const raw = lines[item.line]
    const r = item.reminder
    if (r?.repeat) {
      const now = new Date()
      const next = nextTimeAfter(r.repeat, r.date, r.date > now ? r.date : now)
      lines[item.line] = raw.slice(0, r.from) + reminderText(next, repeatText(r.repeat), r.timed) + raw.slice(r.to)
    } else {
      const at = raw.indexOf('[ ]')
      lines[item.line] = raw.slice(0, at) + '[x]' + raw.slice(at + 3)
    }
    return handlers.save_note({ id: m.id, body: lines.join('\n') }, {}) as NoteMeta
  },
}
Object.assign(handlers, todoHandlers)

const reminderHandlers: Record<string, (a: Args) => unknown> = {
  list_reminders: (): Reminder[] =>
    [...notes.values()]
      .filter((m) => m.deleted == null && !m.locked)
      .flatMap((m) => bodyReminders(bodies.get(m.id) ?? '').map((r) => ({ id: m.id, title: m.title, folder: m.folder, ...r })))
      .filter((r) => !r.done)
      .sort((x, y) => (x.due < y.due ? -1 : x.due > y.due ? 1 : x.id < y.id ? -1 : x.id > y.id ? 1 : 0)),
  calendar_reminders: ({ from, to }): Reminder[] => {
    const start = parseDue(String(from))
    const end = parseDue(String(to))
    return start && end ? remindersBetween(start, end) : []
  },
  reminder_permission: (): NotificationPermission => ({ granted: true, canOpenSettings: false }),
  // Daily backups: not in the browser.
  backup_status: () => ({ supported: false, enabled: false, folder: '', last: 0, file: '', error: null }),
  backup_choose_folder: () => ({ supported: false, enabled: false, folder: '', last: 0, file: '', error: null }),
  backup_now: () => {
    throw new Error('Not in the browser.')
  },
  // Fingerprint unlock: Android only.
  biometric_status: () => ({ available: false, enabled: false }),
  biometric_enable: () => {
    throw new Error('Fingerprint unlock is only on phones.')
  },
  biometric_unlock: () => ({}),
  biometric_disable: () => undefined,
  open_notification_settings: () => undefined,
  background_sync_status: (): BackgroundSyncStatus => ({
    supported: false,
    scheduled: false,
    lastRun: 0,
    ran: false,
    message: '',
    unrestricted: false,
  }),
  allow_background_sync: () => {
    throw new Error('Only phones sync in the background this way.')
  },
  move_to_background: () => undefined,
  take_reminder_tap: (): string | null => null,
  // Android home-screen widgets: none in the browser.
  widgets_update: () => undefined,
  widget_sources: () => ({ lists: false, folders: [] }),
  take_widget_action: () => null,
  // Android system bars and private screen: nothing to do in the browser.
  system_insets: () => null,
  set_secure_screen: () => undefined,
  set_system_bars_dark: () => undefined,
}
Object.assign(handlers, reminderHandlers)

// ---- [[note links]] and #tags -------------------------------------------------
// Same answers as the Rust index (crates/notter-core/src/links.rs), computed
// from the bodies on every call (the mock has few notes).

/** The body with code, Markdown links and HTML tags blanked out (same length, so positions stay). */
function linkText(md: string): string {
  const blank = (s: string) => BREAK.repeat(s.length)
  let fence: string | null = null
  return md
    .split('\n')
    .map((line) => {
      const t = line.trimStart().replace(/^(>\s*)+/, '')
      if (fence) {
        if (t.startsWith(fence) && !t.slice(fence.length).replace(new RegExp(`^\\${fence[0]}*`), '').trim()) fence = null
        return blank(line)
      }
      const open = /^(`{3,}|~{3,})/.exec(t)
      if (open && !(open[1][0] === '`' && t.slice(open[1].length).includes('`'))) {
        fence = open[1]
        return blank(line)
      }
      return line
        .replace(/\\[!-/:-@[-`{-~]/g, blank)
        .replace(/(`+)[\s\S]*?\1/g, blank)
        .replace(/!?\[(?!\[)[^\]\n]*\]\([^)\n]*\)/g, blank)
        .replace(/<[A-Za-z/!?][^>\n]*>/g, blank)
    })
    .join('\n')
}

const liveNotes = () => [...notes.values()].filter((m) => m.deleted == null)

/** Links and tags of a note (none for locked notes), with positions in its body. */
function scanNote(m: NoteMeta) {
  return m.locked ? [] : scanText(linkText(bodies.get(m.id) ?? ''))
}

function resolveTitle(title: string): string | null {
  const key = noteLinkKey(title)
  if (!key) return null
  let best: NoteMeta | null = null
  for (const m of liveNotes()) {
    if (noteLinkKey(m.title) !== key) continue
    if (!best || m.updated > best.updated || (m.updated === best.updated && m.id > best.id)) best = m
  }
  return best?.id ?? null
}

/** Tag keys of a note with their first spelling, parents of nested tags included. */
function noteTags(m: NoteMeta): Map<string, string> {
  const out = new Map<string, string>()
  for (const f of scanNote(m)) {
    if (f.kind !== 'tag') continue
    const names = f.tag.split('/')
    names.forEach((_, i) => {
      const name = names.slice(0, i + 1).join('/')
      const key = tagKey(name)
      if (!out.has(key)) out.set(key, name)
    })
  }
  return out
}

/** The plain-text line around a link, with links shown as their text. */
function linkSnippet(body: string, at: number): string {
  const start = body.lastIndexOf('\n', at - 1) + 1
  const end = body.indexOf('\n', at)
  const line = body.slice(start, end === -1 ? undefined : end)
  return strip(showLinks(line))
}

const linkHandlers: Record<string, (a: Args) => unknown> = {
  list_tags: (): TagCount[] => {
    const byKey = new Map<string, Map<string, number>>()
    for (const m of liveNotes()) {
      for (const [key, name] of noteTags(m)) {
        const names = byKey.get(key) ?? new Map<string, number>()
        names.set(name, (names.get(name) ?? 0) + 1)
        byKey.set(key, names)
      }
    }
    const out = [...byKey].map(([key, names]) => {
      let best = ''
      let bestCount = 0
      let count = 0
      for (const [name, n] of names) {
        count += n
        if (n > bestCount || (n === bestCount && name < best)) [best, bestCount] = [name, n]
      }
      return { key, tag: best, count }
    })
    const parts = (k: string) => k.split('/')
    out.sort((x, y) => {
      const a = parts(x.key)
      const b = parts(y.key)
      for (let i = 0; i < Math.min(a.length, b.length); i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1
      return a.length - b.length
    })
    return out.map(({ tag, count }) => ({ tag, count }))
  },
  notes_with_tag: (a): string[] => {
    const key = tagKey(a.tag as string)
    if (!key) return []
    return liveNotes()
      .filter((m) => noteTags(m).has(key))
      .sort((x, y) => y.updated - x.updated || (x.id < y.id ? -1 : 1))
      .map((m) => m.id)
  },
  resolve_link: (a): string | null => resolveTitle(a.title as string),
  backlinks: (a): Backlink[] => {
    const target = notes.get(a.id as string)
    if (!target || target.deleted != null || resolveTitle(target.title) !== target.id) return []
    const key = noteLinkKey(target.title)
    const out: (Backlink & { u: number })[] = []
    for (const m of liveNotes()) {
      if (m.id === target.id) continue
      const link = scanNote(m).find((f) => f.kind === 'link' && noteLinkKey(f.target) === key)
      if (link) out.push({ id: m.id, title: m.title, folder: m.folder, snippet: linkSnippet(bodies.get(m.id) ?? '', link.from), u: m.updated })
    }
    out.sort((x, y) => y.u - x.u || (x.id < y.id ? -1 : 1))
    return out.map(({ u: _u, ...b }) => b)
  },
  outgoing_links: (a): OutgoingLink[] => {
    const m = notes.get(a.id as string)
    if (!m || m.deleted != null) return []
    const seen = new Set<string>()
    const out: OutgoingLink[] = []
    for (const f of scanNote(m)) {
      if (f.kind !== 'link' || seen.has(noteLinkKey(f.target))) continue
      seen.add(noteLinkKey(f.target))
      out.push({ target: f.target, id: resolveTitle(f.target) })
    }
    return out
  },
  rename_links: (a): NoteMeta[] => {
    const oldKey = noteLinkKey(a.oldTitle as string)
    const newTitle = (a.newTitle as string).trim().replace(/\s+/g, ' ')
    if (!oldKey || oldKey === noteLinkKey(newTitle) || !isLinkableTitle(newTitle) || resolveTitle(a.oldTitle as string)) return []
    const changed: NoteMeta[] = []
    for (const m of liveNotes()) {
      if (m.locked) continue
      const ranges = scanNote(m).filter((f): f is TextLink => f.kind === 'link' && noteLinkKey(f.target) === oldKey)
      if (!ranges.length) continue
      let body = bodies.get(m.id) ?? ''
      for (const r of ranges.reverse()) body = body.slice(0, r.targetFrom) + newTitle + body.slice(r.targetTo)
      bodies.set(m.id, body)
      changed.push(update(m.id, { ...derive(body), updated: Date.now() }))
    }
    return changed
  },
}
Object.assign(handlers, linkHandlers)

add('Work/Meetings', '# Standup notes\n\nFollow-up from [[Weekly sync]]; see [[Project ideas|the ideas list]].\n\n#work/meetings #todo\n', 3)
{
  // Reminders relative to today, so the sample stays current.
  const day = (n: number, h: number, m = 0) => {
    const d = new Date()
    d.setDate(d.getDate() + n)
    d.setHours(h, m, 0, 0)
    return formatDate(d, 'YYYY-MM-DD HH:mm')
  }
  add(
    'Personal',
    `# Errands\n\n- [ ] Call the dentist \u23F0 ${day(1, 9)}\n- [ ] Renew the passport \u23F0 ${day(10, 17, 30)}\n- [ ] Water the plants \u23F0 ${day(-1, 8)}\n- [x] Pay rent \u23F0 ${day(-3, 10)}\n\nHoliday \u23F3 ${day(26, 0).slice(0, 10)}\n\nFlight home \u23F3 ${day(3, 18, 45)}\n`,
    0.5,
  )
}
add(
  '',
  '# Links and tags\n\nLink notes with [[Groceries]] or [[Trip to Lisbon|other text]]. A link to a note that doesn’t exist yet: [[Someday list]].\n\nTag notes like this: #ideas #work/meetings #travel\n',
  4,
)

function mockMath(lines: string[]): { line: number; result: string }[] {
  const vars = new Map<string, number>()
  const out: { line: number; result: string }[] = []
  const evalExpr = (e: string): number | null => {
    let s = e.replace(/,/g, '')
    for (const [k, v] of vars) s = s.replace(new RegExp(`\\b${k}\\b`, 'g'), String(v))
    if (!/^[\d\s+\-*/().%]+$/.test(s) || !/\d/.test(s)) return null
    try {
      const v = Function(`"use strict";return (${s.replace(/%/g, '/100')})`)() as number
      return Number.isFinite(v) ? v : null
    } catch {
      return null
    }
  }
  lines.forEach((raw, i) => {
    const line = raw.trim()
    if (line.endsWith('=')) {
      const v = evalExpr(line.slice(0, -1))
      if (v !== null) out.push({ line: i, result: String(Math.round(v * 1e6) / 1e6) })
      return
    }
    const m = /^([a-zA-Z_][\w ]*?)\s*=\s*(.+)$/.exec(line)
    if (m) {
      const v = evalExpr(m[2])
      if (v !== null) vars.set(m[1].trim(), v)
    }
  })
  return out
}

function bytesToBase64(bytes: Uint8Array): string {
  let s = ''
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(s)
}

export async function mockInvoke<T>(cmd: string, args?: unknown, options?: { headers?: HeadersInit }): Promise<T> {
  const h = handlers[cmd]
  if (!h) throw new Error(`mock: unknown command ${cmd}`)
  await new Promise((r) => setTimeout(r, 1))
  return h((args ?? {}) as Args, Object.fromEntries(new Headers(options?.headers).entries())) as T
}

/** For manual testing in the browser console: simulates an external change. */
export function mockExternalChange(changes: Changes): void {
  mockEmit('library-changed', changes)
}
