// In-memory stand-in for the Rust backend, used only when the UI runs in a
// normal browser (development and UI tests). Never shipped in the real app.

import type { Bootstrap, Changes, NoteDoc, NoteMeta, SearchHit, Settings, Snapshot } from './api'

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
  folderColors: {},
  selectAll: 'progressive',
  outlineVisible: false,
  outlineSide: 'right',
  dateFormat: 'D MMM YYYY',
  timeFormat: 'HH:mm',
  weekStartsOn: 1,
  snippets: [{ trigger: 'meeting', text: '## Meeting – {date}\n\n**Attendees:** \n\n**Notes**\n\n- {cursor}\n\n**Action items**\n\n- [ ] ' }],
  aiAllowEdits: false,
  showNotePath: true,
  listFolderLabels: 'auto',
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

let folders = ['Personal', 'Recipes', 'Work', 'Work/Meetings']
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
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
    .trim()
}

function derive(body: string): { title: string; preview: string } {
  const lines = body.split('\n').map(strip).filter(Boolean)
  return { title: lines[0] ?? '', preview: lines.slice(1).join(' ').slice(0, 160) }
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
  }
  notes.set(meta.id, meta)
  bodies.set(meta.id, body)
  return meta
}

add('', '# Welcome to Notter\n\nNotes are plain Markdown files in a folder you choose.\n\n- [x] Write a note\n- [ ] Try math: 2 + 2 =\n', 0, true)
add('Personal', '# Budget\n\nrent = 1450\nfood = 600\nrent + food =\n\n15% of 80 =\n5 km to miles =\n', 0.1)
add('Recipes', '# Crème brûlée\n\n* 4 egg yolks\n* 500 ml cream\n* vanilla\n\nBake at 150 °C for 40 minutes.\n', 2)
add('Work/Meetings', '# Weekly sync\n\n## Agenda\n\n1. Roadmap\n2. Hiring\n\n| Owner | Task |\n| --- | --- |\n| Ana | Draft plan |\n', 5)
add('Work', '# Project ideas\n\n- Faster search\n- Calm design\n\n**Bold**, *italic*, <u>underline</u> and ~~strike~~.\n', 12)
add('', '# Groceries\n\n- [ ] Milk\n- [ ] Eggs\n- [x] Coffee\n', 20)
add('Personal', '# Trip to Lisbon\n\nVisit the Musée-like tiles museum, eat pastéis de nata.\n', 45)
add('', '# Reading list\n\n* Thinking, Fast and Slow\n* The Pragmatic Programmer\n', 75)
add('', '# Old idea\n\nSomething from last year.\n', 400)
const fillers = Number(new URLSearchParams(globalThis.location?.search ?? '').get('n') ?? 40)
for (let i = 0; i < fillers; i++) add(i % 2 ? 'Work' : '', `# Note ${i + 1}\n\nFiller text number ${i + 1} for scrolling.\n`, 30 + (i * 800) / fillers)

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
  return { notes: [...notes.values()], folders: [...folders].sort() }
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

const handlers: Record<string, (a: Args) => unknown> = {
  bootstrap: (): Bootstrap => ({
    info: { name: 'Notter (browser)', version: '0.0.0', platform: 'browser', canChooseFolder: true },
    settings: structuredClone(settings),
    defaultFolder: '/mock/Notes',
    library: snapshot(),
  }),
  frontend_ready: () => undefined,
  set_notes_folder: () => snapshot(),
  update_settings: (a) => {
    mergePatch(settings as unknown as Record<string, unknown>, a.patch as Record<string, unknown>)
    return structuredClone(settings)
  },
  list_notes: () => snapshot(),
  read_note: (a): NoteDoc => {
    const m = get(a.id as string)
    return { ...m, body: bodies.get(m.id) ?? '', dir: '/mock/Notes' }
  },
  save_note: (a) => {
    const body = a.body as string
    bodies.set(a.id as string, body)
    return update(a.id as string, { ...derive(body), updated: Date.now() })
  },
  create_note: (a) => add(a.folder as string, (a.body as string) ?? '', 0),
  duplicate_note: (a) => {
    const m = get(a.id as string)
    const body = (bodies.get(m.id) ?? '').replace(/^(\s*)(.*?)\s*$/m, '$1$2 (copy)')
    return add(m.folder, body, 0)
  },
  scan_progress: () => ({ done: 0, total: 0, finished: true }),
  set_pinned: (a) => update(a.id as string, { pinned: a.pinned as boolean }),
  set_note_math: (a) => update(a.id as string, { math: a.math as boolean | null }),
  move_note: (a) => update(a.id as string, { folder: a.folder as string }),
  trash_note: (a) => update(a.id as string, { deleted: Date.now() }),
  restore_note: (a) => update(a.id as string, { deleted: null }),
  purge_note: (a) => {
    notes.delete(a.id as string)
  },
  empty_trash: () => {
    const ids = [...notes.values()].filter((m) => m.deleted).map((m) => m.id)
    ids.forEach((i) => notes.delete(i))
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
    return snapshot()
  },
  move_folder: (a) => {
    const old = a.path as string
    const np = [a.parent, old.split('/').pop()].filter(Boolean).join('/')
    folders = folders.map((f) => (f === old || f.startsWith(old + '/') ? np + f.slice(old.length) : f))
    for (const m of notes.values())
      if (m.folder === old || m.folder.startsWith(old + '/')) update(m.id, { folder: np + m.folder.slice(old.length) })
    return snapshot()
  },
  delete_folder: (a) => {
    const old = a.path as string
    for (const m of notes.values())
      if (!m.deleted && (m.folder === old || m.folder.startsWith(old + '/'))) update(m.id, { deleted: Date.now() })
    folders = folders.filter((f) => !(f === old || f.startsWith(old + '/')))
    return snapshot()
  },
  search: (a): SearchHit[] => {
    const terms = fold(a.query as string).split(/\s+/).filter(Boolean)
    if (!terms.length) return []
    const hits: (SearchHit & { u: number })[] = []
    for (const m of notes.values()) {
      const body = bodies.get(m.id) ?? ''
      const t = fold(m.title)
      const b = fold(body)
      if (!terms.every((x) => t.includes(x) || b.includes(x))) continue
      const line = body.split('\n').slice(1).find((l) => terms.some((x) => fold(l).includes(x)))
      hits.push({ id: m.id, titleMatch: terms.every((x) => t.includes(x)), snippet: line ? strip(line) : null, u: m.updated })
    }
    hits.sort((x, y) => Number(y.titleMatch) - Number(x.titleMatch) || y.u - x.u)
    return hits.map(({ u: _u, ...h }) => h)
  },
  save_attachment: () => 'data:image/gif;base64,R0lGODlhAQABAAAAACw=',
  show_notes_folder: () => undefined,
  math_eval: (a) => mockMath(a.lines as string[]),
  sync_status: () => ({ state: 'off', message: null, lastSync: null }),
  sync_now: () => undefined,
  sync_flush: () => undefined,
  sync_secrets_saved: () => ({ secret: false, passphrase: false }),
  sync_test: () => 'Connected (browser preview: nothing was really checked).',
  sync_configure: (a) => Object.assign(settings, { sync: a.config }),
  check_for_update: () => 'Updates are checked in the installed app.',
  export_zip: () => 0,
  import_folder: () => 0,
}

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

export async function mockInvoke<T>(cmd: string, args?: unknown): Promise<T> {
  const h = handlers[cmd]
  if (!h) throw new Error(`mock: unknown command ${cmd}`)
  await new Promise((r) => setTimeout(r, 1))
  return h((args ?? {}) as Args) as T
}

/** For manual testing in the browser console: simulates an external change. */
export function mockExternalChange(changes: Changes): void {
  mockEmit('library-changed', changes)
}
