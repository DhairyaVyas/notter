// Smart dates: what the finder reads, and what it leaves alone.

import { describe, expect, it } from 'vitest'
import { formatDate } from './dateformat'
import { dayFirst, findSmartDates } from './smartdates'

/** Wednesday 9 December 2026, 14:05. */
const NOW = new Date(2026, 11, 9, 14, 5)

const found = (text: string, dayFirstOrder = true) =>
  findSmartDates(text, NOW, dayFirstOrder).map(
    (d) => `"${text.slice(d.from, d.to)}" ${formatDate(d.date, d.timed ? 'ddd YYYY-MM-DD HH:mm' : 'ddd YYYY-MM-DD')}`,
  )

describe('smart dates', () => {
  it('reads dates written with numbers', () => {
    expect(found('Due 2026-12-25.')).toEqual(['"2026-12-25" Fri 2026-12-25'])
    expect(found('on 25/12/2026 or 25.12.2026')).toEqual(['"25/12/2026" Fri 2026-12-25', '"25.12.2026" Fri 2026-12-25'])
    // Day or month first as the user writes dates, unless only one works.
    expect(found('03/04/27')).toEqual(['"03/04/27" Sat 2027-04-03'])
    expect(found('03/04/27', false)).toEqual(['"03/04/27" Thu 2027-03-04'])
    expect(found('12/25/2026')).toEqual(['"12/25/2026" Fri 2026-12-25'])
    expect(found('25/12/2026', false)).toEqual(['"25/12/2026" Fri 2026-12-25'])
  })

  it('reads dates with month names, with or without a year', () => {
    expect(found('Party on 25 Dec!')).toEqual(['"25 Dec" Fri 2026-12-25'])
    expect(found('the 25th of December 2027')).toEqual(['"25th of December 2027" Sat 2027-12-25'])
    expect(found('Fri 25 Dec')).toEqual(['"Fri 25 Dec" Fri 2026-12-25'])
    expect(found('Friday, 25 December')).toEqual(['"Friday, 25 December" Fri 2026-12-25'])
    expect(found('dec 25, 2027 and DECEMBER 31')).toEqual(['"dec 25, 2027" Sat 2027-12-25', '"DECEMBER 31" Thu 2026-12-31'])
    expect(found('Sept 3rd')).toEqual(['"Sept 3rd" Fri 2027-09-03'])
    // Without a year: this year's, unless that was over a week ago.
    expect(found('since 3 Dec')).toEqual(['"3 Dec" Thu 2026-12-03'])
    expect(found('1 Dec')).toEqual(['"1 Dec" Wed 2027-12-01'])
    expect(found('3 Mar')).toEqual(['"3 Mar" Wed 2027-03-03'])
  })

  it('reads days said in words', () => {
    expect(found('call tomorrow')).toEqual(['"tomorrow" Thu 2026-12-10'])
    expect(found('next Friday')).toEqual(['"next Friday" Fri 2026-12-11'])
    expect(found('next wed, this wed')).toEqual(['"next wed" Wed 2026-12-16', '"this wed" Wed 2026-12-09'])
    expect(found('next week')).toEqual(['"next week" Mon 2026-12-14'])
    expect(found('in 3 days, in 2 weeks, in 1 month')).toEqual([
      '"in 3 days" Sat 2026-12-12',
      '"in 2 weeks" Wed 2026-12-23',
      '"in 1 month" Sat 2027-01-09',
    ])
  })

  it('takes a time written after the date', () => {
    expect(found('Dentist 25 Dec 5pm')).toEqual(['"25 Dec 5pm" Fri 2026-12-25 17:00'])
    expect(found('tomorrow at 9:30 am')).toEqual(['"tomorrow at 9:30 am" Thu 2026-12-10 09:30'])
    expect(found('Dec 25, 17:45')).toEqual(['"Dec 25, 17:45" Fri 2026-12-25 17:45'])
    expect(found('next friday @ 12am')).toEqual(['"next friday @ 12am" Fri 2026-12-11 00:00'])
    expect(found('2026-12-25 18:00')).toEqual(['"2026-12-25 18:00" Fri 2026-12-25 18:00'])
    // A bare number isn't a time.
    expect(found('25 Dec 3 people')).toEqual(['"25 Dec" Fri 2026-12-25'])
    expect(found('25 Dec 13pm')).toEqual(['"25 Dec" Fri 2026-12-25'])
  })

  it('leaves other numbers and words alone', () => {
    for (const text of [
      '1/2 cup',
      'v1.2.2026',
      '3.14',
      'Room 25',
      'may I come',
      'March on',
      'in 3 hours',
      'this is next',
      'abc25 Dec',
      '31 Feb',
      '2026-13-01',
      'v2026-12-25',
      'page 25/12/2026/3',
      'Friday',
    ])
      expect(found(text), text).toEqual([])
  })

  it('knows which comes first in a date format', () => {
    expect(dayFirst('D MMM YYYY')).toBe(true)
    expect(dayFirst('DD/MM/YYYY')).toBe(true)
    expect(dayFirst('MM/DD/YYYY')).toBe(false)
    expect(dayFirst('dddd, MMMM D')).toBe(false)
    expect(dayFirst('YYYY-MM-DD')).toBe(false)
  })
})
