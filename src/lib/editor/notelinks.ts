// [[Note links]] and #tags in the editor.
//
// - Shown with decorations only: the document, and so the Markdown file,
//   keeps exactly the text that was typed ("[[Title]]", "#tag"). The "[["
//   and "]]" (and the "Title|" before shown text) are hidden unless the caret
//   is in or next to the link. Links to notes that don't exist are dimmed
//   (`linkExists`).
// - Ctrl/Cmd+click opens them (`openNoteLink`, `openTag`), like web links;
//   a plain click puts the caret there to edit.
// - Typing "[[" lists notes (`suggestNotes`), "#" plus a letter lists tags
//   (`suggestTags`), in the slash menu's popup. Enter or Tab inserts, Esc closes.
//
// Everything is optional: without the callbacks links and tags are still
// highlighted, and nothing else happens.

import { Extension, type Editor, type Range } from '@tiptap/core'
import { Suggestion, exitSuggestion, type SuggestionMatch, type SuggestionProps, type Trigger } from '@tiptap/suggestion'
import { isHistoryTransaction } from '@tiptap/pm/history'
import { Mark, type Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { BREAK, OBJECT, isLinkableTitle, scanText, tagKey, tagLength, tagMayFollow, titleKey } from './linkscan'
import { MultiSelection } from './multicursor'
import { SlashMenu, placePopup, type MenuEntry } from './slash-ui'

export interface NoteSuggestion {
  title: string
  /** Folder path ("" = top level), shown next to the title. */
  folder: string
}

export interface NoteLinkOptions {
  /** Ctrl/Cmd+click on a [[link]]: the title as written (shown text removed, spaces collapsed). */
  openNoteLink?: (title: string) => void
  /** Whether a note with this title exists (unresolved links are dimmed). Called for every link drawn; keep it cheap (a Set of `noteLinkKey(title)`). Without it every link looks resolved. */
  linkExists?: (title: string) => boolean
  /** Notes for the "[[" popup (at most 8 are shown). Without it typing "[[" shows nothing. */
  suggestNotes?: (query: string) => NoteSuggestion[]
  /** Ctrl/Cmd+click on a #tag: the tag as written, without "#". */
  openTag?: (tag: string) => void
  /** Tags (without "#") for the "#" popup (at most 8 are shown). Without it typing "#" shows nothing. */
  suggestTags?: (query: string) => string[]
}

interface Host {
  options(): NoteLinkOptions
}

export const noteLinksKey = new PluginKey<DecorationSet>('notterNoteLinks')
const noteSuggestKey = new PluginKey('notterNoteSuggest')
const tagSuggestKey = new PluginKey('notterTagSuggest')
/** Set on transactions that insert a picked item (they must not reopen the popup). */
const PICKED = 'notterLinkPicked'
const MAX_ITEMS = 8
const LOOK = 300

const safe = <T>(f: () => T, fallback: T): T => {
  try {
    return f()
  } catch (error) {
    console.error('[editor] link callback failed', error)
    return fallback
  }
}

// ------------------------------------------------------------ block text

interface Segment {
  from: number
  to: number
  marks: readonly Mark[]
}

interface BlockText {
  /** One character per position of the block's content (see linkscan.ts). */
  text: string
  /** Plain text nodes, for checking that a link has the same marks throughout. */
  segments: Segment[]
}

const blockTexts = new WeakMap<PMNode, BlockText>()

/** For tooltips: the key that opens links with a click. */
const MOD = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'

/** The textblock's text, with inline code and Markdown links as BREAK and inline objects as OBJECT (also used by reminders.ts). */
export function blockText(block: PMNode): BlockText {
  let cached = blockTexts.get(block)
  if (cached) return cached
  let text = ''
  const segments: Segment[] = []
  block.forEach((child, offset) => {
    if (child.isText) {
      const t = child.text!
      if (child.marks.some((m) => m.type.name === 'code' || m.type.name === 'link')) text += BREAK.repeat(t.length)
      else {
        segments.push({ from: offset, to: offset + t.length, marks: child.marks })
        text += t
      }
    } else {
      text += child.type.name === 'hardBreak' ? '\n' : OBJECT.repeat(child.nodeSize)
    }
  })
  cached = { text, segments }
  blockTexts.set(block, cached)
  return cached
}

/**
 * The same marks from `from` to `to`. Otherwise the Markdown would have
 * delimiters inside (`[[**Bold**]]`), and the core would read another title.
 */
function sameMarks(segments: Segment[], from: number, to: number): boolean {
  let first: readonly Mark[] | null = null
  for (const s of segments) {
    if (s.to <= from || s.from >= to) continue
    if (first === null) first = s.marks
    else if (!Mark.sameSet(first, s.marks)) return false
  }
  return true
}

// ------------------------------------------------------------- decorations

function blockDecorations(block: PMNode, start: number, host: Host): Decoration[] {
  const { text, segments } = blockText(block)
  if (!text.includes('[[') && !text.includes('#')) return []
  const out: Decoration[] = []
  const exists = host.options().linkExists
  for (const f of scanText(text)) {
    if (!sameMarks(segments, f.from, f.to)) continue
    if (f.kind === 'tag') {
      out.push(
        Decoration.inline(start + f.from, start + f.to, {
          class: 'notter-tag',
          'data-tag': f.tag,
          title: `${MOD}+click to see the notes tagged #${f.tag}`,
        }),
      )
      continue
    }
    const resolved = exists ? safe(() => exists(f.target), true) : true
    const attrs = (cls: string) => ({
      class: resolved ? cls : `${cls} is-unresolved`,
      'data-note-link': f.target,
      title: resolved ? `${MOD}+click to open “${f.target}”` : `${MOD}+click to create the note “${f.target}”`,
    })
    const a = start + f.from
    const b = start + f.to
    // The whole link, to find it at the caret.
    out.push(Decoration.inline(a, b, {}, { noteLink: true }))
    const shownFrom = f.alias ? start + f.aliasFrom : a + 2
    const shownTo = f.alias ? start + f.aliasTo : b - 2
    out.push(Decoration.inline(a, shownFrom, attrs('notter-link-syntax')))
    out.push(Decoration.inline(shownFrom, shownTo, attrs('notter-note-link')))
    out.push(Decoration.inline(shownTo, b, attrs('notter-link-syntax')))
  }
  return out
}

function allDecorations(doc: PMNode, host: Host): DecorationSet {
  const decos: Decoration[] = []
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true
    if (!node.type.spec.code) decos.push(...blockDecorations(node, pos + 1, host))
    return false
  })
  return DecorationSet.create(doc, decos)
}

/** Ranges of the new document touched by the transaction (null: anything may have changed). */
function changedRanges(tr: Transaction): [number, number][] | null {
  const ranges: [number, number][] = []
  for (let i = 0; i < tr.steps.length; i++) {
    const step = tr.steps[i] as unknown as { from?: unknown; to?: unknown; pos?: unknown }
    const rest = tr.mapping.slice(i)
    if (typeof step.from === 'number' && typeof step.to === 'number') {
      ranges.push([rest.map(step.from, -1), rest.map(step.to, 1)])
    } else if (typeof step.pos === 'number') {
      ranges.push([rest.map(step.pos, -1), rest.map(step.pos + 1, 1)])
    } else return null
  }
  return ranges
}

function decorationsPlugin(host: Host): Plugin<DecorationSet> {
  let active: { set: DecorationSet; from: number; to: number; out: DecorationSet } | null = null
  return new Plugin<DecorationSet>({
    key: noteLinksKey,
    state: {
      init: (_config, state) => allDecorations(state.doc, host),
      apply(tr, decos, _old, state) {
        if (tr.getMeta(noteLinksKey)?.refresh) return allDecorations(state.doc, host)
        if (!tr.docChanged) return decos
        const ranges = changedRanges(tr)
        if (!ranges) return allDecorations(state.doc, host)
        let next = decos.map(tr.mapping, tr.doc)
        const blocks = new Map<number, PMNode>()
        const size = state.doc.content.size
        for (const [from, to] of ranges) {
          state.doc.nodesBetween(Math.max(0, from - 1), Math.min(size, to + 1), (node, pos) => {
            if (!node.isTextblock) return true
            blocks.set(pos, node)
            return false
          })
        }
        for (const [pos, node] of blocks) {
          const start = pos + 1
          next = next.remove(next.find(start, start + node.content.size))
          if (!node.type.spec.code) next = next.add(state.doc, blockDecorations(node, start, host))
        }
        return next
      },
    },
    props: {
      decorations(state: EditorState) {
        const set = noteLinksKey.getState(state)!
        const { from, to } = state.selection
        if (active && active.set === set && active.from === from && active.to === to) return active.out
        // Show the brackets of the link the caret is in or next to, and from
        // one character away: the browser can't put the caret inside hidden
        // text, so arrowing into a link must reveal them first.
        const links = set.find(from - 1, to + 1, (spec) => spec.noteLink === true)
        const out = links.length ? set.add(state.doc, links.map((d) => Decoration.inline(d.from, d.to, { class: 'is-editing' }))) : set
        active = { set, from, to, out }
        return out
      },
      handleDOMEvents: {
        mousedown(_view, event) {
          // Ctrl/Cmd+click opens: don't move the caret or start a selection.
          if ((event.metaKey || event.ctrlKey) && event.button === 0 && targetOf(event)) {
            event.preventDefault()
            return true
          }
          return false
        },
        click(_view, event) {
          // Ctrl/Cmd+click with a mouse; a plain tap on a touch screen.
          if (!(event.metaKey || event.ctrlKey || isTouch(event))) return false
          const el = targetOf(event)
          if (!el) return false
          event.preventDefault()
          const o = host.options()
          const title = el.getAttribute('data-note-link')
          const tag = el.getAttribute('data-tag')
          if (title !== null) o.openNoteLink?.(title)
          else if (tag !== null) o.openTag?.(tag)
          return true
        },
      },
    },
  })
}

/** A tap on a touch screen (or pen), as opposed to a mouse click. */
export function isTouch(event: MouseEvent): boolean {
  const type = (event as PointerEvent).pointerType
  return type === 'touch' || type === 'pen'
}

function targetOf(event: MouseEvent): Element | null {
  return event.target instanceof Element ? event.target.closest('[data-note-link], [data-tag]') : null
}

// ------------------------------------------------------------ autocomplete

interface Item {
  kind: 'note' | 'new' | 'tag'
  /** Note title, or tag without "#". */
  title: string
  folder: string
}

/** The popup opens on typing, not on moving the caret next to an old "[[x", pasting or undoing. */
const isTyping = (tr: Transaction) =>
  tr.docChanged && !tr.getMeta('paste') && !tr.getMeta('uiEvent') && !tr.getMeta(PICKED) && !isHistoryTransaction(tr)

const NOTE_QUERY = /\[\[([^[\]\n|\u0001￼]*)$/
/** The rest of a link's title after the caret, up to "|" or "]]". */
const NOTE_TAIL = /^[^[\]\n|\u0001￼]*(?=(?:\|[^[\]\n\u0001￼]*)?\]\])/
const TAG_QUERY = /#([\p{Alphabetic}\p{N}\p{M}_\-/]+)$/u
const TAG_TAIL = /^[\p{Alphabetic}\p{N}\p{M}_\-/]*/u

class LinkSuggest {
  private menu: SlashMenu | null = null
  private props: SuggestionProps<Item, Item> | null = null
  private items: Item[] = []
  private shownKey = ''
  private wasActive = false
  private cache: { query: string; items: Item[] } | null = null
  private listening = false

  constructor(
    private editor: Editor,
    private host: Host,
    private kind: 'note' | 'tag',
  ) {}

  private get key() {
    return this.kind === 'note' ? noteSuggestKey : tagSuggestKey
  }

  plugin(): Plugin {
    return Suggestion<Item, Item>({
      editor: this.editor,
      pluginKey: this.key,
      char: this.kind === 'note' ? '[[' : '#',
      allowSpaces: true,
      allowedPrefixes: null,
      decorationClass: 'notter-link-query',
      findSuggestionMatch: (trigger) => (this.kind === 'note' ? matchNote(trigger) : matchTag(trigger)),
      allow: ({ state, isActive }) => {
        this.wasActive = !!isActive // for shouldShow, called next
        return !(state.selection instanceof MultiSelection) // no popups with several cursors
      },
      shouldShow: ({ query, transaction }) => (this.wasActive || isTyping(transaction)) && this.list(query).length > 0,
      command: ({ range, props }) => this.insert(props, range),
      render: () => ({
        onStart: (props) => this.show(props),
        onUpdate: (props) => this.show(props),
        onExit: () => this.hide(),
        onKeyDown: ({ event }) => this.onKey(event),
      }),
    })
  }

  close() {
    const view = this.editor.view
    if (!view.isDestroyed && this.key.getState(view.state)?.active) exitSuggestion(view, this.key)
  }

  private list(query: string): Item[] {
    if (this.cache?.query === query) return this.cache.items
    const o = this.host.options()
    let items: Item[] = []
    if (this.kind === 'tag') {
      if (o.suggestTags && query) {
        const seen = new Set<string>()
        for (const raw of safe(() => o.suggestTags!(query), [])) {
          const tag = String(raw).trim().replace(/^#/, '')
          const k = tagKey(tag)
          if (!tag || tagLength(tag, 0) !== tag.length || seen.has(k)) continue
          seen.add(k)
          items.push({ kind: 'tag', title: tag, folder: '' })
          if (items.length === MAX_ITEMS) break
        }
      }
    } else if (o.suggestNotes) {
      items = safe(() => o.suggestNotes!(query), [])
        .filter((n) => n && isLinkableTitle(String(n.title)))
        .slice(0, MAX_ITEMS)
        .map((n): Item => ({ kind: 'note', title: String(n.title).trim().replace(/\s+/g, ' '), folder: String(n.folder ?? '') }))
      const q = query.trim().replace(/\s+/g, ' ')
      if (q && isLinkableTitle(q) && !items.some((i) => titleKey(i.title) === titleKey(q))) {
        items.push({ kind: 'new', title: q, folder: '' })
      }
    }
    this.cache = { query, items }
    return items
  }

  private show(props: SuggestionProps<Item, Item>) {
    this.props = props
    const view = this.editor.view
    this.items = this.list(props.query)
    if (!this.menu) {
      this.menu = new SlashMenu((index) => this.pick(index))
      this.menu.el.classList.add('notter-link-menu')
      this.menu.el.setAttribute('aria-label', this.kind === 'note' ? 'Link to a note' : 'Tags')
      document.body.appendChild(this.menu.el)
      this.listen(true)
    }
    const shown = this.items.map((i) => `${i.kind}:${i.title}:${i.folder}`).join('\n')
    if (shown !== this.shownKey) {
      this.shownKey = shown
      this.menu.render(this.items.map(entry), false)
    }
    placePopup(this.menu.el, view, props.range.from, true)
  }

  private hide() {
    this.menu?.destroy()
    this.menu = null
    this.props = null
    this.items = []
    this.shownKey = ''
    this.cache = null
    this.listen(false)
  }

  private onKey(event: KeyboardEvent): boolean {
    if (!this.menu || !this.items.length) return false
    if (event.key === 'Escape') {
      event.stopPropagation() // the plugin closes the popup; nothing else should react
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
      case 'Tab':
        this.pick(this.menu.active)
        return true
      case 'Enter': {
        // "#done" + Enter when "done" is what's highlighted: the tag is
        // complete, so Enter starts a new line as usual.
        const item = this.items[this.menu.active]
        if (this.kind === 'tag' && item && tagKey(item.title) === tagKey(this.props?.query ?? '')) return false
        this.pick(this.menu.active)
        return true
      }
      default:
        return false
    }
  }

  private pick(index: number) {
    const item = this.items[index]
    if (item && this.props) this.props.command(item)
  }

  private insert(item: Item, range: Range) {
    this.editor
      .chain()
      .focus()
      .command(({ tr }) => {
        tr.setMeta(PICKED, true)
        if (item.kind === 'tag') {
          tr.insertText(`#${item.title}`, range.from, range.to)
          return true
        }
        // Inside an existing link ("[[que|ry]]", "[[que|ry|shown]]") only the title is replaced.
        const $to = tr.doc.resolve(range.to)
        const after = blockText($to.parent).text.slice($to.parentOffset, $to.parentOffset + LOOK)
        const closed = /^(?:\|[^[\]\n]*)?\]\]/.exec(after)
        const text = closed ? `[[${item.title}` : `[[${item.title}]]`
        tr.insertText(text, range.from, range.to)
        tr.setSelection(TextSelection.create(tr.doc, range.from + text.length + (closed ? closed[0].length : 0)))
        return true
      })
      .run()
    this.close()
  }

  /** Keeps the popup next to the caret while the page scrolls or resizes. */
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

function entry(item: Item): MenuEntry {
  if (item.kind === 'tag') return { label: `#${item.title}`, hint: '', group: '', icon: 'tag' }
  if (item.kind === 'new') return { label: `Link to new note “${item.title}”`, hint: '', group: '', icon: 'newNote' }
  return { label: item.title, hint: item.folder, group: '', icon: 'note' }
}

/** Text around the caret in its textblock (null in code blocks). */
function around($position: Trigger['$position']): { before: string; after: string } | null {
  const parent = $position.parent
  if (!parent.isTextblock || parent.type.spec.code) return null
  const { text } = blockText(parent)
  const offset = $position.parentOffset
  return { before: text.slice(Math.max(0, offset - LOOK), offset), after: text.slice(offset, offset + LOOK) }
}

/** "[[query" before the caret (plus the rest of the title when the caret is inside a link). */
function matchNote({ $position }: Trigger): SuggestionMatch {
  const t = around($position)
  const m = t && NOTE_QUERY.exec(t.before)
  if (!t || !m) return null
  const tail = NOTE_TAIL.exec(t.after)?.[0] ?? ''
  return {
    range: { from: $position.pos - m[0].length, to: $position.pos + tail.length },
    query: m[1],
    text: m[0] + tail,
  }
}

/** "#ta" before the caret, where a tag may start. */
function matchTag({ $position }: Trigger): SuggestionMatch {
  const t = around($position)
  const m = t && TAG_QUERY.exec(t.before)
  if (!t || !m) return null
  const hash = t.before.length - m[0].length
  // At the start of the slice: look at the real previous character.
  const prev = hash > 0 ? t.before[hash - 1] : $position.parentOffset - m[0].length > 0 ? BREAK : undefined
  if (!tagMayFollow(prev)) return null
  const tail = TAG_TAIL.exec(t.after)?.[0] ?? ''
  return {
    range: { from: $position.pos - m[0].length, to: $position.pos + tail.length },
    query: m[1],
    text: m[0] + tail,
  }
}

// ---------------------------------------------------------------- extension

export interface NoteLinks {
  extension: Extension
  /** Redraws all links (after `linkExists` changed its answers). */
  refresh(): void
  /** Closes the popups. */
  close(): void
}

export function createNoteLinks(host: Host): NoteLinks {
  let editor: Editor | null = null
  let suggest: LinkSuggest[] = []
  const extension = Extension.create({
    name: 'notterNoteLinks',
    // After the slash menu (1100), before the other keymaps: the open popup gets Enter, Tab and arrows.
    priority: 1050,
    addProseMirrorPlugins() {
      editor = this.editor
      suggest = [new LinkSuggest(this.editor, host, 'note'), new LinkSuggest(this.editor, host, 'tag')]
      return [decorationsPlugin(host), ...suggest.map((s) => s.plugin())]
    },
  })
  return {
    extension,
    refresh: () => {
      const view: EditorView | undefined = editor?.view
      if (view && !view.isDestroyed) view.dispatch(view.state.tr.setMeta(noteLinksKey, { refresh: true }).setMeta('addToHistory', false))
    },
    close: () => suggest.forEach((s) => s.close()),
  }
}
