// A note's icon: an emoji at the start of its title ("# 🚀 Trip to Lisbon"),
// so it syncs with the note and shows in other apps too. ••• → Icon… sets or
// changes it (IconPicker.svelte). On a first line that's a list item or a
// quote it goes after the marker ("- [ ] 🚀 Buy milk" stays a to-do); a note
// starting with a code block or a table gets none. No UI here.

const LEADING = /^(?:\p{Regional_Indicator}{2}|\p{Extended_Pictographic}(?:\uFE0F|\u20E3|\p{Emoji_Modifier})*(?:\u200D\p{Extended_Pictographic}(?:\uFE0F|\p{Emoji_Modifier})*)*)/u

/** A heading, list (with a checkbox) or quote marker at the start of a line. */
const MARKER = /^((?:>[ \t]*)*(?:#{1,6}[ \t]+|(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?)?)(.*)$/

/** The emoji a title starts with, or null. */
export function leadingEmoji(title: string): string | null {
  return LEADING.exec(title.trimStart())?.[0] ?? null
}

/** Whether the note's first line can hold an icon (not a code block, table or HTML). */
export function canHaveIcon(md: string): boolean {
  const first = md.split('\n', 1)[0].trimStart()
  return !/^(```|~~~|\||<)/.test(first)
}

/** The note's Markdown with `icon` at the start of its title (replacing one there), or without it (null). */
export function withIcon(md: string, icon: string | null): string {
  if (!canHaveIcon(md)) return md
  const nl = md.indexOf('\n')
  const first = nl < 0 ? md : md.slice(0, nl)
  const rest = nl < 0 ? '' : md.slice(nl)
  const m = MARKER.exec(first)!
  const prefix = m[1] || (first.trim() ? '' : '# ')
  let title = m[2]
  const old = leadingEmoji(title)
  if (old) title = title.trimStart().slice(old.length).trimStart()
  const next = icon ? `${icon} ${title}`.trimEnd() + (title ? '' : ' ') : title
  return `${prefix}${next}${rest}`
}
