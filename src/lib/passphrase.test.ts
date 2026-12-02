import { describe, expect, it } from 'vitest'
import { MIN_NEW_PASSPHRASE, passphraseStrength } from './passphrase'

describe('passphraseStrength', () => {
  it('asks for 12 characters', () => {
    expect(MIN_NEW_PASSPHRASE).toBe(12)
    expect(passphraseStrength('').level).toBe(0)
    const s = passphraseStrength('elevenchars')
    expect(s.level).toBe(0)
    expect(s.label).toBe('Too short')
    expect(s.hint).toContain('12 characters (11 so far)')
    // Characters, not UTF-16 units: an emoji counts once.
    expect(passphraseStrength('😀😀😀😀😀😀😀😀😀😀😀').hint).toContain('(11 so far)')
  })

  it('catches common patterns', () => {
    expect(passphraseStrength('password1234').level).toBe(1)
    expect(passphraseStrength('aaaaaaaaaaaaaaaa').level).toBe(1)
    expect(passphraseStrength('abcabcabcabcabc').level).toBe(1)
    expect(passphraseStrength('MyQwertyKeyboard!').level).toBe(1)
  })

  it('likes length and words', () => {
    expect(passphraseStrength('twelve chars').level).toBe(2)
    expect(passphraseStrength('maple river candle tuesday').level).toBe(3)
    expect(passphraseStrength('Tr0ub4dor&3xyzab').level).toBe(3)
    expect(passphraseStrength('correcthorsebatterystaple').level).toBe(3)
  })
})
