// A simple strength hint for the end-to-end sync passphrase (Settings → Sync).
// Rough on purpose: length counts most, and a few common patterns are caught.

/** New encrypted sync storage needs at least this many characters (same as the app's core). */
export const MIN_NEW_PASSPHRASE = 12

export interface Strength {
  /** 0 = too short for new storage, 1 = weak, 2 = good, 3 = strong. */
  level: 0 | 1 | 2 | 3
  label: string
  /** One plain sentence for under the field. */
  hint: string
}

const COMMON = [
  'password',
  'passwort',
  'qwerty',
  'azerty',
  '123456',
  'abcdef',
  'letmein',
  'iloveyou',
  'notter',
  'welcome',
]

export function passphraseStrength(p: string): Strength {
  const chars = [...p]
  const n = chars.length
  if (n < MIN_NEW_PASSPHRASE) {
    return {
      level: 0,
      label: 'Too short',
      hint: `Use at least ${MIN_NEW_PASSPHRASE} characters (${n} so far). A few unrelated words work well. A shorter passphrase is only accepted for sync storage that already uses it.`,
    }
  }
  const lower = p.toLowerCase()
  const distinct = new Set(chars).size
  const kinds = [/[a-z]/, /[A-Z]/, /[0-9]/, /[^A-Za-z0-9]/].filter((r) => r.test(p)).length
  const words = p
    .trim()
    .split(/[\s\-_.]+/)
    .filter((w) => w.length >= 3).length
  const weak = distinct <= 4 || COMMON.some((c) => lower.includes(c)) || /^(.{1,3})\1+$/.test(p)
  if (weak) {
    return { level: 1, label: 'Weak', hint: 'Easy to guess: avoid common words and repeated characters.' }
  }
  if (n >= 20 || (n >= 16 && (kinds >= 3 || words >= 4))) {
    return {
      level: 3,
      label: 'Strong',
      hint: 'Strong. Keep it somewhere safe: without it the synced copy can’t be read.',
    }
  }
  return { level: 2, label: 'Good', hint: 'Good. Longer is even better (four or more words).' }
}
