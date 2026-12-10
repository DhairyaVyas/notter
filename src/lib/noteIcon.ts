// A note's icon: an emoji at the start of its title ("# 🚀 Trip to Lisbon"),
// so it syncs with the note and shows in other apps too. ••• → Icon… sets or
// changes it (IconPicker.svelte). No UI here.

const LEADING = /^(?:\p{Regional_Indicator}{2}|\p{Extended_Pictographic}(?:️|⃣|\p{Emoji_Modifier})*(?:‍\p{Extended_Pictographic}(?:️|\p{Emoji_Modifier})*)*)/u

/** The emoji a title starts with, or null. */
export function leadingEmoji(title: string): string | null {
  return LEADING.exec(title.trimStart())?.[0] ?? null
}

/** The note's Markdown with `icon` at the start of its title (replacing one there), or without it (null). */
export function withIcon(md: string, icon: string | null): string {
  const nl = md.indexOf('\n')
  const first = nl < 0 ? md : md.slice(0, nl)
  const rest = nl < 0 ? '' : md.slice(nl)
  const m = /^(#{1,6}[ \t]+)?(.*)$/.exec(first)!
  const prefix = m[1] ?? (first.trim() ? '' : '# ')
  let title = m[2]
  const old = leadingEmoji(title)
  if (old) title = title.trimStart().slice(old.length).trimStart()
  const next = icon ? `${icon} ${title}`.trimEnd() + (title ? '' : ' ') : title
  return `${prefix}${next}${rest}`
}
