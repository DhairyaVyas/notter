import { describe, expect, it } from 'vitest'
import type { NoteMeta, Settings } from './api'
import {
  DAILY_TITLE_PRESETS,
  cleanFolderPath,
  dailyFolder,
  dailyTitle,
  findDailyNote,
  folderTemplate,
  isTemplate,
  relinkAttachments,
  templateList,
  templateSettingsAfterFolderMove,
  templatesFolder,
} from './templates'
import { formatDate } from './editor/dateformat'

const note = (id: string, folder: string, title: string, extra: Partial<NoteMeta> = {}): NoteMeta => ({
  id,
  path: `${folder ? folder + '/' : ''}${title}.md`,
  folder,
  title,
  preview: '',
  created: 1,
  updated: 1,
  pinned: false,
  deleted: null,
  math: null,
  locked: false,
  flags: 0,
  ...extra,
})

type S = Pick<Settings, 'folderTemplates' | 'dailyFolder' | 'templatesFolder' | 'dailyTitleFormat'>
const settings = (extra: Partial<S> = {}): S => ({
  folderTemplates: {},
  dailyFolder: 'Daily',
  templatesFolder: 'Templates',
  dailyTitleFormat: 'dddd, D MMMM YYYY',
  ...extra,
})

describe('daily note titles', () => {
  const sunday = new Date(2026, 10, 29, 8, 30)

  it('uses the title pattern (default like "Sunday, 29 November 2026")', () => {
    expect(dailyTitle(sunday, settings())).toBe('Sunday, 29 November 2026')
    expect(dailyTitle(sunday, settings({ dailyTitleFormat: '' }))).toBe('Sunday, 29 November 2026')
    expect(dailyTitle(sunday, null)).toBe('Sunday, 29 November 2026')
    expect(dailyTitle(sunday, settings({ dailyTitleFormat: 'YYYY-MM-DD' }))).toBe('2026-11-29')
    expect(dailyTitle(sunday, settings({ dailyTitleFormat: '[Journal] D/M ' }))).toBe('Journal 29/11')
    expect(DAILY_TITLE_PRESETS.map((p) => formatDate(sunday, p))).toEqual([
      'Sunday, 29 November 2026',
      '29 November 2026',
      'Sunday, November 29, 2026',
      '2026-11-29',
      '2026-11-29 Sunday',
      '29/11/2026',
      '11/29/2026',
    ])
  })

  it("finds today's note in the daily folder (any case), the oldest if there are two", () => {
    const notes = [
      note('a', 'Daily', 'Saturday, 28 November 2026'),
      note('b', 'Work', 'Sunday, 29 November 2026'),
      note('c', 'daily', 'sunday, 29 november 2026 ', { created: 5 }),
      note('d', 'Daily', 'Sunday, 29 November 2026', { created: 3 }),
      note('e', 'Daily', 'Sunday, 29 November 2026', { created: 1, deleted: 9 }),
    ]
    expect(findDailyNote(notes, 'Daily', 'Sunday, 29 November 2026')?.id).toBe('d')
    expect(findDailyNote(notes, 'Daily', 'Monday, 30 November 2026')).toBeNull()
    expect(findDailyNote(notes, 'Journal', 'Sunday, 29 November 2026')).toBeNull()
  })

  it('cleans folder settings', () => {
    expect(cleanFolderPath(' Journal / Daily/ ')).toBe('Journal/Daily')
    expect(cleanFolderPath('a\\b/../c/./')).toBe('a/b/c')
    expect(dailyFolder(settings({ dailyFolder: '  ' }))).toBe('Daily')
    expect(templatesFolder(settings({ templatesFolder: '/' }))).toBe('Templates')
    expect(templatesFolder(null)).toBe('Templates')
  })
})

describe('templates', () => {
  const notes = [
    note('t2', 'Templates', 'Meeting {date}'),
    note('t1', 'Templates/Work', 'Daily'),
    note('t3', 'templates', 'bug report'),
    note('locked', 'Templates', 'Secret', { locked: true }),
    note('gone', 'Templates', 'Old', { deleted: 5 }),
    note('n', 'Notes about Templates', 'Not one'),
    note('m', 'Work', 'Meeting'),
  ]

  it('are the notes in the templates folder and its subfolders, by title', () => {
    expect(templateList(notes, settings()).map((m) => m.id)).toEqual(['t3', 't1', 't2'])
    expect(templateList(notes, settings({ templatesFolder: 'Templates/Work' })).map((m) => m.id)).toEqual(['t1'])
    expect(templateList(notes, settings({ templatesFolder: 'Nothing' }))).toEqual([])
    // Rows get a "Template" label: locked ones too, not deleted ones.
    expect(notes.filter((m) => isTemplate(m, settings())).map((m) => m.id)).toEqual(['t2', 't1', 't3', 'locked'])
  })

  it('a folder starts new notes from its template while the template exists', () => {
    const map = new Map(notes.map((m) => [m.id, m]))
    const s = settings({ folderTemplates: { Work: 't2', Home: 'missing', Old: 'gone', Safe: 'locked' } })
    expect(folderTemplate(map, s, 'Work')?.id).toBe('t2')
    expect(folderTemplate(map, s, 'Work/Sub')).toBeNull()
    expect(folderTemplate(map, s, 'Home')).toBeNull()
    expect(folderTemplate(map, s, 'Old')).toBeNull()
    expect(folderTemplate(map, s, 'Safe')).toBeNull()
    expect(folderTemplate(map, s, '')).toBeNull()
  })
})

describe('pictures in templates', () => {
  const md = '# T\n\n![x](../_attachments/a.png) [f](<../_attachments/my file.pdf>) [w](https://x.org/_attachments/y)\n'

  it('keep working in a note in another folder', () => {
    expect(relinkAttachments(md, 'Templates', 'Templates')).toBe(md)
    expect(relinkAttachments(md, 'Templates', 'Work/Meetings')).toBe(
      '# T\n\n![x](../../_attachments/a.png) [f](<../../_attachments/my file.pdf>) [w](https://x.org/_attachments/y)\n',
    )
    expect(relinkAttachments(md, 'Templates', '')).toBe(
      '# T\n\n![x](_attachments/a.png) [f](<_attachments/my file.pdf>) [w](https://x.org/_attachments/y)\n',
    )
  })
})

describe('template settings follow folder renames and moves', () => {
  const s = settings({
    folderTemplates: { Work: 't1', 'Work/Meetings': 't2', 'Work Stuff': 't3', Home: 't4' },
    dailyFolder: 'Work/Daily',
    templatesFolder: 'Templates',
  })

  it('renaming a folder moves its templates, its subfolders’ and the daily folder', () => {
    expect(templateSettingsAfterFolderMove(s, 'Work', 'Job')).toEqual({
      folderTemplates: { Work: null, Job: 't1', 'Work/Meetings': null, 'Job/Meetings': 't2' },
      dailyFolder: 'Job/Daily',
    })
  })

  it('moving a folder into another one', () => {
    expect(templateSettingsAfterFolderMove(s, 'Work/Meetings', 'Archive/Meetings')).toEqual({
      folderTemplates: { 'Work/Meetings': null, 'Archive/Meetings': 't2' },
    })
    expect(templateSettingsAfterFolderMove(settings(), 'Templates', 'Archive/Templates')).toEqual({
      templatesFolder: 'Archive/Templates',
    })
    // The setting's spelling may differ in case from the folder on disk.
    expect(templateSettingsAfterFolderMove(settings({ templatesFolder: 'templates/x' }), 'Templates', 'Tpl')).toEqual({
      templatesFolder: 'Tpl/x',
    })
  })

  it('deleting a folder forgets its templates but keeps the folder settings', () => {
    expect(templateSettingsAfterFolderMove(s, 'Work', null)).toEqual({
      folderTemplates: { Work: null, 'Work/Meetings': null },
    })
    expect(templateSettingsAfterFolderMove(settings(), 'Templates', null)).toEqual({})
  })

  it('leaves other folders alone', () => {
    expect(templateSettingsAfterFolderMove(s, 'Personal', 'Private')).toEqual({})
    expect(templateSettingsAfterFolderMove(s, 'Home', 'House')).toEqual({ folderTemplates: { Home: null, House: 't4' } })
  })
})
