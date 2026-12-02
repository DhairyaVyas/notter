import { describe, expect, it } from 'vitest'
import { imageType, isLockedFileHref, lockedFileHrefs, passwordStrength, toBase64 } from './locked'

const KEY = 'A'.repeat(42) + 'Q'

describe('links to encrypted files', () => {
  it('are told apart from other links', () => {
    expect(isLockedFileHref(`../_attachments/01jx.locked#k=${KEY}`)).toBe(true)
    expect(isLockedFileHref(`_attachments/01jx.locked#k=${KEY}`)).toBe(true)
    expect(isLockedFileHref('../_attachments/01jx.png')).toBe(false)
    expect(isLockedFileHref('../_attachments/01jx.locked')).toBe(false)
    expect(isLockedFileHref(`../elsewhere/01jx.locked#k=${KEY}`)).toBe(false)
    expect(isLockedFileHref(`../../_attachments/a.locked#k=${KEY}x`)).toBe(false)
  })

  it('are found in Markdown', () => {
    const md = `# T\n\n![a|300](../_attachments/a.locked#k=${KEY})\n[f.pdf](<../_attachments/b.locked#k=${KEY}>)\n![p](../_attachments/c.png)\n![a again](../_attachments/a.locked#k=${KEY} "t")\n`
    expect(lockedFileHrefs(md)).toEqual([`../_attachments/a.locked#k=${KEY}`, `../_attachments/b.locked#k=${KEY}`])
  })
})

describe('picture types', () => {
  it('spots SVG (sketches) and leaves the rest to the browser', () => {
    const enc = (s: string) => new TextEncoder().encode(s)
    expect(imageType(enc('<svg xmlns="http://www.w3.org/2000/svg"></svg>'))).toBe('image/svg+xml')
    expect(imageType(enc('﻿<?xml version="1.0"?>\n<!-- sketch -->\n<svg viewBox="0 0 1 1"/>'))).toBe('image/svg+xml')
    expect(imageType(new Uint8Array([0x89, 0x50, 0x4e, 0x47]))).toBe('')
    expect(imageType(enc('<html><svg></svg></html>'))).toBe('')
  })
})

describe('base64', () => {
  it('handles big files in pieces', () => {
    const big = new Uint8Array(200_000).map((_, i) => i % 251)
    const back = Uint8Array.from(atob(toBase64(big)), (c) => c.charCodeAt(0))
    expect(back).toEqual(big)
    expect(toBase64(new Uint8Array([1, 2, 255]))).toBe('AQL/')
  })
})

describe('password strength', () => {
  it('asks for 8 characters and points out easy ones', () => {
    expect(passwordStrength('').score).toBe(0)
    expect(passwordStrength('1234567').label).toMatch(/at least 8/)
    for (const weak of ['12345678', 'password1', 'aaaaaaaa', 'abcdefgh', 'hgfedcba', 'qwertyuiop']) {
      expect(passwordStrength(weak).score, weak).toBe(1)
    }
    expect(passwordStrength('tulips42').score).toBe(1)
    expect(passwordStrength('tulips42!x').score).toBe(2)
    expect(passwordStrength('Tulips-in-Spring-42').score).toBe(3)
    expect(passwordStrength('correct horse battery').score).toBe(3)
  })
})
