import { describe, expect, it } from 'vitest'
import { countWords, readingTime, textStats, WORDS_PER_MINUTE } from './wordcount'

describe('word count', () => {
  it('counts words between spaces, not punctuation', () => {
    expect(countWords('')).toBe(0)
    expect(countWords('   ')).toBe(0)
    expect(countWords('Hello world')).toBe(2)
    expect(countWords("  Don't stop — it's well-known, e-mail me at 3.14 pm!  ")).toBe(9)
    expect(countWords('one\ntwo\tthree')).toBe(3)
    expect(countWords('- [ ] • * 1. —')).toBe(1) // only "1." has a digit
    expect(countWords('Crème brûlée, naïve café')).toBe(4)
    expect(countWords('#tag [[Some note]] https://example.com/a?b=c')).toBe(4)
  })

  it('counts each Chinese and Japanese character as a word', () => {
    expect(countWords('我爱北京')).toBe(4)
    expect(countWords('私はコーヒーが好きです。')).toBe(11) // 私 は コ ー ヒ ー が 好 き で す; "。" isn't a word
    expect(countWords('東京に行きます in 2026 年')).toBe(10)
    expect(countWords('「日本」、')).toBe(2)
    // Korean is written with spaces: counted by spaces.
    expect(countWords('안녕하세요 세계')).toBe(2)
  })

  it('counts characters as people see them', () => {
    const s = textStats(['Café 👍🏽', 'é ok'])
    expect(s.characters).toBe(6 + 4)
    expect(s.charactersNoSpaces).toBe(5 + 3)
    expect(textStats(['日本語 テキスト']).characters).toBe(8)
  })

  it('counts paragraphs with text, and reading time', () => {
    const s = textStats(['Title', '', '  ', 'Some words here.', 'Line one\nline two'])
    expect(s).toEqual({
      words: 8,
      characters: 5 + 16 + 17,
      charactersNoSpaces: 5 + 14 + 14,
      paragraphs: 3,
      readingMinutes: 8 / WORDS_PER_MINUTE,
    })
    expect(textStats([])).toEqual({ words: 0, characters: 0, charactersNoSpaces: 0, paragraphs: 0, readingMinutes: 0 })
  })

  it('says the reading time in words', () => {
    expect(readingTime(0)).toBe('—')
    expect(readingTime(0.2)).toBe('Less than a minute')
    expect(readingTime(1)).toBe('1 minute')
    expect(readingTime(4.6)).toBe('5 minutes')
    expect(readingTime(60)).toBe('1 hour')
    expect(readingTime(125)).toBe('2 hours 5 minutes')
    expect(readingTime(61)).toBe('1 hour 1 minute')
  })
})
