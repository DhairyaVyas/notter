import { beforeEach, describe, expect, it, vi } from 'vitest'

// A stand-in for the app's store: only what Back looks at.
const fake = vi.hoisted(() => ({
  store: {
    menu: null as unknown,
    findOpen: false,
    narrow: true,
    pane: 'editor' as 'folders' | 'list' | 'editor',
    backToList: vi.fn(async () => {
      fake.store.pane = 'list'
    }),
  },
  moveToBackground: vi.fn(async () => {}),
}))
vi.mock('./store.svelte', () => ({ store: fake.store }))
vi.mock('./api', () => ({ isTauri: false, api: { moveToBackground: fake.moveToBackground } }))

const { handleBack } = await import('./backButton')

beforeEach(() => {
  document.body.innerHTML = ''
  Object.assign(fake.store, { menu: null, findOpen: false, narrow: true, pane: 'editor' })
  fake.store.backToList.mockClear()
  fake.moveToBackground.mockClear()
})

describe('Android Back', () => {
  it('goes note → list → folders, then puts Notter in the background', async () => {
    await handleBack()
    expect(fake.store.backToList).toHaveBeenCalledOnce()
    expect(fake.store.pane).toBe('list')
    await handleBack()
    expect(fake.store.pane).toBe('folders')
    expect(fake.moveToBackground).not.toHaveBeenCalled()
    await handleBack()
    expect(fake.moveToBackground).toHaveBeenCalledOnce()
  })

  it('closes a menu or the find bar first, and stays on the note', async () => {
    fake.store.menu = { x: 0, y: 0, items: [] }
    await handleBack()
    expect(fake.store.menu).toBeNull()
    fake.store.findOpen = true
    await handleBack()
    expect(fake.store.findOpen).toBe(false)
    expect(fake.store.pane).toBe('editor')
    expect(fake.store.backToList).not.toHaveBeenCalled()
  })

  it('sends Esc to an open dialog or popup instead of leaving the note', async () => {
    document.body.innerHTML = '<div role="dialog"><input id="field"></div>'
    const field = document.getElementById('field') as HTMLInputElement
    field.focus()
    const seen: string[] = []
    window.addEventListener('keydown', (e) => seen.push(e.key), { once: true })
    await handleBack()
    expect(seen).toEqual(['Escape'])
    expect(fake.store.pane).toBe('editor')
    expect(fake.store.backToList).not.toHaveBeenCalled()
  })

  it('in the wide layout (landscape, tablet) Back puts Notter in the background', async () => {
    fake.store.narrow = false
    await handleBack()
    expect(fake.store.backToList).not.toHaveBeenCalled()
    expect(fake.moveToBackground).toHaveBeenCalledOnce()
  })
})
