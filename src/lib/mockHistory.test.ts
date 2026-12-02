import { afterEach, describe, expect, it, vi } from 'vitest'
import type { DeletedNoteWithHistory, LockStatus, NoteDoc, NoteMeta, NoteVersion, VersionDoc } from './api'
import { mockInvoke } from './mock'

// The browser mock keeps version history by the same rules as the Rust side,
// so the history UI can be built and tested against it.
const call = <T>(cmd: string, args?: Record<string, unknown>) => mockInvoke<T>(cmd, args)
const MIN = 60_000

afterEach(() => {
  vi.useRealTimers()
})

describe('mock backend: version history', () => {
  it('keeps one version per 10 minutes of editing and restores', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    const note = await call<NoteMeta>('create_note', { folder: '', body: '# Plan\n' })
    expect(await call<NoteVersion[]>('list_versions', { id: note.id })).toEqual([])

    await call('save_note', { id: note.id, body: '# Plan\n\none\n' })
    vi.advanceTimersByTime(MIN)
    await call('save_note', { id: note.id, body: '# Plan\n\none two\n' })
    let list = await call<NoteVersion[]>('list_versions', { id: note.id })
    // The text from before editing, and the editing period's (current) text.
    expect(list.map((v) => [v.reason, v.current])).toEqual([
      ['edit', true],
      ['edit', false],
    ])
    expect((await call<VersionDoc>('read_version', { id: note.id, ts: list[0].ts })).body).toBe('# Plan\n\none two\n')

    vi.advanceTimersByTime(11 * MIN)
    await call('save_note', { id: note.id, body: '# Plan B\n' })
    list = await call<NoteVersion[]>('list_versions', { id: note.id })
    expect(list.map((v) => v.title)).toEqual(['Plan B', 'Plan', 'Plan'])

    // Restore the first text; what was there is kept first (unless it already is the newest).
    const restored = await call<NoteMeta>('restore_version', { id: note.id, ts: list[2].ts })
    expect(restored.title).toBe('Plan')
    expect((await call<NoteDoc>('read_note', { id: note.id })).body).toBe('# Plan\n')
    list = await call<NoteVersion[]>('list_versions', { id: note.id })
    expect(list).toHaveLength(3)
    expect(list[2].current).toBe(true)
    await expect(call('read_version', { id: note.id, ts: 1 })).rejects.toThrow('version not found')
  })

  it('remembers notes deleted permanently and brings them back', async () => {
    const seeded = await call<DeletedNoteWithHistory[]>('deleted_notes_with_history')
    expect(seeded.map((d) => d.title)).toEqual(['Packing list'])

    const note = await call<NoteMeta>('create_note', { folder: 'Work', body: '# Old draft\n\ntext\n' })
    await call('trash_note', { id: note.id })
    await call('empty_trash')
    const gone = await call<DeletedNoteWithHistory[]>('deleted_notes_with_history')
    expect(gone[0]).toMatchObject({ id: note.id, title: 'Old draft', versions: 1, locked: false })

    const [v] = await call<NoteVersion[]>('list_versions', { id: note.id })
    expect(v.reason).toBe('delete')
    const back = await call<NoteMeta>('restore_version', { id: note.id, ts: v.ts })
    expect(back).toMatchObject({ id: note.id, folder: 'Work', title: 'Old draft', deleted: null })
    expect((await call<DeletedNoteWithHistory[]>('deleted_notes_with_history')).map((d) => d.id)).not.toContain(note.id)
  })

  it('keeps locked notes encrypted', async () => {
    const note = await call<NoteMeta>('create_note', { folder: '', body: '# Vault\n\nPIN 1234\n' })
    await call('save_note', { id: note.id, body: '# Vault\n\nPIN 4321\n' })
    await call<LockStatus>('set_lock_password', { password: 'password 1', hint: '' })
    await call('lock_note', { id: note.id })
    // Locking drops the plain versions.
    expect(await call<NoteVersion[]>('list_versions', { id: note.id })).toEqual([])

    await call('save_locked_note', { id: note.id, body: '# Vault\n\nPIN 1111\n' })
    const list = await call<NoteVersion[]>('list_versions', { id: note.id })
    expect(list.map((v) => v.locked)).toEqual([true, true])
    const old = list[1]
    const raw = await call<VersionDoc>('read_version', { id: note.id, ts: old.ts })
    expect(raw.locked).toBe(true)
    expect(raw.body).not.toContain('4321')

    await call('lock_session')
    await expect(call('read_locked_version', { id: note.id, ts: old.ts })).rejects.toThrow('Enter the password')
    const doc = await call<VersionDoc>('read_locked_version', { id: note.id, ts: old.ts, password: 'password 1' })
    expect(doc.body).toBe('# Vault\n\nPIN 4321\n')

    await call('restore_version', { id: note.id, ts: old.ts })
    expect((await call<NoteDoc>('read_locked_note', { id: note.id })).body).toBe('# Vault\n\nPIN 4321\n')

    // A locked version can't go into a note that isn't locked any more.
    await call('remove_note_lock', { id: note.id })
    await expect(call('restore_version', { id: note.id, ts: list[0].ts })).rejects.toThrow('Lock the note again')
  })
})
