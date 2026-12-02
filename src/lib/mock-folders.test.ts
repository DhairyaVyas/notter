import { afterEach, describe, expect, it, vi } from 'vitest'
import type { FolderOpened } from './api'
import { mockInvoke } from './mock'

// The browser preview mirrors the app: the folder picker belongs to the
// backend, and set_notes_folder takes no path from the page.
describe('mock backend: choosing folders', () => {
  afterEach(() => vi.restoreAllMocks())

  it('opens the folder picked before, or the suggested one', async () => {
    vi.spyOn(window, 'prompt').mockReturnValue('/somewhere/Notes')
    expect(await mockInvoke<string | null>('pick_notes_folder')).toBe('/somewhere/Notes')
    const opened = await mockInvoke<FolderOpened>('set_notes_folder')
    expect(opened.notesFolder).toBe('/somewhere/Notes')
    expect(opened.picturesAfterRestart).toBe(false)
    expect(Array.isArray(opened.notes)).toBe(true)
    // A path sent by the page is ignored.
    const again = await mockInvoke<FolderOpened>('set_notes_folder', { path: '/etc' })
    expect(again.notesFolder).toBe('/mock/Notes')
  })

  it('treats a cancelled picker as no choice', async () => {
    vi.spyOn(window, 'prompt').mockReturnValue(null)
    expect(await mockInvoke<string | null>('pick_notes_folder')).toBeNull()
    expect((await mockInvoke<FolderOpened>('set_notes_folder')).notesFolder).toBe('/mock/Notes')
  })

  it('imports nothing without the app’s folder picker', async () => {
    expect(await mockInvoke<number | null>('import_folder')).toBeNull()
  })
})
