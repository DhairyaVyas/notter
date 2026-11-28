import { describe, expect, it } from 'vitest'
import type { LockStatus, NoteDoc, NoteMeta, Reencrypted, SearchHit, Snapshot } from './api'
import { mockInvoke, mockListen } from './mock'

// The browser mock must behave like the Rust backend for locked notes, so the
// UI can be built and tested against it.
describe('mock backend: locked notes', () => {
  it('follows the same state machine as the app', async () => {
    const call = <T>(cmd: string, args?: Record<string, unknown>) => mockInvoke<T>(cmd, args)
    const events: LockStatus[] = []
    mockListen('lock-status', (s) => events.push(s as LockStatus))

    expect(await call<LockStatus>('lock_status')).toEqual({ hasPassword: false, unlocked: false, hint: null })
    const note = await call<NoteMeta>('create_note', { folder: '', body: '# Vault\n\nsecret words\n' })
    await expect(call('lock_note', { id: note.id })).rejects.toThrow('Enter the password')
    await expect(call('lock_note', { id: note.id, password: 'x' })).rejects.toThrow('No password')
    await expect(call('unlock_session', { password: 'x' })).rejects.toThrow('No password')

    // Setup unlocks the session.
    const s = await call<LockStatus>('set_lock_password', { password: 'pw', hint: ' a hint ' })
    expect(s).toEqual({ hasPassword: true, unlocked: true, hint: 'a hint' })
    expect(events.at(-1)).toEqual(s)
    await expect(call('set_lock_password', { password: 'other', hint: '' })).rejects.toThrow('already set')

    const locked = await call<NoteMeta>('lock_note', { id: note.id })
    expect(locked.locked).toBe(true)
    expect(locked.preview).toBe('')
    expect(locked.title).toBe('Vault')
    const raw = await call<NoteDoc>('read_note', { id: note.id })
    expect(raw.body).not.toContain('secret')
    expect(raw.body).toContain('~~~notter-locked')
    expect((await call<SearchHit[]>('search', { query: 'secret' })).length).toBe(0)
    expect((await call<SearchHit[]>('search', { query: 'vault' })).map((h) => h.id)).toEqual([note.id])
    await expect(call('save_note', { id: note.id, body: 'oops' })).rejects.toThrow('locked')

    expect((await call<NoteDoc>('read_locked_note', { id: note.id })).body).toBe('# Vault\n\nsecret words\n')
    const saved = await call<NoteMeta>('save_locked_note', { id: note.id, body: '# Safe\n\nmore secrets\n' })
    expect(saved.title).toBe('Safe')

    // Lock now: reading needs the password again.
    expect((await call<LockStatus>('lock_session')).unlocked).toBe(false)
    expect(events.at(-1)?.unlocked).toBe(false)
    await expect(call('read_locked_note', { id: note.id })).rejects.toThrow('Enter the password')
    await expect(call('save_locked_note', { id: note.id, body: 'x' })).rejects.toThrow('Enter the password')
    await expect(call('read_locked_note', { id: note.id, password: 'nope' })).rejects.toThrow('Wrong password.')
    expect((await call<NoteDoc>('read_locked_note', { id: note.id, password: 'pw' })).body).toBe('# Safe\n\nmore secrets\n')
    expect(events.at(-1)?.unlocked).toBe(true)

    // A wrong password doesn't lock an unlocked session.
    await expect(call('unlock_session', { password: 'nope' })).rejects.toThrow('Wrong password.')
    expect((await call<LockStatus>('lock_status')).unlocked).toBe(true)

    // Password change.
    await expect(call('change_lock_password', { oldPassword: 'x', newPassword: 'new', hint: '' })).rejects.toThrow(
      'current password is wrong',
    )
    const r = await call<Reencrypted>('change_lock_password', { oldPassword: 'pw', newPassword: 'new', hint: '' })
    expect(r).toEqual({ reencrypted: 1, skipped: [] })
    await call('lock_session')
    await expect(call('unlock_session', { password: 'pw' })).rejects.toThrow('Wrong password.')
    expect((await call<LockStatus>('unlock_session', { password: 'new' })).unlocked).toBe(true)

    // Remove the lock: a normal note again.
    const plain = await call<NoteMeta>('remove_note_lock', { id: note.id })
    expect(plain.locked).toBe(false)
    expect(plain.preview).toBe('more secrets')
    expect((await call<NoteDoc>('read_note', { id: note.id })).body).toBe('# Safe\n\nmore secrets\n')
    await expect(call('read_locked_note', { id: note.id })).rejects.toThrow("isn't locked")
    const snap = await call<Snapshot>('list_notes')
    expect(snap.notes.every((m) => typeof m.locked === 'boolean')).toBe(true)
  })
})
