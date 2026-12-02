// Helpers for locked notes in the UI: links to encrypted pictures and files,
// and the password rules.
//
// A picture or file in a locked note is stored encrypted as
// `_attachments/<id>.locked`; the link to it carries its key after "#k=" and
// only ever lives inside the note's encrypted text (see crate::lock in Rust).
// The editor shows such pictures through a `blob:` address made from bytes the
// app decrypts in memory; nothing decrypted is written to disk for that.

/** New passwords need at least this many characters (older, shorter ones keep working). */
export const MIN_PASSWORD = 8

/** Is `href` a link to an encrypted picture or file (`…/_attachments/x.locked#k=…`)? */
export function isLockedFileHref(href: string): boolean {
  return /(^|\/)_attachments\/[^/#?]+\.locked#k=[A-Za-z0-9_-]{43}$/.test(href.trim())
}

/** Links to encrypted files in a note's Markdown: `](…x.locked#k=…)`. */
export function lockedFileHrefs(markdown: string): string[] {
  const out = new Set<string>()
  for (const m of markdown.matchAll(/\]\(<?([^()\s<>]*_attachments\/[^()\s<>#]+\.locked#k=[A-Za-z0-9_-]{43})/g)) {
    out.add(m[1])
  }
  return [...out]
}

/** A picture's type from its first bytes. Only SVG needs it said (browsers
 *  find out PNG, JPEG, GIF, WebP… by themselves). */
export function imageType(bytes: Uint8Array): string {
  const head = new TextDecoder().decode(bytes.subarray(0, 512)).replace(/^﻿/, '').trimStart()
  return /^(<\?xml[^>]*>\s*)?(<!--[\s\S]*?-->\s*)*(<!DOCTYPE svg[^>]*>\s*)?<svg[\s>]/i.test(head) ? 'image/svg+xml' : ''
}

/** Base64 of `bytes`, a piece at a time (a big photo at once would overflow the call stack). */
export function toBase64(bytes: Uint8Array): string {
  let bin = ''
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  }
  return btoa(bin)
}

export type Strength = { score: 0 | 1 | 2 | 3; label: string }

/**
 * A simple hint how hard a password is to guess: length plus the kinds of
 * characters used, with common patterns (all one character, a run like
 * "12345678", a well-known password) counted as weak.
 */
export function passwordStrength(pw: string): Strength {
  const len = [...pw].length
  if (len === 0) return { score: 0, label: '' }
  if (len < MIN_PASSWORD) return { score: 0, label: `Too short: use at least ${MIN_PASSWORD} characters` }
  const lower = pw.toLowerCase()
  const common = /^(password|passwort|qwerty|azerty|letmein|welcome|iloveyou|admin|abc123|111111|123123)/.test(lower)
  const sameChar = /^(.)\1*$/.test(pw)
  const run = '0123456789abcdefghijklmnopqrstuvwxyz'
  const sequence = run.includes(lower) || [...run].reverse().join('').includes(lower)
  if (common || sameChar || sequence) return { score: 1, label: 'Weak: easy to guess' }
  const kinds = [/[a-z]/, /[A-Z]/, /[0-9]/, /[^A-Za-z0-9]/].filter((r) => r.test(pw)).length
  if (len >= 16 || (len >= 12 && kinds >= 3)) return { score: 3, label: 'Strong' }
  if (len >= 10 || kinds >= 3) return { score: 2, label: 'Good' }
  return { score: 1, label: 'Weak: make it longer, or mix in numbers and symbols' }
}
