// Notter's note editor: TipTap 3 (ProseMirror) loading and saving Markdown.
//
// Mount it from any UI framework:
//
//   const editor = createEditor({ element, markdown, resolveImage, onChange })
//   ...debounced: save(editor.getMarkdown())
//   editor.destroy()
//
// Styles come from ./editor.css (imported here), themed by the app's CSS
// variables --accent, --accent-soft, --bg, --surface, --text, --text-muted
// and --border. The slash menu and date picker are appended to document.body
// (class .notter-popup), so those variables must be defined on :root.

import './editor.css'
import './blocks.css'
import { Editor, Extension } from '@tiptap/core'
import { closeHistory, redoDepth, undoDepth } from '@tiptap/pm/history'
import { Fragment, Slice } from '@tiptap/pm/model'
import { EditorState, NodeSelection, TextSelection, type Transaction } from '@tiptap/pm/state'
import {
  blockTypeOf,
  findList,
  imageFilesPlugin,
  attachmentClickPlugin,
  linkClickPlugin,
  openCursorPlugin,
  listTypeOf,
  setBlock,
  toggleList,
  type BlockType,
  type ListType,
} from './commands'
import { createExtensions } from './extensions'
import { checklistCommand, checklistInfo, type ChecklistAction, type ChecklistInfo } from './checklists'
import { activeColors, applyColor, clearColors, openColorPalette } from './colors'
import { createFolding, foldKeysOf, reveal, setFoldKeys, toggleFoldAtCaret } from './folding'
import { createLinkTitles } from './linktitles'
import { createEmoji } from './emoji'
import { closePopup } from './popup'
import { canReplace, findKey, findPlugin, replaceMatch, type FindMeta, type Match } from './find'
import { acceptGhost, mathPlugin, setMathEnabled as dispatchMathEnabled, type EvaluateMath } from './math'
import { parseMarkdown, serializeMarkdown } from './markdown'
import { selectionMarkdown } from './markdown/selection'
import { moveBlocks, MoveLines } from './movelines'
import { addCursor, MultiCursor, selectAllMatches, selectNextMatch } from './multicursor'
import { createNoteLinks, type NoteLinkOptions } from './notelinks'
import { extractOutline, headingDOM, sameOutline, scrollToTop, type OutlineItem } from './outline'
import { createReminders } from './reminders'
import { dayFirst } from './smartdates'
import { createSmartDates } from './smartdates-ext'
import { progressiveSelectAll, type SelectAllMode } from './selectall'
import { createSlash, DEFAULT_SLASH_OPTIONS, type SlashOptions } from './slash'
import type { TemplateCaret } from './template'
import { selectCellAt, tableCommand, tableInfo, tableNode, type TableAction, type TableInfo } from './tables'
import { refreshVisuals, sketchEditPlugin, visualsPlugin, type VisualHost } from './visuals'
import type { ResolveImage } from './images'

export { markdownRoundTrip } from './markdown'
export type { BlockType, ListType } from './commands'
export {
  DATE_PRESETS,
  DEFAULT_DATE_FORMAT,
  DEFAULT_TIME_FORMAT,
  TIME_PRESETS,
  formatDate,
  formatDateTime,
} from './dateformat'
export { DEFAULT_SLASH_OPTIONS, slashCommandList } from './slash'
export { DEFAULT_TEMPLATE_TITLE, fillTemplate } from './template'
export type { FilledTemplate, TemplateCaret, TemplateOptions } from './template'
export type { SlashCommandInfo, SlashGroup, SlashOptions, Snippet } from './slash'
export type { OutlineItem } from './outline'
export type { TableAction, TableInfo } from './tables'
export type { ChecklistAction, ChecklistInfo } from './checklists'
export type { SelectAllMode } from './selectall'
export type { NoteLinkOptions, NoteSuggestion } from './notelinks'
// Keys for matching note titles and tags exactly like the core does
// (case-, accent- and spacing-insensitive): e.g. the app's title Set for `linkExists`.
export { isLinkableTitle, tagKey, titleKey as noteLinkKey } from './linkscan'
export { isSketchSrc } from './visuals'
export type { DiagramRenderer, DiagramResult, FormulaRenderer, FormulaResult, VisualHost, VisualKind } from './visuals'
// Reminder labels for lists outside the editor (the sidebar's Reminders).
export { countdownLabel, parseDue, reminderLabel, scanWhen } from './whenscan'

export interface EditorOptions {
  element: HTMLElement
  /** Note body WITHOUT YAML front matter. */
  markdown: string
  /** Relative path in the file -> URL to display. */
  /** The address to show a picture from; a promise when it needs a moment (locked notes). */
  resolveImage: ResolveImage
  /** Called on every document change (debounce, then call getMarkdown()). */
  onChange: () => void
  /** Paste/drop of an image file: save it and return the relative src to store, or null. */
  onImageFile?: (file: File) => Promise<string | null>
  /** Paste/drop of a file: rows to put in the note as a table instead of attaching it (a small CSV file), or null. */
  fileAsTable?: (file: File) => Promise<string[][] | null>
  /** Ctrl/Cmd+click on a link, or a click on an attachment chip (with its shown name). */
  openLink?: (href: string, name?: string) => void
  evaluateMath?: EvaluateMath
  mathEnabled?: boolean
  placeholder?: string
  /** Slash command settings (date/time formats, snippets, week start). */
  slash?: SlashOptions
  /** Ctrl/Cmd+A: 'progressive' (line, note without title, everything) or 'all'. Default 'progressive'. */
  selectAll?: SelectAllMode
  /** The "/link" command: ask for a URL, then call setLink(). Without it the command is hidden. */
  onLinkRequest?: () => void
  /** The "/image" command: pick an image, then call insertImage(). Without it the command is hidden. */
  onImageRequest?: () => void
  /** The "/csv" command: pick a CSV file, then e.g. call insertTableData(). Without it the command is hidden. */
  onCsvRequest?: () => void
  // [[Note links]] and #tags (see notelinks.ts). All optional; change them later with setLinkOptions().
  /** Ctrl/Cmd+click on a [[link]]: the title as written (shown text removed, spaces collapsed). */
  openNoteLink?: (title: string) => void
  /** Whether a note with this title exists; unresolved links are dimmed. Called for every link drawn, so keep it cheap (e.g. a Set of noteLinkKey(title)). After the answers change, call refreshLinks(). */
  linkExists?: (title: string) => boolean
  /** Notes for the "[[" popup (at most 8 shown). Without it, "[[" shows no popup. */
  suggestNotes?: (query: string) => { title: string; folder: string }[]
  /** Ctrl/Cmd+click on a #tag: the tag as written, without "#". */
  openTag?: (tag: string) => void
  /** Tags (without "#") for the "#" popup (at most 8 shown). Without it, "#" shows no popup. */
  suggestTags?: (query: string) => string[]
  /** Folded headings changed (see getFolds()); e.g. remember them for this note. */
  onFoldsChange?: (folds: string[]) => void
  /** Draws formulas and diagrams (see visuals.ts). Without it they stay plain text. Call refreshVisuals() after its answers change. */
  visuals?: VisualHost
  /** The "/sketch" command: open the drawing editor, then call insertImage(). Without it the command is hidden. */
  onSketchRequest?: () => void
  /** "Edit Sketch" on a selected SVG picture (or a double-click on it): its src as in the note. */
  onSketchEdit?: (src: string) => void
  /** A reminder (⏰) was set or changed with the date picker (/remind or a click on one). */
  onReminderSet?: () => void
  /** A web address pasted on its own: the page's title (or null), shown as the link's text when it arrives. */
  linkTitle?: (url: string) => Promise<string | null>
  /** Show page titles for pasted links (default true). Change it later with setLinkTitles(). */
  linkTitles?: boolean
}

export interface ActiveState {
  block: BlockType | null
  bold: boolean
  italic: boolean
  underline: boolean
  strike: boolean
  list: ListType | null
  link: boolean
  /** Set when the caret is in a table. */
  table: TableInfo | null
  canUndo: boolean
  canRedo: boolean
  /** Highlight colour at the selection ('yellow', 'green', …, 'custom'), or null. */
  highlight: string | null
  /** Text colour at the selection ('red', …, 'custom'), or null. */
  textColor: string | null
}

export interface NotterEditor {
  getMarkdown(): string
  /** The selected part as Markdown, as it's written in the note; null when nothing is selected. */
  selectionMarkdown(): string | null
  /** Replaces the content without an undo step and without calling onChange (history is reset). */
  setMarkdown(md: string): void
  /**
   * Changes the content to `md` as an edit (one undo step, onChange is
   * called): only the part that differs is replaced (e.g. the board view).
   */
  replaceMarkdown(md: string): void
  focus(atStart?: boolean): void
  setBlock(t: BlockType): void
  toggleMark(m: 'bold' | 'italic' | 'underline' | 'strike'): void
  toggleList(l: ListType): void
  insertTable(rows?: number, cols?: number): void
  /**
   * A table filled with plain text (e.g. an imported CSV file), at the caret.
   * `header`: the first row is the header row; otherwise an empty one is added
   * (Markdown tables always have one). Short rows are padded; line breaks in a
   * cell stay line breaks; spaces around a cell's text are dropped.
   */
  /** `afterAttachment`: put the table below the line holding the attachment chip with this href (else at the caret). */
  insertTableData(rows: string[][], header?: boolean, afterAttachment?: string): void
  /**
   * Adds or removes a row or column (or the whole table) where the caret is, or
   * sorts the rows under the header by the caret's column ('sortAsc' A→Z,
   * 'sortDesc' Z→A; empty cells last). One undo step. False if it can't be
   * done there (read-only, not in a table, a row above the header, or sorting
   * a table where a cell spans several rows).
   */
  tableAction(action: TableAction): boolean
  /** For a right-click at (x, y): if it's in a table cell, puts the caret there and returns true. */
  selectCellAt(x: number, y: number): boolean
  /**
   * The checklist holding the caret (the outermost one, sub-items included):
   * how many items and how many are ticked; null when the caret isn't in one.
   */
  checklistInfo(): ChecklistInfo | null
  /**
   * Tidies the checklist holding the caret (the outermost one): 'moveCheckedToBottom'
   * (unchecked items first, each group in its order; sub-items move with their
   * item, nested checklists are tidied too), 'uncheckAll', 'checkAll' or
   * 'deleteChecked' (an item's sub-items go with it). One undo step; nothing
   * changes when there's nothing to do. False when the caret isn't in a
   * checklist or the note is read-only.
   */
  checklistAction(action: ChecklistAction): boolean
  /** null removes the link. */
  setLink(href: string | null): void
  /** `alt`: the picture's description (e.g. "Sketch"). */
  insertImage(src: string, alt?: string): void
  /** Points the picture `oldSrc` (the selected one if it is, else the first) at `newSrc`; false if it's gone. */
  replaceImage(oldSrc: string, newSrc: string): boolean
  /** Points pictures, attached files and links at other files (`map`: old link -> new link), as one
   *  step that isn't undone separately. Returns how many changed. */
  relinkFiles(map: Map<string, string>): number
  /** Draws formulas and diagrams again (an add-on was installed or removed, the theme changed). */
  refreshVisuals(): void
  /** A link to an attached file (PDF, …), shown with a paperclip. */
  insertFileLink(name: string, href: string): void
  undo(): void
  redo(): void
  active(): ActiveState
  /** For the toolbar: called after every selection, content or stored-mark change. Returns unsubscribe. */
  onSelectionUpdate(cb: () => void): () => void
  setMathEnabled(on: boolean): void
  /** Highlights all matches, case- and accent-insensitive ("cafe" matches "Café"). */
  setHighlight(query: string): { count: number }
  findNext(): void
  findPrev(): void
  clearHighlight(): void
  /**
   * Replaces the current match (or, if it is in a formula or diagram, the next
   * one that isn't) and moves on to the next match. The new text takes the
   * formatting of the match's first character. One undo step. `count`: the
   * matches now; `replaced`: 1, or 0 if nothing could be replaced.
   */
  replace(text: string): { count: number; replaced: number }
  /** Replaces every match (formulas and diagrams are skipped) in one undo step. */
  replaceAll(text: string): { count: number; replaced: number }
  /** Moves the line (list item, table row, heading with its section) up or down, as one undo step; false if it can't move. */
  moveLines(dir: 'up' | 'down'): boolean
  /** Adds a cursor on the line above the top cursor / below the bottom one (Ctrl+Alt+↑ / ↓). */
  addCursor(dir: 'up' | 'down'): boolean
  /** Selects the word at the cursor, or also the next place with the selected text (Ctrl+Shift+D). */
  selectNextMatch(): boolean
  /** Selects every place with the selected text (or the word at the cursor), each with a cursor; how many. */
  selectAllMatches(): number
  /** Selects every match of the find bar's text (see setHighlight), the current one as the main cursor; how many. */
  selectAllFound(): number
  /** Read-only mode (e.g. notes in Recently Deleted). */
  setEditable(on: boolean): void
  setSlashOptions(o: SlashOptions): void
  /** Replaces the given link/tag callbacks (others stay) and redraws the links. */
  setLinkOptions(o: Partial<NoteLinkOptions>): void
  /** Redraws [[links]] as resolved/unresolved (call when notes were created, renamed or deleted). */
  refreshLinks(): void
  setSelectAllMode(m: SelectAllMode): void
  /** Inserts plain text at the caret (replacing the selection), e.g. today's date. */
  insertText(text: string): void
  /** Runs a slash command (e.g. "image", "date") at the caret; false if it isn't available there. */
  runSlash(name: string): boolean
  /** Title, Heading and Subheading lines (h1-h3) in document order; empty ones are skipped. */
  outline(): OutlineItem[]
  /** Called when the outline changes (headings added, removed, renamed or moved). Returns unsubscribe. */
  onOutlineChange(cb: (items: OutlineItem[]) => void): () => void
  /** Caret to the end of the heading at `pos`, heading smoothly scrolled near the top, editor focused. */
  goToHeading(pos: number): void
  /** The heading's DOM element (to work out which heading is on screen), or null. */
  headingElement(pos: number): HTMLElement | null
  /** Puts the caret where a template said (see fillTemplate), focuses and scrolls to it. No undo step. */
  placeCaret(caret: TemplateCaret): void
  /**
   * The text of each text block (line, heading, list item, table cell), for
   * counting words. `selection`: only the selected part, or null when nothing
   * is selected. Line breaks inside a block are "\n".
   */
  textBlocks(selection?: boolean): string[] | null
  /** Toggles the default (yellow) highlight on the selection (Ctrl/Cmd+Shift+H). */
  toggleHighlight(): void
  /** Highlights the selection in a palette colour ('yellow', 'green', 'blue', 'pink', 'purple', 'red'); null removes it. */
  setHighlightColor(color: string | null): void
  /** Colours the selected text ('red', 'orange', 'green', 'blue', 'purple', 'gray'); null removes it. */
  setTextColor(color: string | null): void
  /** Removes highlight and text colour from the selection. */
  clearColors(): void
  /** Opens the highlight/text colour palette under `anchor` (e.g. the toolbar button), or at the caret. */
  openColorPalette(anchor?: HTMLElement | null): void
  /** Folded headings, as keys that survive reopening the note (fold state is not saved in the file). */
  getFolds(): string[]
  /** Folds the headings with these keys (from getFolds()), unfolding the others. No undo step, no onChange. */
  setFolds(folds: string[]): void
  /** Folds or unfolds the section the caret is in; false if there is none. */
  toggleFold(): boolean
  /** Pasted web addresses get their page's title (and Google Maps links "📍 <place>"). */
  setLinkTitles(on: boolean): void
  destroy(): void
}

/** Settings as stored by the app may be partial or empty: fill in the defaults. */
const normalizeSlashOptions = (o: Partial<SlashOptions> | undefined): SlashOptions => ({
  dateFormat: o?.dateFormat?.trim() || DEFAULT_SLASH_OPTIONS.dateFormat,
  timeFormat: o?.timeFormat?.trim() || DEFAULT_SLASH_OPTIONS.timeFormat,
  snippets: Array.isArray(o?.snippets) ? o.snippets : [],
  weekStartsOn: o?.weekStartsOn === 0 ? 0 : 1,
  smartDates: o?.smartDates !== false,
})

export function createEditor(opts: EditorOptions): NotterEditor {
  let mathEnabled = opts.mathEnabled ?? true
  let highlightQuery = ''
  let slashOptions = normalizeSlashOptions(opts.slash)
  let selectAllMode: SelectAllMode = opts.selectAll ?? 'progressive'
  let linkTitlesOn = opts.linkTitles ?? true
  const listeners = new Set<() => void>()
  const notify = () => listeners.forEach((cb) => cb())

  const reminders = createReminders({
    options: () => ({ weekStartsOn: slashOptions.weekStartsOn, timeFormat: slashOptions.timeFormat }),
    onReminderSet: () => opts.onReminderSet?.(),
  })

  const smartDates = createSmartDates({
    enabled: () => slashOptions.smartDates !== false,
    dayFirst: () => dayFirst(slashOptions.dateFormat),
    timeFormat: () => slashOptions.timeFormat,
    pick: (kind, from, to, date, timed, anchor) => reminders.openReplacing(kind, from, to, date, timed, anchor),
  })

  const emoji = createEmoji()

  const slash = createSlash({
    options: () => slashOptions,
    onLinkRequest: opts.onLinkRequest,
    onImageRequest: opts.onImageRequest,
    onCsvRequest: opts.onCsvRequest,
    onSketchRequest: opts.onSketchRequest,
    openWhen: (kind) => reminders.open(kind),
    openEmoji: (at) => emoji.openAt(at),
  })

  let linkOptions: NoteLinkOptions = {
    openNoteLink: opts.openNoteLink,
    linkExists: opts.linkExists,
    suggestNotes: opts.suggestNotes,
    openTag: opts.openTag,
    suggestTags: opts.suggestTags,
  }
  const noteLinks = createNoteLinks({ options: () => linkOptions })

  // Folded headings: tell the app when the set of folded headings changes.
  let lastFolds = '[]'
  const folding = createFolding(() => {
    if (!opts.onFoldsChange || editor.isDestroyed) return
    const keys = foldKeysOf(editor.state)
    const json = JSON.stringify(keys)
    if (json === lastFolds) return
    lastFolds = json
    opts.onFoldsChange(keys)
  })

  const behaviour = Extension.create({
    name: 'notterBehaviour',
    priority: 1000,
    addKeyboardShortcuts() {
      return {
        // Tab accepts a math ghost result; otherwise falls through (list indent, next cell).
        Tab: () => acceptGhost(this.editor.state, this.editor.view.dispatch),
        // 'all' falls through to TipTap's Select All.
        'Mod-a': () => selectAllMode === 'progressive' && progressiveSelectAll(this.editor.state, this.editor.view.dispatch),
      }
    },
    addProseMirrorPlugins() {
      return [
        findPlugin(),
        ...(opts.evaluateMath ? [mathPlugin(opts.evaluateMath, () => mathEnabled)] : []),
        imageFilesPlugin(() => opts.onImageFile, () => opts.fileAsTable),
        linkClickPlugin(() => opts.openLink),
        openCursorPlugin(),
        attachmentClickPlugin(() => opts.openLink),
        visualsPlugin(() => opts.visuals),
        sketchEditPlugin(() => opts.onSketchEdit),
      ]
    },
  })

  const editor = new Editor({
    element: opts.element,
    extensions: [
      ...createExtensions({ resolveImage: opts.resolveImage, placeholder: opts.placeholder }),
      behaviour,
      slash.extension,
      noteLinks.extension,
      folding,
      reminders.extension,
      smartDates.extension,
      MoveLines,
      MultiCursor,
      createLinkTitles({ enabled: () => linkTitlesOn, fetchTitle: opts.linkTitle }),
      emoji.extension,
    ],
    editorProps: {
      attributes: { class: 'notter-editor', spellcheck: 'true', autocapitalize: 'sentences' },
    },
  })

  // Outline: recomputed only when the document changed and someone listens.
  const outlineListeners = new Set<(items: OutlineItem[]) => void>()
  let outlineCache: { doc: EditorState['doc']; items: OutlineItem[] } | null = null
  let lastOutline: OutlineItem[] = []
  const currentOutline = () => {
    const { doc } = editor.state
    if (outlineCache?.doc !== doc) outlineCache = { doc, items: extractOutline(doc) }
    return outlineCache.items
  }
  const checkOutline = () => {
    if (!outlineListeners.size) return
    const items = currentOutline()
    if (sameOutline(items, lastOutline)) return
    lastOutline = items
    outlineListeners.forEach((cb) => cb(items))
  }

  editor.on('update', () => opts.onChange())
  editor.on('transaction', () => {
    notify()
    checkOutline() // cheap unless the document changed (cached per doc)
  })

  const dispatchFind = (meta: FindMeta) => {
    editor.view.dispatch(editor.state.tr.setMeta(findKey, meta).setMeta('addToHistory', false))
  }

  const scrollToCurrentMatch = () => {
    // A match in a folded section: unfold it first.
    const find = findKey.getState(editor.state)
    const match = find?.matches[find.current]
    if (match) reveal(editor.view, match.from)
    const el = editor.view.dom.querySelector('.find-match-current')
    if (el && typeof el.scrollIntoView === 'function') el.scrollIntoView({ block: 'center' })
  }

  /** Fresh state (new document, empty history); plugins keep their settings. */
  const loadMarkdown = (md: string) => {
    closePopup()
    // Headings folded before (e.g. the note changed on disk) stay folded.
    const folds = foldKeysOf(editor.state)
    let doc = parseMarkdown(md, editor.schema)
    // Room to type after a final list/table/code block. Added here rather than
    // by TipTap's TrailingNode on the first click, which would count as an
    // edit (onChange + an undo step). Trailing empty paragraphs are not saved.
    if (doc.lastChild?.type.name !== 'paragraph') {
      doc = doc.copy(doc.content.addToEnd(editor.schema.nodes.paragraph.create()))
    }
    const state = EditorState.create({ doc, plugins: editor.state.plugins, selection: TextSelection.atStart(doc) })
    editor.view.updateState(state)
    if (folds.length) setFoldKeys(editor.view, folds)
    if (highlightQuery) dispatchFind({ type: 'set', query: highlightQuery })
    notify()
    checkOutline()
  }

  loadMarkdown(opts.markdown)

  /** Next/previous match: becomes current, gets selected and scrolled into view. */
  const move = (step: 1 | -1) => {
    if (!findKey.getState(editor.state)?.matches.length) return
    dispatchFind({ type: 'move', step })
    selectCurrentMatch()
  }

  const selectCurrentMatch = () => {
    const { matches, current } = findKey.getState(editor.state)!
    const match = matches[current]
    if (match) editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(editor.state.doc, match.from, match.to)))
    scrollToCurrentMatch()
  }

  /** The matches Replace may change right now (none in a read-only note). */
  const replaceable = (): { count: number; matches: Match[]; current: number } => {
    const find = findKey.getState(editor.state)
    const count = find?.matches.length ?? 0
    if (!find || !count || !editor.isEditable) return { count, matches: [], current: -1 }
    const { doc } = editor.state
    return { count, matches: find.matches.filter((m) => canReplace(doc, m)), current: find.matches[Math.max(find.current, 0)].from }
  }

  /** An edit as an undo step of its own: typing just before or after it isn't merged in. */
  const dispatchStep = (tr: Transaction) => {
    editor.view.dispatch(closeHistory(tr))
    editor.view.dispatch(closeHistory(editor.state.tr))
  }

  return {
    getMarkdown: () => serializeMarkdown(editor.state.doc),
    selectionMarkdown: () => selectionMarkdown(editor.state),
    setMarkdown: loadMarkdown,
    replaceMarkdown: (md) => {
      let next = parseMarkdown(md, editor.schema)
      if (next.lastChild?.type.name !== 'paragraph') next = next.copy(next.content.addToEnd(editor.schema.nodes.paragraph.create()))
      const doc = editor.state.doc
      const start = doc.content.findDiffStart(next.content)
      if (start == null) return
      let { a: endA, b: endB } = doc.content.findDiffEnd(next.content)!
      const overlap = start - Math.min(endA, endB)
      if (overlap > 0) {
        endA += overlap
        endB += overlap
      }
      editor.view.dispatch(editor.state.tr.replace(start, endA, next.slice(start, endB)))
    },
    focus: (atStart) => {
      editor.commands.focus(atStart ? 'start' : undefined)
    },
    setBlock: (t) => setBlock(editor, t),
    toggleMark: (m) => {
      const chain = editor.chain().focus()
      if (m === 'bold') chain.toggleBold().run()
      else if (m === 'italic') chain.toggleItalic().run()
      else if (m === 'underline') chain.toggleUnderline().run()
      else chain.toggleStrike().run()
    },
    toggleList: (l) => toggleList(editor, l),
    insertTable: (rows = 3, cols = 3) => {
      editor.chain().focus().insertTable({ rows, cols, withHeaderRow: true }).run()
    },
    insertTableData: (rows, header = true, afterAttachment) => {
      if (!rows.length || !editor.isEditable) return
      const table = tableNode(editor.state.schema, rows, header)
      editor
        .chain()
        .focus()
        .command(({ tr }) => {
          let chipLineEnd = -1
          if (afterAttachment) {
            tr.doc.descendants((node, pos) => {
              if (chipLineEnd !== -1) return false
              if (node.type.name === 'attachment' && node.attrs.href === afterAttachment) {
                chipLineEnd = tr.doc.resolve(pos).end()
              }
            })
          }
          if (chipLineEnd !== -1) tr.setSelection(TextSelection.create(tr.doc, chipLineEnd))
          // Never replace a selected chip (or image) with the table.
          else if (tr.selection instanceof NodeSelection) tr.setSelection(TextSelection.near(tr.doc.resolve(tr.selection.to)))
          tr.replaceSelectionWith(table).scrollIntoView()
          return true
        })
        .run()
    },
    tableAction: (action) => {
      if (!editor.isEditable) return false
      const done = tableCommand(action)(editor.state, editor.view.dispatch)
      editor.view.focus()
      return done
    },
    selectCellAt: (x, y) => selectCellAt(editor.view, x, y),
    checklistInfo: () => checklistInfo(editor.state),
    checklistAction: (action) => {
      if (!editor.isEditable) return false
      const done = checklistCommand(action)(editor.state, editor.view.dispatch)
      editor.view.focus()
      return done
    },
    setLink: (href) => {
      const chain = editor.chain().focus()
      if (!href) {
        chain.extendMarkRange('link').unsetLink().run()
      } else if (editor.state.selection.empty && !editor.isActive('link')) {
        chain.insertContent({ type: 'text', text: href, marks: [{ type: 'link', attrs: { href } }] }).run()
      } else {
        chain.extendMarkRange('link').setLink({ href }).run()
      }
    },
    insertImage: (src, alt) => {
      editor.chain().focus().insertContent({ type: 'image', attrs: { src, alt: alt ?? null } }).run()
    },
    relinkFiles: (map) => {
      const { state } = editor
      const tr = state.tr
      let n = 0
      state.doc.descendants((node, pos) => {
        const key = node.type.name === 'image' ? 'src' : node.type.name === 'attachment' ? 'href' : null
        const next = key ? map.get(String(node.attrs[key] ?? '')) : undefined
        if (key && next !== undefined) {
          tr.setNodeMarkup(pos, undefined, { ...node.attrs, [key]: next })
          n++
        }
        for (const mark of node.marks) {
          const href = mark.type.name === 'link' ? map.get(String(mark.attrs.href ?? '')) : undefined
          if (href !== undefined && node.isText) {
            tr.addMark(pos, pos + node.nodeSize, mark.type.create({ ...mark.attrs, href }))
            n++
          }
        }
      })
      if (n) editor.view.dispatch(tr.setMeta('addToHistory', false))
      return n
    },
    replaceImage: (oldSrc, newSrc) => {
      const { state } = editor
      let at = -1
      const sel = state.selection
      if (sel instanceof NodeSelection && sel.node.type.name === 'image' && sel.node.attrs.src === oldSrc) at = sel.from
      else {
        state.doc.descendants((node, pos) => {
          if (at !== -1) return false
          if (node.type.name === 'image' && node.attrs.src === oldSrc) at = pos
        })
      }
      if (at === -1) return false
      const node = state.doc.nodeAt(at)!
      const tr = state.tr.setNodeMarkup(at, undefined, { ...node.attrs, src: newSrc })
      tr.setSelection(NodeSelection.create(tr.doc, at))
      editor.view.dispatch(tr.scrollIntoView())
      editor.view.focus()
      return true
    },
    refreshVisuals: () => {
      if (!editor.view.isDestroyed) refreshVisuals(editor.view)
    },
    insertFileLink: (name, href) => {
      editor
        .chain()
        .focus()
        .insertContent({ type: 'attachment', attrs: { href, name: name || 'Attachment' } })
        .run()
    },
    undo: () => {
      editor.chain().focus().undo().run()
    },
    redo: () => {
      editor.chain().focus().redo().run()
    },
    active: () => {
      const { state } = editor
      const { $from } = state.selection
      const list = findList($from)
      return {
        block: blockTypeOf($from.parent),
        bold: editor.isActive('bold'),
        italic: editor.isActive('italic'),
        underline: editor.isActive('underline'),
        strike: editor.isActive('strike'),
        list: list ? listTypeOf(list.node) : null,
        link: editor.isActive('link'),
        table: tableInfo(state),
        canUndo: undoDepth(state) > 0,
        canRedo: redoDepth(state) > 0,
        ...activeColors(state),
      }
    },
    onSelectionUpdate: (cb) => {
      listeners.add(cb)
      return () => listeners.delete(cb)
    },
    setMathEnabled: (on) => {
      mathEnabled = on
      dispatchMathEnabled(editor.view, on)
    },
    setHighlight: (query) => {
      highlightQuery = query
      dispatchFind({ type: 'set', query })
      scrollToCurrentMatch()
      return { count: findKey.getState(editor.state)?.matches.length ?? 0 }
    },
    findNext: () => move(1),
    findPrev: () => move(-1),
    clearHighlight: () => {
      highlightQuery = ''
      dispatchFind({ type: 'clear' })
    },
    replace: (text) => {
      const { count, matches, current } = replaceable()
      // The current match, or the next one that can be replaced.
      const match = matches.find((m) => m.from >= current) ?? matches[0]
      if (!match) return { count, replaced: 0 }
      const tr = editor.state.tr
      replaceMatch(tr, match, text)
      // The next match comes after the new text (which isn't searched again).
      const end = match.from + text.length
      tr.setSelection(TextSelection.create(tr.doc, end)).setMeta(findKey, { type: 'after', pos: end })
      dispatchStep(tr)
      selectCurrentMatch()
      return { count: findKey.getState(editor.state)?.matches.length ?? 0, replaced: 1 }
    },
    replaceAll: (text) => {
      const { count, matches } = replaceable()
      if (!matches.length) return { count, replaced: 0 }
      const tr = editor.state.tr
      // From the last to the first, so the positions of the others stay right.
      for (let i = matches.length - 1; i >= 0; i--) replaceMatch(tr, matches[i], text)
      dispatchStep(tr)
      return { count: findKey.getState(editor.state)?.matches.length ?? 0, replaced: matches.length }
    },
    moveLines: (dir) => {
      if (!editor.isEditable) return false
      const moved = moveBlocks(editor.view, dir === 'up' ? -1 : 1)
      editor.view.focus()
      return moved
    },
    addCursor: (dir) => {
      const added = addCursor(editor.view, dir === 'up' ? -1 : 1)
      editor.view.focus()
      return added
    },
    selectNextMatch: () => {
      const done = selectNextMatch(editor.view)
      editor.view.focus()
      return done
    },
    selectAllMatches: () => {
      const n = selectAllMatches(editor.view)
      editor.view.focus()
      return n
    },
    selectAllFound: () => {
      const find = findKey.getState(editor.state)
      if (!find?.query) return 0
      const n = selectAllMatches(editor.view, find.query, find.matches[find.current]?.from)
      editor.view.focus()
      return n
    },
    setEditable: (on: boolean) => {
      if (!on) {
        slash.close()
        noteLinks.close()
        emoji.close()
        closePopup()
        reminders.close()
        smartDates.close()
      }
      if (editor.isEditable !== on) editor.setEditable(on, false)
    },
    setSlashOptions: (o) => {
      const before = slashOptions
      slashOptions = normalizeSlashOptions(o)
      // Reminder chips show the time in the chosen format.
      if (slashOptions.timeFormat !== before.timeFormat) reminders.refresh()
      // Smart dates: on or off, and 03/04 read as the dates are written.
      if (slashOptions.smartDates !== before.smartDates || dayFirst(slashOptions.dateFormat) !== dayFirst(before.dateFormat)) {
        smartDates.refresh()
      }
    },
    setLinkOptions: (o) => {
      linkOptions = { ...linkOptions, ...o }
      noteLinks.refresh()
    },
    refreshLinks: () => noteLinks.refresh(),
    setSelectAllMode: (m) => {
      selectAllMode = m === 'all' ? 'all' : 'progressive'
    },
    runSlash: (name) => slash.run(name),
    insertText: (text) => {
      if (!text || !editor.isEditable) return
      const lines = text.replace(/\r\n?/g, '\n').split('\n')
      editor
        .chain()
        .focus()
        .command(({ tr, state }) => {
          const { $from } = state.selection
          const inCell = $from.depth > 1 && /^table(Cell|Header)$/.test($from.node(-1).type.name)
          if (lines.length === 1 || $from.parent.type.spec.code) {
            tr.insertText(lines.join('\n'))
          } else if (inCell) {
            tr.insertText(lines.join(' '))
          } else {
            // Several lines: one paragraph each, the first and last joining the current line.
            const { schema } = state
            const paragraphs = lines.map((l) => schema.nodes.paragraph.create(null, l ? schema.text(l) : null))
            tr.replaceSelection(new Slice(Fragment.from(paragraphs), 1, 1))
          }
          tr.scrollIntoView()
          return true
        })
        .run()
    },
    outline: () => currentOutline(),
    onOutlineChange: (cb) => {
      if (!outlineListeners.size) lastOutline = currentOutline()
      outlineListeners.add(cb)
      return () => outlineListeners.delete(cb)
    },
    goToHeading: (pos) => {
      const { doc } = editor.state
      if (pos < 0 || pos >= doc.content.size) return
      const node = doc.nodeAt(pos)
      if (!node?.isTextblock) return
      const end = pos + 1 + node.content.size
      editor.view.dispatch(editor.state.tr.setSelection(TextSelection.create(doc, end)))
      editor.view.focus()
      const el = editor.view.nodeDOM(pos)
      if (el instanceof HTMLElement) scrollToTop(el)
    },
    headingElement: (pos) => headingDOM(editor.view, pos),
    placeCaret: (caret) => {
      const { state } = editor
      const tr = state.tr.setMeta('addToHistory', false)
      let target: { pos: number; size: number } | null = null
      if (caret !== 'end') {
        let k = 0
        state.doc.descendants((node, pos) => {
          if (target) return false
          if (!node.isTextblock) return true
          if (k++ === caret.block) target = { pos: pos + 1, size: node.content.size }
          return false
        })
        // The caret's empty line was the last one (not saved): add it back.
        if (!target && editor.isEditable) {
          tr.insert(tr.doc.content.size, state.schema.nodes.paragraph.create())
          target = { pos: tr.doc.content.size - 1, size: 0 }
        }
      }
      const t = target as { pos: number; size: number } | null
      const sel =
        caret === 'end' || !t
          ? TextSelection.atEnd(tr.doc)
          : TextSelection.create(tr.doc, t.pos + Math.min(caret.from, t.size), t.pos + Math.min(caret.to, t.size))
      editor.view.dispatch(tr.setSelection(sel).scrollIntoView())
      editor.view.focus()
    },
    textBlocks: (selection = false) => {
      const { doc, selection: sel } = editor.state
      if (selection && sel.empty) return null
      const [from, to] = selection ? [sel.from, sel.to] : [0, doc.content.size]
      const out: string[] = []
      const leaf = (node: { type: { name: string } }) => (node.type.name === 'hardBreak' ? '\n' : '')
      doc.nodesBetween(from, to, (node, pos) => {
        if (!node.isTextblock) return true
        const start = Math.max(from, pos + 1)
        const end = Math.min(to, pos + 1 + node.content.size)
        out.push(end > start ? doc.textBetween(start, end, '\n', leaf) : '')
        return false
      })
      return out
    },
    toggleHighlight: () => {
      if (editor.isEditable) editor.chain().focus().toggleMark('highlight').run()
    },
    setHighlightColor: (color) => {
      applyColor(editor, 'highlight', color)
    },
    setTextColor: (color) => {
      applyColor(editor, 'textColor', color)
    },
    clearColors: () => clearColors(editor),
    openColorPalette: (anchor) => openColorPalette(editor, anchor ?? null),
    getFolds: () => foldKeysOf(editor.state),
    setFolds: (folds) => setFoldKeys(editor.view, folds),
    toggleFold: () => toggleFoldAtCaret(editor.view),
    setLinkTitles: (on) => {
      linkTitlesOn = on
    },
    destroy: () => {
      listeners.clear()
      outlineListeners.clear()
      closePopup()
      editor.destroy()
    },
  }
}
