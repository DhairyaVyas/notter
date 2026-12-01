// Emoji picker: typing ":" and at least two letters (":blu", ":pin") opens a
// list of matching emojis in the slash menu's popup; typing more narrows it.
// Up/Down move, Enter or Tab picks, Esc closes; a click or tap picks too.
// Picking replaces ":query" with the emoji itself, as plain text, so the
// Markdown file just contains the emoji. /emoji opens the list too.
//
// The ":" must start a line or follow a space or an opening bracket, so
// "10:30", "http://" and "a:b" never open it; nor does anything in code.
// Names and keywords come from emojibase-data (English), downloaded as a
// separate file the first time the list opens. Recently picked emojis come
// first (remembered on this device).

import { Extension, type Editor, type Range } from '@tiptap/core'
import { Suggestion, exitSuggestion, type SuggestionMatch, type SuggestionProps, type Trigger } from '@tiptap/suggestion'
import { closeHistory, isHistoryTransaction } from '@tiptap/pm/history'
import { PluginKey, type Transaction } from '@tiptap/pm/state'
import { BREAK } from './linkscan'
import { MultiSelection } from './multicursor'
import { blockText } from './notelinks'
import { SlashMenu, placePopup, type MenuEntry } from './slash-ui'

export interface Emoji {
  /** The emoji itself. */
  char: string
  /** Its name, e.g. "round pushpin". */
  name: string
  /** For matching (lowercase, without accents): the name, its words, keywords and group. */
  key: string
  words: string[]
  tags: string[]
  group: string[]
}

/** One entry of emojibase-data's en/compact.json (the fields used here). */
interface RawEmoji {
  label?: string
  unicode?: string
  tags?: string[]
  group?: number
}

/** emojibase's groups, by number (2 is skin tones and hair styles: not emojis on their own). */
const GROUPS = ['smileys emotion', 'people body', '', 'animals nature', 'food drink', 'travel places', 'activities', 'objects', 'symbols', 'flags']
const MAX_ITEMS = 50
const MAX_RECENT = 24
const RECENT_KEY = 'notter.recentEmojis'
const LOOK = 64

export const emojiKey = new PluginKey('notterEmoji')
/** Set on the transaction that inserts a picked emoji (it must not reopen the list). */
const PICKED = 'notterEmojiPicked'
/** Set when the emoji list has arrived: the list may open where the caret is. */
const READY = 'notterEmojiReady'

// ------------------------------------------------------------------ data

const fold = (s: string) => s.normalize('NFD').replace(/\p{M}+/gu, '').toLowerCase()
const wordsOf = (s: string) => fold(s).split(/[^\p{L}\p{N}+]+/u).filter(Boolean)

/** The emojis in emojibase's order, skin tone parts left out. */
export function prepareEmojis(raw: readonly RawEmoji[]): Emoji[] {
  const out: Emoji[] = []
  for (const e of raw) {
    if (!e.unicode || !e.label || typeof e.group !== 'number' || !GROUPS[e.group]) continue
    out.push({
      char: e.unicode,
      name: e.label,
      key: fold(e.label),
      words: wordsOf(e.label),
      tags: (e.tags ?? []).map(fold),
      group: wordsOf(GROUPS[e.group]),
    })
  }
  return out
}

let emojis: Emoji[] | null = null
let loading: Promise<Emoji[]> | null = null

/** The emojis, loaded the first time they're needed (a separate file, not part of the app's main code). */
export function loadEmojis(): Promise<Emoji[]> {
  if (!loading) {
    loading = import('emojibase-data/en/compact.json').then((m) => (emojis = prepareEmojis(m.default as unknown as RawEmoji[])))
    loading.catch(() => (loading = null)) // try again next time
  }
  return loading
}

/** How well an emoji matches (lower is better), or -1 for not at all. Every word typed must match. */
function rank(e: Emoji, query: string, words: string[]): number {
  if (e.key === query) return 0
  let worst = 0
  let inName = true
  for (const w of words) {
    let r: number
    if (e.words.includes(w) || e.tags.includes(w)) r = 1
    else if (e.words.some((x) => x.startsWith(w))) r = 3
    else if (e.tags.some((x) => x.startsWith(w))) r = 4
    else if (e.key.includes(w) || e.tags.some((x) => x.includes(w))) r = 5
    else if (e.group.some((x) => x.startsWith(w))) r = 6
    else return -1
    worst = Math.max(worst, r)
    inName &&= e.key.includes(w)
  }
  // "pin" ranks "pineapple" after a 📍 tagged "pin", before "sleeping".
  if (e.key.startsWith(query)) worst = Math.min(worst, 2)
  // Equally good: the name saying it wins ("plane": ✈️ airplane before 🧑‍✈️ pilot).
  return inName ? worst : worst + 0.5
}

/**
 * The emojis for `query` (after the ":"), best first: the whole name, a word
 * of the name or a keyword, the start of the name, the start of a word or
 * keyword, any part of them, the group ("food"). Recently picked ones come
 * first. An empty query lists the recent ones, then all in order.
 */
export function searchEmojis(all: readonly Emoji[], query: string, recent: readonly string[] = [], limit = MAX_ITEMS): Emoji[] {
  const q = fold(query).replace(/_/g, ' ').replace(/\s+/g, ' ').trim()
  const recentAt = new Map(recent.map((c, i) => [c, i]))
  if (!q) {
    const byChar = new Map(all.map((e) => [e.char, e]))
    const first = recent.map((c) => byChar.get(c)).filter((e): e is Emoji => !!e)
    return [...first, ...all.filter((e) => !recentAt.has(e.char))].slice(0, limit)
  }
  const words = q.split(' ')
  const found: { emoji: Emoji; rank: number; index: number }[] = []
  all.forEach((emoji, index) => {
    const r = rank(emoji, q, words)
    if (r < 0) return
    const at = recentAt.get(emoji.char)
    found.push({ emoji, rank: at === undefined ? r : at - MAX_RECENT, index })
  })
  return found
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .slice(0, limit)
    .map((f) => f.emoji)
}

// ---------------------------------------------------------------- recent

let recentInMemory: string[] = []

/** Recently picked emojis, most recent first (this device only). */
export function recentEmojis(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? '[]')
    if (Array.isArray(stored)) return stored.filter((c): c is string => typeof c === 'string' && !!c).slice(0, MAX_RECENT)
  } catch {
    // no storage (or unreadable): this session only
  }
  return recentInMemory
}

export function rememberEmoji(char: string) {
  recentInMemory = [char, ...recentEmojis().filter((c) => c !== char)].slice(0, MAX_RECENT)
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(recentInMemory))
  } catch {
    // remembered for this session only
  }
}

// --------------------------------------------------------------- trigger

/** ":query" before the caret, where an emoji may start; null in code. `openedAt`: the ":" put by /emoji (allowed anywhere). */
export function matchEmoji({ $position }: Pick<Trigger, '$position'>, openedAt: number | null = null): SuggestionMatch {
  const parent = $position.parent
  if (!parent.isTextblock || parent.type.spec.code) return null
  // Inline code and links read as BREAK (blockText), so nothing in them matches.
  const { text } = blockText(parent)
  const offset = $position.parentOffset
  const start = Math.max(0, offset - LOOK)
  const m = /:([\p{L}\p{N}_+\-' ]*)$/u.exec(text.slice(start, offset))
  if (!m || /^\s|\s\s/.test(m[1])) return null
  const from = $position.pos - m[0].length
  const colon = offset - m[0].length
  const prev = colon > 0 ? text[colon - 1] : undefined
  // A line start, a space or an opening bracket; never "10:30", "http://", "a:b".
  if (prev !== undefined && (prev === BREAK || !/[\s([{]/.test(prev)) && from !== openedAt) return null
  return { range: { from, to: $position.pos }, query: m[1], text: m[0] }
}

/** Two letters after the ":" open the list while typing. */
const opensList = (query: string) => /^\p{L}{2}/u.test(query)

// ------------------------------------------------------------------ popup

const isTyping = (tr: Transaction) =>
  !!tr.getMeta(READY) ||
  (tr.docChanged && !tr.getMeta('paste') && !tr.getMeta('uiEvent') && !tr.getMeta(PICKED) && !isHistoryTransaction(tr))

class EmojiSuggest {
  private menu: SlashMenu | null = null
  private props: SuggestionProps<Emoji, Emoji> | null = null
  private items: Emoji[] = []
  private shownKey = ''
  private wasActive = false
  private listening = false
  /** Where /emoji put its ":" (the list opens there with nothing typed yet). */
  private openedAt: number | null = null

  constructor(private editor: Editor) {}

  plugin() {
    return Suggestion<Emoji, Emoji>({
      editor: this.editor,
      pluginKey: emojiKey,
      char: ':',
      allowedPrefixes: null,
      decorationClass: 'slash-query',
      findSuggestionMatch: (trigger) => matchEmoji(trigger, this.openedAt),
      allow: ({ state, isActive }) => {
        this.wasActive = !!isActive // for shouldShow, called next
        return !(state.selection instanceof MultiSelection) // no popups with several cursors
      },
      shouldShow: ({ query, range, transaction }) => {
        const typed = isTyping(transaction)
        const wanted = this.wasActive || this.openedAt === range.from || (typed && opensList(query))
        // Fetch the list as soon as an emoji might be wanted, so it's there by the second letter.
        if (typed && !emojis) this.load()
        return wanted && !!emojis && this.list(query).length > 0
      },
      command: ({ range, props }) => this.insert(props, range),
      render: () => ({
        onStart: (props) => this.show(props),
        onUpdate: (props) => this.show(props),
        onExit: () => this.hide(),
        onKeyDown: ({ event }) => this.onKey(event),
      }),
    })
  }

  /** Opens the list at the ":" that /emoji is about to put at `at`. */
  openAt(at: number) {
    this.openedAt = at
    this.load()
  }

  close() {
    const view = this.editor.view
    if (!view.isDestroyed && emojiKey.getState(view.state)?.active) exitSuggestion(view, emojiKey)
  }

  private waiting = false

  private load() {
    if (this.waiting) return
    this.waiting = true
    loadEmojis().then(
      () => {
        this.waiting = false
        const view = this.editor.view
        // Look again where the caret is now (the list may be wanted there).
        if (!view.isDestroyed) view.dispatch(view.state.tr.setMeta(READY, true).setMeta('addToHistory', false))
      },
      (error) => {
        this.waiting = false
        console.error('[editor] emoji list failed to load', error)
      },
    )
  }

  private list(query: string): Emoji[] {
    return emojis ? searchEmojis(emojis, query, recentEmojis()) : []
  }

  private show(props: SuggestionProps<Emoji, Emoji>) {
    this.props = props
    this.items = this.list(props.query)
    if (!this.menu) {
      this.menu = new SlashMenu((index) => this.pick(index))
      this.menu.el.classList.add('notter-emoji-menu')
      this.menu.el.setAttribute('aria-label', 'Emoji')
      document.body.appendChild(this.menu.el)
      this.listen(true)
    }
    const shown = this.items.map((e) => e.char).join(' ')
    if (shown !== this.shownKey) {
      this.shownKey = shown
      this.menu.render(this.items.map(entry), false)
    }
    placePopup(this.menu.el, this.editor.view, props.range.from, true)
  }

  private hide() {
    this.menu?.destroy()
    this.menu = null
    this.props = null
    this.items = []
    this.shownKey = ''
    this.openedAt = null
    this.listen(false)
  }

  private onKey(event: KeyboardEvent): boolean {
    if (!this.menu || !this.items.length) return false
    if (event.key === 'Escape') {
      event.stopPropagation() // the plugin closes the list; nothing else should react
      this.dropColon()
      return true
    }
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return false
    switch (event.key) {
      case 'ArrowDown':
        this.menu.move(1)
        return true
      case 'ArrowUp':
        this.menu.move(-1)
        return true
      case 'Enter':
      case 'Tab':
        this.pick(this.menu.active)
        return true
      default:
        return false
    }
  }

  /** Esc right after /emoji: the ":" it put there goes again (not an undo step of its own). */
  private dropColon() {
    const view = this.editor.view
    const props = this.props
    if (!props || this.openedAt !== props.range.from || props.query !== '') return
    view.dispatch(view.state.tr.delete(props.range.from, props.range.to).setMeta('addToHistory', false))
  }

  private pick(index: number) {
    const item = this.items[index]
    if (item && this.props) this.props.command(item)
  }

  private insert(emoji: Emoji, range: Range) {
    this.editor
      .chain()
      .focus()
      .command(({ tr }) => {
        // Its own undo step (Ctrl+Z gives ":query" back)…
        closeHistory(tr).setMeta(PICKED, true)
        tr.insertText(emoji.char, range.from, range.to)
        return true
      })
      .run()
    rememberEmoji(emoji.char)
    this.close()
    // …and what's typed next is another one.
    const view = this.editor.view
    if (!view.isDestroyed) view.dispatch(closeHistory(view.state.tr))
  }

  /** Keeps the list next to the caret while the page scrolls or resizes. */
  private listen(on: boolean) {
    if (on === this.listening) return
    this.listening = on
    if (on) {
      window.addEventListener('scroll', this.reposition, true)
      window.addEventListener('resize', this.reposition)
      window.visualViewport?.addEventListener('resize', this.reposition)
    } else {
      window.removeEventListener('scroll', this.reposition, true)
      window.removeEventListener('resize', this.reposition)
      window.visualViewport?.removeEventListener('resize', this.reposition)
    }
  }

  private reposition = () => {
    const view = this.editor.view
    if (!view.isDestroyed && this.menu && this.props) placePopup(this.menu.el, view, this.props.range.from, true)
  }
}

const entry = (e: Emoji): MenuEntry => ({ label: e.name, hint: '', group: '', icon: 'emoji', glyph: e.char })

// ------------------------------------------------------------- extension

export interface EmojiPicker {
  extension: Extension
  /** For /emoji: the list opens at the ":" about to be put at `at`, before anything is typed. */
  openAt(at: number): void
  /** Closes the list. */
  close(): void
}

export function createEmoji(): EmojiPicker {
  let suggest: EmojiSuggest | null = null
  const extension = Extension.create({
    name: 'notterEmoji',
    // After the slash menu and the [[ / # popups, before the other keymaps: the open list gets Enter, Tab and arrows.
    priority: 1040,
    addProseMirrorPlugins() {
      suggest = new EmojiSuggest(this.editor)
      return [suggest.plugin()]
    },
  })
  return { extension, openAt: (at) => suggest?.openAt(at), close: () => suggest?.close() }
}
