// How the v0.4 blocks and marks are written in Markdown (shared by the parser,
// the serializer and the editor extensions).
//
// - Columns: an HTML wrapper with blank lines, so the columns are ordinary
//   Markdown that other apps (GitHub, Obsidian, …) show one after the other:
//
//     <div class="columns">
//
//     Left column blocks
//
//     <!-- column -->
//
//     Right column blocks
//
//     </div>
//
//   Only these exact lines are read as columns (2 or 3 of them); anything else
//   stays raw HTML, as before.
// - Callouts: GitHub/Obsidian alerts, "> [!NOTE] Optional title" (any word,
//   any case; Obsidian's "-"/"+" fold sign kept).
// - Highlight: "==text==" (Obsidian, Typora); other highlight colours and text
//   colours as inline HTML with a style attribute (Obsidian's Highlightr
//   format), which other apps show in colour and GitHub shows as plain text.

export const COLUMNS_OPEN = '<div class="columns">'
export const COLUMN_BREAK = '<!-- column -->'
export const COLUMNS_CLOSE = '</div>'
export const MIN_COLUMNS = 2
export const MAX_COLUMNS = 3

/** "[!NOTE]", "[!tip]-", "[!warning]+ Title": type, fold sign, title. */
// (The title ends at its last non-space: ".*?" before "[ \t]*$" was quadratic on a long run of spaces.)
export const CALLOUT_MARKER = /^\[!([A-Za-z][\w-]*)\]([-+]?)(?:[ \t]+(.*\S))?[ \t]*$/

/** The five GitHub alert types. */
export type CalloutKind = 'note' | 'tip' | 'important' | 'warning' | 'caution'
export const CALLOUT_KINDS: readonly CalloutKind[] = ['note', 'tip', 'important', 'warning', 'caution']

// Obsidian's other callout types, shown with the closest of the five looks.
const CALLOUT_ALIASES: Record<string, CalloutKind> = {
  info: 'note',
  todo: 'note',
  abstract: 'note',
  summary: 'note',
  tldr: 'note',
  quote: 'note',
  cite: 'note',
  hint: 'tip',
  success: 'tip',
  check: 'tip',
  done: 'tip',
  example: 'important',
  question: 'warning',
  help: 'warning',
  faq: 'warning',
  attention: 'warning',
  danger: 'caution',
  error: 'caution',
  failure: 'caution',
  fail: 'caution',
  missing: 'caution',
  bug: 'caution',
}

/** The look of a callout type as written ("TIP", "hint", "Bug"). */
export function calloutKind(type: string): CalloutKind {
  const t = type.toLowerCase()
  return (CALLOUT_KINDS as readonly string[]).includes(t) ? (t as CalloutKind) : (CALLOUT_ALIASES[t] ?? 'note')
}

/** The label shown for a callout type: "Note", "Tip", or the type itself ("Info"). */
export function calloutLabel(type: string): string {
  const t = type.toLowerCase().replace(/[-_]+/g, ' ')
  return t ? t[0].toUpperCase() + t.slice(1) : 'Note'
}

// ------------------------------------------------------------------ colours

export interface ColorChoice {
  key: string
  label: string
  /** The colour written to the file. */
  value: string
}

/** Highlights; yellow is the default one, written as "==text==". */
export const HIGHLIGHT_COLORS: readonly ColorChoice[] = [
  { key: 'yellow', label: 'Yellow', value: '#FFF3A3A6' },
  { key: 'green', label: 'Green', value: '#BBFABBA6' },
  { key: 'blue', label: 'Blue', value: '#ADCCFFA6' },
  { key: 'pink', label: 'Pink', value: '#FFB8EBA6' },
  { key: 'purple', label: 'Purple', value: '#D2B3FFA6' },
  { key: 'red', label: 'Red', value: '#FF5582A6' },
]

/** Text colours: mid tones that read on light and dark backgrounds in other apps. */
export const TEXT_COLORS: readonly ColorChoice[] = [
  { key: 'red', label: 'Red', value: '#E5484D' },
  { key: 'orange', label: 'Orange', value: '#F76B15' },
  { key: 'green', label: 'Green', value: '#30A46C' },
  { key: 'blue', label: 'Blue', value: '#0090FF' },
  { key: 'purple', label: 'Purple', value: '#8E4EC6' },
  { key: 'gray', label: 'Grey', value: '#8B8D98' },
]

/**
 * `<mark style="background: X;">` (any spacing, optional ";", "background-color"
 * too). The colour is the first group, trimmed (see highlightValue). Each space
 * can be matched one way only: the earlier `\s*([^;"<>]+?)\s*;?\s*` was cubic on
 * a long run of spaces (a 2 KB note froze the app for seconds).
 */
export const MARK_STYLE_TAG = /^<mark\s+style\s*=\s*"\s*background(?:-color)?\s*:([^;"<>]*)(?:;\s*)?"\s*>$/i
/** `<span style="color: X;">`. */
export const SPAN_COLOR_TAG = /^<span\s+style\s*=\s*"\s*color\s*:([^;"<>]*)(?:;\s*)?"\s*>$/i

export const highlightTag = (value: string) => `<mark style="background: ${value};">`
export const textColorTag = (value: string) => `<span style="color: ${value};">`

/** The palette entry a written colour belongs to (case-insensitive), if any. */
export function colorKey(choices: readonly ColorChoice[], value: string | null | undefined): string | null {
  if (!value) return null
  const v = value.trim().toLowerCase()
  return choices.find((c) => c.value.toLowerCase() === v)?.key ?? null
}

/** The colour inside a highlight tag (null for the default "==" highlight). */
export function highlightValue(tag: string | null | undefined): string | null {
  return tag ? MARK_STYLE_TAG.exec(tag)?.[1]?.trim() || null : null
}

export function textColorValue(tag: string | null | undefined): string | null {
  return tag ? SPAN_COLOR_TAG.exec(tag)?.[1]?.trim() || null : null
}

/** A colour value that is safe to put in a style attribute. */
export function safeCssColor(value: string | null): string | null {
  return value && /^(?:#[0-9a-f]{3,8}|[a-z]+|(?:rgb|hsl)a?\([\d\s.,%/-]+\))$/i.test(value.trim()) ? value.trim() : null
}
