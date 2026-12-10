import { describe, expect, it } from 'vitest'
import { canHaveIcon, leadingEmoji, withIcon } from './noteIcon'

describe('note icons', () => {
  it('finds the emoji a title starts with', () => {
    expect(leadingEmoji('🚀 Launch')).toBe('🚀')
    expect(leadingEmoji('👩🏽‍💻 Work')).toBe('👩🏽‍💻')
    expect(leadingEmoji('🇵🇹 Lisbon')).toBe('🇵🇹')
    expect(leadingEmoji('❤️ Home')).toBe('❤️')
    expect(leadingEmoji('Launch 🚀')).toBeNull()
    expect(leadingEmoji('1. Steps')).toBeNull()
    expect(canHaveIcon('```\ncode')).toBe(false)
    expect(canHaveIcon('Plain')).toBe(true)
  })

  it('sets, changes and removes it on the title line', () => {
    expect(withIcon('# Trip to Lisbon\n\nText\n', '🇵🇹')).toBe('# 🇵🇹 Trip to Lisbon\n\nText\n')
    expect(withIcon('# 🇵🇹 Trip to Lisbon\n\nText\n', '✈️')).toBe('# ✈️ Trip to Lisbon\n\nText\n')
    expect(withIcon('# ✈️ Trip to Lisbon\n\nText\n', null)).toBe('# Trip to Lisbon\n\nText\n')
    expect(withIcon('Plain first line\nmore', '📝')).toBe('📝 Plain first line\nmore')
    expect(withIcon('', '📝')).toBe('# 📝 ')
  })

  it('keeps a first line that is a to-do, a list item or a quote what it is', () => {
    expect(withIcon('- [ ] Buy milk\nmore', '🥛')).toBe('- [ ] 🥛 Buy milk\nmore')
    expect(withIcon('- [ ] 🥛 Buy milk', null)).toBe('- [ ] Buy milk')
    expect(withIcon('1. Steps', '📋')).toBe('1. 📋 Steps')
    expect(withIcon('> Quote', '💬')).toBe('> 💬 Quote')
    // Code blocks and tables get none.
    expect(withIcon('```js\nx\n```', '🚀')).toBe('```js\nx\n```')
    expect(withIcon('| a | b |\n| - | - |', '🚀')).toBe('| a | b |\n| - | - |')
  })
})
