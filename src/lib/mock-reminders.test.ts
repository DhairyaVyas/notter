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

  it('gives the Calendar each day\'s reminders and countdowns', async () => {
    const n = await create(
      '',
      '# Zeta habits\n\nStretch ⏰ 2031-03-01 08:00 🔁 every day\n- [ ] Rent ⏰ 2031-03-02 10:00 🔁 every month\n- [x] Paid ⏰ 2031-03-02 11:00\nLaunch ⏳ 2031-03-03\nSober ⏱ 2031-01-01\n',
    )
    const got = (await call<Reminder[]>('calendar_reminders', { from: '2031-03-01 00:00', to: '2031-03-03 23:59' }))
      .filter((r) => r.id === n.id)
      .map((r) => [r.due, r.text, r.countdown, r.repeat])
    expect(got).toEqual([
      ['2031-03-01 08:00', 'Stretch', false, 'every day'],
      ['2031-03-02 08:00', 'Stretch', false, 'every day'],
      ['2031-03-02 10:00', 'Rent', false, 'every month'],
      ['2031-03-03 08:00', 'Stretch', false, 'every day'],
      // Without a time: at 9:00 that day.
      ['2031-03-03 09:00', 'Launch', true, ''],
    ])
  })
})
