import { describe, expect, it } from 'vitest'
import { questionText, type DeleteQuestion } from './syncQuestion'

const q = (over: Partial<DeleteQuestion>): DeleteQuestion => ({
  token: 't',
  count: 143,
  fromHere: 0,
  titles: [],
  devices: [],
  ...over,
})

describe('questionText', () => {
  it('says how many, from where, with examples', () => {
    const t = questionText(q({ devices: ['Laptop'], titles: ['Bank', 'Ideas', 'Trip'] }))
    expect(t.title).toBe('Sync wants to delete 143 notes')
    expect(t.why).toBe('They were deleted on “Laptop”.')
    expect(t.examples).toBe('For example: Bank, Ideas, Trip, …')
    expect(t.keep).toContain('Nothing is deleted')
    expect(t.remove).toContain('Recently Deleted')
  })

  it('names several devices, or none', () => {
    expect(questionText(q({ devices: ['Laptop', 'Phone', 'Tablet'] })).why).toBe(
      'They were deleted on “Laptop”, “Phone” and “Tablet”.',
    )
    expect(questionText(q({})).why).toBe('They were deleted on another device.')
    expect(questionText(q({ count: 1, titles: ['Bank'] })).title).toBe('Sync wants to delete 1 note')
    expect(questionText(q({ count: 1, titles: ['Bank'] })).examples).toBe('For example: Bank.')
    expect(questionText(q({ titles: [] })).examples).toBe('')
  })

  it('explains notes that disappeared from this device', () => {
    expect(questionText(q({ count: 15, fromHere: 15 })).why).toContain('no longer in the notes folder on this device')
    expect(questionText(q({ count: 15, fromHere: 3, devices: ['Phone'] })).why).toBe(
      '12 notes were deleted on “Phone”. 3 notes are no longer in the notes folder on this device.',
    )
  })
})
