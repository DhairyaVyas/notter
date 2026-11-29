import { describe, expect, it } from 'vitest'
import type { NoteMeta, Reminder } from './api'
import { mockInvoke } from './mock'

// The browser mock lists reminders like the Rust index, so the sidebar's
// Reminders list can be built and tried in a browser.
describe('mock backend: reminders', () => {
  const call = <T>(cmd: string, args?: Record<string, unknown>) => mockInvoke<T>(cmd, args)
  const create = (folder: string, body: string) => call<NoteMeta>('create_note', { folder, body })
  const mine = async (ids: string[]) => (await call<Reminder[]>('list_reminders')).filter((r) => ids.includes(r.id))

  it('lists reminders not ticked off, soonest first', async () => {
    const a = await create(
      '',
      '# Zeta errands\n\n- [ ] Call the **dentist** ⏰ 2031-12-01 09:00\n- [x] Paid ⏰ 2031-11-01\n\n`⏰ 2031-10-01 08:00` is code\n\nTrip ⏳ 2031-12-25\n',
    )
    const b = await create('Work', '# Zeta report\n\nSend it ⏰ 2031-11-15\n')
    expect(a.flags & 32).toBe(32)
    expect((await mine([a.id, b.id])).map((r) => [r.title, r.due, r.timed, r.text])).toEqual([
      ['Zeta report', '2031-11-15 09:00', false, 'Send it'],
      ['Zeta errands', '2031-12-01 09:00', true, 'Call the dentist'],
    ])
    // Ticked: gone (and the note no longer has:reminder).
    const ticked = await call<NoteMeta>('save_note', { id: a.id, body: '# Zeta errands\n\n- [x] Call the dentist ⏰ 2031-12-01 09:00\n' })
    expect(ticked.flags & 32).toBe(0)
    expect((await mine([a.id, b.id])).map((r) => r.id)).toEqual([b.id])
    // Recently Deleted: none.
    await call('trash_note', { id: b.id })
    expect(await mine([a.id, b.id])).toEqual([])
    expect(await call('take_reminder_tap')).toBeNull()
    expect(await call('reminder_permission', { request: true })).toEqual({ granted: true, canOpenSettings: false })
  })
})
