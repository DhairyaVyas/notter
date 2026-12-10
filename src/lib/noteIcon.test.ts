import { describe, expect, it } from 'vitest'
import { leadingEmoji, withIcon } from './noteIcon'

describe('note icons', () => {
  it('finds the emoji a title starts with', () => {
    expect(leadingEmoji('🚀 Launch')).toBe('🚀')
    expect(leadingEmoji('👩🏽‍💻 Work')).toBe('👩🏽‍💻')
    expect(leadingEmoji('🇵🇹 Lisbon')).toBe('🇵🇹')
    expect(leadingEmoji('❤️ Home')).toBe('❤️')
    expect(leadingEmoji('Launch 🚀')).toBeNull()
    expect(leadingEmoji('1. Steps')).toBeNull()
  })

  it('sets, changes and removes it on the title line', () => {
    expect(withIcon('# Trip to Lisbon\n\nText\n', '🇵🇹')).toBe('# 🇵🇹 Trip to Lisbon\n\nText\n')
    expect(withIcon('# 🇵🇹 Trip to Lisbon\n\nText\n', '✈️')).toBe('# ✈️ Trip to Lisbon\n\nText\n')
    expect(withIcon('# ✈️ Trip to Lisbon\n\nText\n', null)).toBe('# Trip to Lisbon\n\nText\n')
    expect(withIcon('Plain first line\nmore', '📝')).toBe('📝 Plain first line\nmore')
    expect(withIcon('', '📝')).toBe('# 📝 ')
  })
})
