// Quick capture: the logic behind the Quick Note window (desktop) and the
// shortcut field in Settings. Kept free of Svelte so it can be unit-tested.

import { api, type NoteMeta } from './api'

/** Is this page the Quick Note window? (It's loaded as index.html?capture=1.) */
export function isCaptureWindow(search: string = globalThis.location?.search ?? ''): boolean {
  return new URLSearchParams(search).has('capture')
}

// ---- text -> note ------------------------------------------------------------------

/** How the editor writes an empty line (an empty paragraph). */
const EMPTY_LINE = '&nbsp;'

type Block = 'text' | 'list' | 'quote' | 'table'

/**
 * Text typed in the Quick Note box as note Markdown, the way the editor would
 * store the same lines typed into a note: each line is its own paragraph (the
 * first one is the title), an empty line is an empty paragraph, and lists,
 * quotes, tables and code blocks stay together. "" for blank text.
 *
 * Same as `text_to_markdown` in src-tauri/src/capture.rs (used for text shared
 * from other apps); keep them in step.
 */
export function captureMarkdown(text: string): string {
  const lines = text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((l) => l.trimEnd())
  const start = lines.findIndex((l) => l !== '')
  if (start < 0) return ''
  const end = lines.findLastIndex((l) => l !== '')
  const blocks: string[] = []
  // Lines of the list / quote / table / code block being collected.
  let group: string[] = []
  let groupKind: Block = 'text'
  let inFence = false
  const flush = () => {
    if (group.length) blocks.push(group.join('\n'))
    group = []
  }
  for (const line of lines.slice(start, end + 1)) {
    if (inFence) {
      group.push(line)
      if (isFence(line)) {
        inFence = false
        flush()
      }
      continue
    }
    if (line === '') {
      flush()
      // Several empty lines in a row count as one.
      if (blocks[blocks.length - 1] !== EMPTY_LINE) blocks.push(EMPTY_LINE)
      continue
    }
    if (isFence(line)) {
      flush()
      group.push(line)
      inFence = true
      continue
    }
    const kind = blockKind(line)
    if (kind === 'text') {
      flush()
      blocks.push(line.trimStart())
    } else {
      if (kind !== groupKind) flush()
      groupKind = kind
      group.push(line)
    }
  }
  flush()
  return blocks.join('\n\n') + '\n'
}

function isFence(line: string): boolean {
  return /^(```|~~~)/.test(line.trimStart())
}

/** Lines that belong together with the next line of the same kind. */
function blockKind(line: string): Block {
  const l = line.trimStart()
  if (l.startsWith('>')) return 'quote'
  if (l.startsWith('|')) return 'table'
  if (/^([-*+] |[-*]$|\d{1,9}[.)] )/.test(l)) return 'list'
  return 'text'
}

/** Saves a quick note in `folder` and hides the window. Null (and nothing saved) when the box is blank. */
export async function saveCapture(text: string, folder: string): Promise<NoteMeta | null> {
  const md = captureMarkdown(text)
  if (!md) return null
  const meta = await api.createNote(folder, md)
  await api.captureClose(meta.id)
  return meta
}

// ---- keys in the Quick Note window ---------------------------------------------------

type KeyInfo = Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey' | 'isComposing'>

/** Ctrl/Cmd+Enter saves, Esc cancels (not while typing with an input method). */
export function captureKey(e: KeyInfo): 'save' | 'cancel' | null {
  if (e.isComposing) return null
  if (e.key === 'Escape' && !e.ctrlKey && !e.metaKey && !e.altKey) return 'cancel'
  if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.altKey) return 'save'
  return null
}

// ---- folders -------------------------------------------------------------------------

/** The folder the picker starts on: the Quick Note folder if it (still) exists, else the top level. */
export function initialFolder(saved: string, folders: string[]): string {
  return saved && folders.includes(saved) ? saved : ''
}

/** Folders for a picker, sorted like the sidebar, labelled with their path ("Work › Meetings"). */
export function folderChoices(folders: string[]): { path: string; label: string }[] {
  return [...folders]
    .sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true }))
    .map((path) => ({ path, label: path.split('/').join(' › ') }))
}

// ---- shortcut strings ----------------------------------------------------------------
// Stored like "CmdOrCtrl+Alt+N" (see normalize_shortcut in src-tauri/src/capture.rs).

const KEY_LABELS: Record<string, string> = {
  Up: '↑',
  Down: '↓',
  Left: '←',
  Right: '→',
  Minus: '-',
  Equal: '=',
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backquote: '`',
  Escape: 'Esc',
  PageUp: 'Page Up',
  PageDown: 'Page Down',
}
const MAC_KEY_LABELS: Record<string, string> = { Enter: '↩', Backspace: '⌫', Delete: '⌦', Escape: '⎋', Tab: '⇥' }

function keyLabelOf(key: string, mac: boolean): string {
  const num = /^Num(\d)$/.exec(key)
  if (num) return `Num ${num[1]}`
  return (mac && MAC_KEY_LABELS[key]) || KEY_LABELS[key] || key
}

/** "CmdOrCtrl+Alt+N" → "Ctrl+Alt+N", or "⌥⌘N" on a Mac. */
export function shortcutLabel(shortcut: string, mac: boolean): string {
  const parts = shortcut.split('+').map((p) => p.trim())
  const key = parts.pop() ?? ''
  const mods = new Set(parts.map((p) => p.toLowerCase()))
  const has = (...names: string[]) => names.some((n) => mods.has(n))
  const cmd = has('cmdorctrl', 'commandorcontrol', 'cmdorcontrol', 'commandorctrl', 'mod')
  const ctrl = has('ctrl', 'control')
  const sup = has('super', 'cmd', 'command', 'meta', 'win')
  const alt = has('alt', 'option', 'opt')
  const shift = has('shift')
  if (mac) {
    // Apple's order: ⌃⌥⇧⌘.
    return `${ctrl ? '⌃' : ''}${alt ? '⌥' : ''}${shift ? '⇧' : ''}${cmd || sup ? '⌘' : ''}${keyLabelOf(key, true)}`
  }
  const out: string[] = []
  if (cmd || ctrl) out.push('Ctrl')
  if (sup) out.push('Win')
  if (alt) out.push('Alt')
  if (shift) out.push('Shift')
  out.push(keyLabelOf(key, false))
  return out.join('+')
}

/** The shortcut in the command list's format ("Mod+Alt+N", see keyLabel in commandList.ts). */
export function shortcutKeys(shortcut: string, mac: boolean): string {
  return shortcut
    .split('+')
    .map((p, i, all) => {
      if (i === all.length - 1) return keyLabelOf(p, mac)
      const m = p.toLowerCase()
      if (m === 'cmdorctrl') return 'Mod'
      if (m === 'super') return mac ? 'Mod' : 'Win'
      return p
    })
    .join('+')
}

const MODIFIER_KEYS = new Set(['Control', 'Alt', 'AltGraph', 'Shift', 'Meta', 'OS', 'Super', 'Hyper', 'Fn', 'CapsLock'])

const CODE_NAMES: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Tab: 'Tab',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Escape: 'Escape',
  Minus: 'Minus',
  Equal: 'Equal',
  BracketLeft: 'BracketLeft',
  BracketRight: 'BracketRight',
  Backslash: 'Backslash',
  Semicolon: 'Semicolon',
  Quote: 'Quote',
  Comma: 'Comma',
  Period: 'Period',
  Slash: 'Slash',
  Backquote: 'Backquote',
}

type ShortcutKeyInfo = Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>

/**
 * A key press in the Settings shortcut field as a shortcut string, or null
 * while only modifiers are held. Ctrl (⌘ on a Mac) is stored as "CmdOrCtrl",
 * so the same setting works on every computer.
 */
export function shortcutFromEvent(e: ShortcutKeyInfo, mac: boolean): string | null {
  if (MODIFIER_KEYS.has(e.key)) return null
  const key = eventKey(e, mac)
  if (!key) return null
  const parts: string[] = []
  if (mac) {
    if (e.metaKey) parts.push('CmdOrCtrl')
    if (e.ctrlKey) parts.push('Ctrl')
  } else {
    if (e.ctrlKey) parts.push('CmdOrCtrl')
    if (e.metaKey) parts.push('Super')
  }
  if (e.altKey) parts.push('Alt')
  if (e.shiftKey) parts.push('Shift')
  return [...parts, key].join('+')
}

function eventKey(e: ShortcutKeyInfo, mac: boolean): string | null {
  const code = e.code
  let m = /^Numpad(\d)$/.exec(code)
  if (m) return `Num${m[1]}`
  // Windows and Linux match letters and digits by what the key types (the
  // keyboard layout); a Mac matches the key's position.
  if (!mac && /^[a-z0-9]$/i.test(e.key)) return e.key.toUpperCase()
  m = /^(?:Key|Digit)([A-Z0-9])$/.exec(code)
  if (m) return m[1]
  if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code
  return CODE_NAMES[code] ?? null
}
