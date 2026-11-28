import { describe, expect, it } from 'vitest'
import { DATE_PRESETS, DEFAULT_DATE_FORMAT, DEFAULT_TIME_FORMAT, TIME_PRESETS, formatDate, formatDateTime } from './dateformat'

// Saturday 28 November 2026, 09:05:07 (local time).
const date = new Date(2026, 10, 28, 9, 5, 7)
const at = (h: number, m: number) => new Date(2026, 0, 5, h, m, 0) // Monday 5 January 2026

describe('formatDate', () => {
  it('formats every token', () => {
    expect(formatDate(date, 'YYYY YY')).toBe('2026 26')
    expect(formatDate(date, 'MMMM MMM MM M')).toBe('November Nov 11 11')
    expect(formatDate(date, 'DD D dddd ddd')).toBe('28 28 Saturday Sat')
    expect(formatDate(date, 'HH H hh h mm ss A a')).toBe('09 9 09 9 05 07 AM am')
    expect(formatDate(at(7, 3), 'M/D MM/DD')).toBe('1/5 01/05')
  })

  it('formats the presets', () => {
    expect(DATE_PRESETS.map((p) => formatDate(date, p))).toEqual([
      '28 Nov 2026',
      '28 November 2026',
      'Saturday, 28 November 2026',
      'Nov 28, 2026',
      '28/11/2026',
      '11/28/2026',
      '2026-11-28',
    ])
    expect(TIME_PRESETS.map((p) => formatDate(new Date(2026, 10, 28, 14, 5, 9), p))).toEqual([
      '14:05',
      '2:05 PM',
      '14:05:09',
    ])
    expect(formatDate(date, DEFAULT_DATE_FORMAT)).toBe('28 Nov 2026')
    expect(formatDate(date, DEFAULT_TIME_FORMAT)).toBe('09:05')
    expect(formatDateTime(date, DEFAULT_DATE_FORMAT, DEFAULT_TIME_FORMAT)).toBe('28 Nov 2026 09:05')
  })

  it('keeps text in square brackets literally', () => {
    expect(formatDate(date, '[Today is] dddd')).toBe('Today is Saturday')
    expect(formatDate(date, '[YYYY-MM-DD] YYYY')).toBe('YYYY-MM-DD 2026')
    expect(formatDate(date, 'D[.] MMMM')).toBe('28. November')
    expect(formatDate(date, '[]D')).toBe('28')
    // Other characters pass through; letters that are tokens need brackets.
    expect(formatDate(date, 'D/M, [at] HH:mm')).toBe('28/11, at 09:05')
    expect(formatDate(date, 'D/M, at')).toBe('28/11, amt')
    // An unclosed bracket is ordinary text.
    expect(formatDate(date, '[x D')).toBe('[x 28')
  })

  it('handles 12-hour clock edges', () => {
    expect(formatDate(at(0, 0), 'h:mm A')).toBe('12:00 AM')
    expect(formatDate(at(0, 30), 'hh:mm a')).toBe('12:30 am')
    expect(formatDate(at(11, 59), 'h:mm A')).toBe('11:59 AM')
    expect(formatDate(at(12, 0), 'h:mm A')).toBe('12:00 PM')
    expect(formatDate(at(12, 45), 'h:mm a')).toBe('12:45 pm')
    expect(formatDate(at(13, 5), 'h:mm A')).toBe('1:05 PM')
    expect(formatDate(at(23, 59), 'hh:mm A')).toBe('11:59 PM')
    expect(formatDate(at(0, 7), 'HH:mm')).toBe('00:07')
  })
})
