import { describe, expect, it } from 'vitest'
import { groupLabel, rowDate } from './dates'
import { fold, highlight, markdownToPlain, searchTerms } from './text'

describe('search highlighting', () => {
  it('folds case and accents', () => {
    expect(fold('Café CRÈME')).toBe('cafe creme')
    expect(searchTerms('  Café  crème ')).toEqual(['cafe', 'creme'])
  })

  it('marks matches in the original text', () => {
    const segs = highlight('Un café crème', ['cafe'])
    expect(segs).toEqual([
      { text: 'Un ', match: false },
      { text: 'café', match: true },
      { text: ' crème', match: false },
    ])
  })

  it('handles several terms, repeats and no terms', () => {
    const marked = highlight('ab ab cd', ['ab', 'cd'])
      .filter((s) => s.match)
      .map((s) => s.text)
    expect(marked).toEqual(['ab', 'ab', 'cd'])
    expect(highlight('plain', [])).toEqual([{ text: 'plain', match: false }])
  })
})

describe('date groups', () => {
  const now = new Date(2026, 10, 28, 15, 0).getTime()
  const day = 86_400_000
  it('groups like the spec', () => {
    expect(groupLabel(now - 60_000, now)).toBe('Today')
    expect(groupLabel(now - 2 * day, now)).toBe('Previous 7 Days')
    expect(groupLabel(now - 20 * day, now)).toBe('Previous 30 Days')
    expect(groupLabel(new Date(2026, 3, 2).getTime(), now)).toMatch(/April/)
    expect(groupLabel(new Date(2024, 3, 2).getTime(), now)).toMatch(/2024/)
  })
  it('shows a time for today', () => {
    expect(rowDate(now - 60_000, now)).toMatch(/\d/)
  })
})


describe('markdownToPlain', () => {
  it('drops Markdown syntax but keeps the meaning', () => {
    const md = [
      '# Shopping',
      '',
      '- [ ] Milk',
      '- [x] Coffee',
      '* bullet',
      '- dash',
      '1. first',
      '> quoted',
      '**bold**, *italic*, _under_, snake_case_name, ~~gone~~, `code`, <u>u</u>',
      '[site](https://example.com) and [https://a.b](https://a.b) ![pic](x.png)',
      '',
      '| a | b |',
      '| --- | --- |',
      '| 1 | 2 |',
      '```',
      '**not touched**',
      '```',
      '1\\. escaped',
    ].join('\n')
    expect(markdownToPlain(md)).toBe(
      [
        'Shopping',
        '',
        '☐ Milk',
        '☑ Coffee',
        '• bullet',
        '- dash',
        '1. first',
        'quoted',
        'bold, italic, under, snake_case_name, gone, code, u',
        'site (https://example.com) and https://a.b pic',
        '',
        '| a | b |',
        '| 1 | 2 |',
        '**not touched**',
        '1. escaped',
        '',
      ].join('\n'),
    )
  })

  it('reads callouts, columns and highlights as text', () => {
    const md = [
      '> [!WARNING] Careful',
      '> Body',
      '',
      '<div class="columns">',
      '',
      'Left ==marked==',
      '',
      '<!-- column -->',
      '',
      '<mark style="background: #BBFABBA6;">green</mark> <span style="color: #E5484D;">red</span>',
      '',
      '</div>',
      '',
      'a == b and x==y==z',
    ].join('\n')
    expect(markdownToPlain(md)).toBe('Warning: Careful\nBody\n\nLeft marked\n\ngreen red\n\na == b and x==y==z\n')
  })
})
