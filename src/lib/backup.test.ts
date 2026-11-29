import { describe, expect, it, vi } from 'vitest'
import type { NoteMeta } from './api'

// backup.ts talks to the app's store; only its plain helpers are tested here.
vi.mock('./store.svelte', () => ({ store: {}, folderName: (p: string) => p.split('/').pop() }))
vi.mock('./share', () => ({ canPrint: () => true }))
const { backupName, fileSize, notesToPrint, withoutTitle } = await import('./backup')

const note = (id: string, folder: string, title: string, extra: Partial<NoteMeta> = {}): NoteMeta => ({
  id,
  path: `${folder}/${title}.md`,
  folder,
  title,
  preview: '',
  created: 0,
  updated: 0,
  pinned: false,
  deleted: null,
  math: null,
  locked: false,
  flags: 0,
  ...extra,
})

describe('backup files', () => {
  it('are named after the app and the day', () => {
    expect(backupName('Notter', new Date(2026, 10, 29, 23, 59))).toBe('Notter backup 2026-11-29')
    expect(backupName('Notter Dev', new Date(2027, 0, 2))).toBe('Notter Dev backup 2027-01-02')
  })

  it('show their size', () => {
    expect(fileSize(512)).toBe('512 bytes')
    expect(fileSize(830_400)).toBe('830 KB')
    expect(fileSize(24_123_456)).toBe('24.1 MB')
    expect(fileSize(3_210_000_000)).toBe('3.21 GB')
  })
})

describe('printing a folder', () => {
  const notes = [
    note('old', 'Work', 'Old', { updated: 1, created: 9 }),
    note('new', 'Work', 'New', { updated: 5, created: 1 }),
    note('pin', 'Work', 'Pinned', { updated: 0, pinned: true }),
    note('sub', 'Work/Meetings', 'Standup', { updated: 9 }),
    note('a-sub', 'Work/Archive', 'Ancient', { updated: 2 }),
    note('trash', 'Work', 'Deleted', { deleted: 3 }),
    note('other', 'Workshop', 'Not inside', { updated: 7 }),
    note('home', 'Home', 'Elsewhere'),
  ]
  const ids = (list: NoteMeta[]) => list.map((m) => m.id)

  it("prints the folder's notes in list order, then each subfolder's", () => {
    expect(ids(notesToPrint(notes, 'Work'))).toEqual(['pin', 'new', 'old', 'a-sub', 'sub'])
    expect(ids(notesToPrint(notes, 'Work', 'updated', true))).toEqual(['pin', 'old', 'new', 'a-sub', 'sub'])
    expect(ids(notesToPrint(notes, 'Work', 'created'))).toEqual(['pin', 'old', 'new', 'a-sub', 'sub'])
    expect(ids(notesToPrint(notes, 'Work', 'title'))).toEqual(['pin', 'new', 'old', 'a-sub', 'sub'])
    expect(ids(notesToPrint(notes, 'Work/Meetings'))).toEqual(['sub'])
    expect(notesToPrint(notes, 'Empty')).toEqual([])
  })

  it('prints the title once (the first line of the text is the title)', () => {
    expect(withoutTitle('# Plan\n\nStep one\n')).toBe('\nStep one\n')
    expect(withoutTitle('\n&nbsp;\nPlan\nmore')).toBe('more')
    expect(withoutTitle('')).toBe('')
  })
})
