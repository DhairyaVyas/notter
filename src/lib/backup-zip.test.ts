import { beforeEach, describe, expect, it, vi } from 'vitest'

// "Back Up All Notes…" on a computer: the app shows the save dialog itself, so
// the page only passes a suggested file name (never a path), and a cancelled
// dialog comes back as null.
const exportZip = vi.fn()
const exportZipShare = vi.fn()
let progress: ((p: { done: number; total: number }) => void) | null = null
vi.mock('./api', () => ({
  isTauri: true,
  api: { exportZip, exportZipShare },
  call: vi.fn(),
  listen: async (_event: string, f: (p: { done: number; total: number }) => void) => {
    progress = f
    return () => (progress = null)
  },
}))
const store = {
  info: { name: 'Notter', platform: 'linux' },
  notify: vi.fn(),
  showError: vi.fn(),
  flushEditor: vi.fn(async () => {}),
}
vi.mock('./store.svelte', () => ({ store, folderName: (p: string) => p.split('/').pop() }))
vi.mock('./share', () => ({ canPrint: () => true }))
const { backUpAllNotes, exportFolderZip } = await import('./backup')

describe('zip files on a computer', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    store.info.platform = 'linux'
  })

  it('pass only a file name; the app asks where to save', async () => {
    exportZip.mockImplementation(async () => {
      progress?.({ done: 0, total: 3 })
      return { notes: 3, files: 4, bytes: 2048 }
    })
    await backUpAllNotes()
    expect(exportZip).toHaveBeenCalledTimes(1)
    const [name, folder] = exportZip.mock.calls[0]
    expect(name).toMatch(/^Notter backup \d{4}-\d{2}-\d{2}$/)
    expect(folder).toBeUndefined()
    expect(store.flushEditor).toHaveBeenCalled()
    expect(store.notify).toHaveBeenCalledWith('Backing up…')
    expect(store.notify).toHaveBeenLastCalledWith('Backed up 3 notes (2 KB)')
    expect(exportZipShare).not.toHaveBeenCalled()
  })

  it('say nothing when the save dialog is cancelled', async () => {
    exportZip.mockResolvedValue(null)
    await exportFolderZip('Work/Projects')
    expect(exportZip.mock.calls[0][1]).toBe('Work/Projects')
    expect(exportZip.mock.calls[0][0]).toMatch(/^Projects \d{4}-\d{2}-\d{2}$/)
    expect(store.notify).not.toHaveBeenCalled()
    expect(store.showError).not.toHaveBeenCalled()
  })

  it('go to the share sheet on Android', async () => {
    store.info.platform = 'android'
    exportZipShare.mockResolvedValue({ notes: 1, files: 1, bytes: 10 })
    await backUpAllNotes()
    expect(exportZip).not.toHaveBeenCalled()
    expect(exportZipShare).toHaveBeenCalledTimes(1)
    expect(store.notify).toHaveBeenLastCalledWith('Backup ready: 1 note (10 bytes)')
  })
})
