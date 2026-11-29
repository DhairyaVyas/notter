// Daily notes and templates: the rules, kept free of UI and storage so they
// can be tested (the store does the work with them).
//
// - A template is an ordinary note in the templates folder ("Templates" by
//   default, subfolders included), so templates sync and are edited like any
//   note. Locked notes aren't offered as templates (their text needs the
//   password).
// - Settings point at templates by note id, so renaming or moving a template
//   doesn't break them. They point at folders by path: those paths follow
//   folder renames and moves, like folder colours.

import type { NoteMeta, Settings } from './api'
import { formatDate } from './editor/dateformat'

export const DEFAULT_DAILY_FOLDER = 'Daily'
export const DEFAULT_DAILY_TITLE = 'dddd, D MMMM YYYY'
export const DEFAULT_TEMPLATES_FOLDER = 'Templates'

/** Title formats offered for daily notes (show each with `formatDate`). */
export const DAILY_TITLE_PRESETS: readonly string[] = [
  'dddd, D MMMM YYYY', // Sunday, 29 November 2026
  'D MMMM YYYY', // 29 November 2026
  'dddd, MMMM D, YYYY', // Sunday, November 29, 2026
  'YYYY-MM-DD', // 2026-11-29
  'YYYY-MM-DD dddd', // 2026-11-29 Sunday
  'DD/MM/YYYY', // 29/11/2026
  'MM/DD/YYYY', // 11/29/2026
]

/** A folder path as stored: "/"-separated, no empty parts, no spaces around parts. */
export function cleanFolderPath(path: string): string {
  return path
    .split(/[/\\]/)
    .map((p) => p.trim())
    .filter((p) => p && p !== '.' && p !== '..')
    .join('/')
}

export function templatesFolder(s: Pick<Settings, 'templatesFolder'> | null | undefined): string {
  return cleanFolderPath(s?.templatesFolder ?? '') || DEFAULT_TEMPLATES_FOLDER
}

export function dailyFolder(s: Pick<Settings, 'dailyFolder'> | null | undefined): string {
  return cleanFolderPath(s?.dailyFolder ?? '') || DEFAULT_DAILY_FOLDER
}

/** Is `folder` the folder `parent` or inside it? Folder names compare like the disk does (any case). */
export function inFolder(folder: string, parent: string): boolean {
  const f = folder.toLowerCase()
  const p = parent.toLowerCase()
  return f === p || f.startsWith(p + '/')
}

/** Today's daily note title, e.g. "Sunday, 29 November 2026". */
export function dailyTitle(date: Date, s: Pick<Settings, 'dailyTitleFormat'> | null | undefined): string {
  return formatDate(date, s?.dailyTitleFormat?.trim() || DEFAULT_DAILY_TITLE).trim()
}

/** Is this note a template (in the templates folder, not in Recently Deleted)? */
export function isTemplate(m: NoteMeta, s: Pick<Settings, 'templatesFolder'> | null | undefined): boolean {
  return m.deleted == null && inFolder(m.folder, templatesFolder(s))
}

/** The templates that can be used, by title (locked notes need a password, so they're left out). */
export function templateList(notes: Iterable<NoteMeta>, s: Pick<Settings, 'templatesFolder'> | null | undefined): NoteMeta[] {
  const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })
  return [...notes]
    .filter((m) => isTemplate(m, s) && !m.locked)
    .sort((a, b) => collator.compare(a.title || 'New Note', b.title || 'New Note'))
}

/** Today's note: in the daily folder, with today's title (any case). */
export function findDailyNote(notes: Iterable<NoteMeta>, folder: string, title: string): NoteMeta | null {
  const t = title.trim().toLowerCase()
  let best: NoteMeta | null = null
  for (const m of notes) {
    if (m.deleted != null || m.folder.toLowerCase() !== folder.toLowerCase() || m.title.trim().toLowerCase() !== t) continue
    if (!best || m.created < best.created) best = m
  }
  return best
}

/** The template for new notes in `folder` ("" = none), if it still exists. */
export function folderTemplate(
  notes: ReadonlyMap<string, NoteMeta>,
  s: Pick<Settings, 'folderTemplates'> | null | undefined,
  folder: string,
): NoteMeta | null {
  const id = s?.folderTemplates?.[folder]
  const m = id ? notes.get(id) : undefined
  return m && m.deleted == null && !m.locked ? m : null
}

const depth = (folder: string) => (folder ? folder.split('/').length : 0)

/**
 * A template's text for a note in another folder: pictures and attached files
 * are linked relative to the note ("../_attachments/x.png" one folder down),
 * so the number of "../" changes with the folder's depth (like moving a note).
 */
export function relinkAttachments(md: string, fromFolder: string, toFolder: string): string {
  const from = depth(fromFolder)
  const to = depth(toFolder)
  if (from === to) return md
  const old = `${'../'.repeat(from)}_attachments/`
  const next = `${'../'.repeat(to)}_attachments/`
  return md.replaceAll(`](${old}`, `](${next}`).replaceAll(`](<${old}`, `](<${next}`)
}

/**
 * Settings to change after folder `from` was renamed or moved to `to` (null:
 * deleted): per-folder templates move with it (and its subfolders), and the
 * daily and templates folders follow it. A deleted folder's templates are
 * forgotten; the daily and templates folders keep their names (they're made
 * again when needed).
 */
export interface TemplateSettingsPatch {
  /** null removes an entry (settings patches merge). */
  folderTemplates?: Record<string, string | null>
  dailyFolder?: string
  templatesFolder?: string
}

export function templateSettingsAfterFolderMove(
  s: Pick<Settings, 'folderTemplates' | 'dailyFolder' | 'templatesFolder'>,
  from: string,
  to: string | null,
): TemplateSettingsPatch {
  const moved = (path: string) => (to === null ? null : to + path.slice(from.length))
  const patch: TemplateSettingsPatch = {}
  const templates: Record<string, string | null> = {}
  for (const [path, id] of Object.entries(s.folderTemplates ?? {})) {
    if (!inFolder(path, from)) continue
    templates[path] = null
    const next = moved(path)
    if (next !== null) templates[next] = id
  }
  if (Object.keys(templates).length) patch.folderTemplates = templates
  if (to !== null) {
    const daily = dailyFolder(s)
    if (inFolder(daily, from)) patch.dailyFolder = moved(daily)!
    const tpl = templatesFolder(s)
    if (inFolder(tpl, from)) patch.templatesFolder = moved(tpl)!
  }
  return patch
}
