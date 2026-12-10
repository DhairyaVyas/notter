// Slash commands: typing "/" at the start of a line or after a space opens a
// menu of commands (block types, lists, inserts, dates, user snippets);
// typing more letters filters it.
//
// Built on @tiptap/suggestion, which tracks the "/query" text in plugin state
// only: opening, filtering and closing the menu never change the document
// (no onChange, no undo step). Running a command deletes the "/query" and
// inserts the result.

import { Extension, type Editor, type Range } from '@tiptap/core'
import { Suggestion, exitSuggestion, type SuggestionProps } from '@tiptap/suggestion'
import { isHistoryTransaction } from '@tiptap/pm/history'
import { Fragment, Slice, type Node as PMNode, type Schema } from '@tiptap/pm/model'
import { Plugin, PluginKey, TextSelection, type EditorState, type Selection, type Transaction } from '@tiptap/pm/state'
import { canSplit } from '@tiptap/pm/transform'
import type { EditorView } from '@tiptap/pm/view'
import { findList, listTypeOf, setBlock, toggleList, type BlockType, type ListType } from './commands'
import { setCallout } from './callouts'
import { checklistCommand, inChecklist, type ChecklistAction } from './checklists'
import { openColorPalette } from './colors'
import { addColumn, insertColumns, removeColumns } from './columns'
import { foldAll, headingAt, toggleFoldAtCaret } from './folding'
import { MultiSelection } from './multicursor'
import type { CalloutKind } from './markdown/formats'
import { DEFAULT_DATE_FORMAT, DEFAULT_TIME_FORMAT, formatDate, formatDateTime } from './dateformat'
import { parseMarkdown } from './markdown'
import { sortableAt, tableCommand, type TableAction } from './tables'
import { DatePicker, SlashMenu, placePopup, type IconName } from './slash-ui'

export interface Snippet {
  /** The command name, typed after the slash (no slash, no spaces). */
  trigger: string
  /** Markdown. Placeholders: {date}, {time}, {datetime}, {cursor}. */
  text: string
  description?: string
}

export interface SlashOptions {
  dateFormat: string
  timeFormat: string
  snippets: Snippet[]
  /** 0 = Sunday, 1 = Monday (date picker). */
  weekStartsOn: 0 | 1
  /** Dates written in words or numbers get an underline that turns them into pills (smartdates-ext.ts). */
  smartDates?: boolean
}

export const DEFAULT_SLASH_OPTIONS: SlashOptions = {
  dateFormat: DEFAULT_DATE_FORMAT,
  timeFormat: DEFAULT_TIME_FORMAT,
  snippets: [],
  weekStartsOn: 1,
  smartDates: true,
}

export type SlashGroup = 'Text' | 'Lists' | 'Insert' | 'Table' | 'Date & time' | 'Snippets'

export interface SlashCommandInfo {
  name: string
  label: string
  hint: string
  group: SlashGroup
}

interface RunContext {
  editor: Editor
  options: SlashOptions
  host: SlashHost
  openDatePicker: () => void
}

interface SlashCommand extends SlashCommandInfo {
  aliases: string[]
  icon: IconName
  /** Usable inside a table cell (inserts inline content only). */
  inline: boolean
  /** Markdown of a user snippet. */
  snippet?: string
  needs?: 'link' | 'image' | 'csv' | 'sketch'
  /** Only shown with the caret in a table (adding/removing rows and columns). */
  tableOnly?: boolean
  /** Only shown where this is true (e.g. "Remove columns" in columns). */
  when?: (doc: PMNode, pos: number) => boolean
  run: (ctx: RunContext, range: Range) => void
}

export interface SlashHost {
  options(): SlashOptions
  onLinkRequest?: () => void
  onImageRequest?: () => void
  onCsvRequest?: () => void
  onSketchRequest?: () => void
  /** /remind, /countdown and /since: the picker that inserts one at the caret (reminders.ts). */
  openWhen?: (kind: 'reminder' | 'countdown' | 'since') => void
  /** /emoji: the emoji list opens at the ":" about to be put at `at` (emoji.ts). */
  openEmoji?: (at: number) => void
}

// --------------------------------------------------------------- commands

/**
 * For commands that act on the whole line: the "/query" plus the space that
 * separated it from the text before, so "Plan /heading" leaves no trailing
 * space behind (it would be saved as "&#32;").
 */
function lineRange(doc: PMNode, range: Range): Range {
  const $from = doc.resolve(range.from)
  const $to = doc.resolve(range.to)
  if ($from.parentOffset === 0) return range
  const before = $from.parent.textBetween($from.parentOffset - 1, $from.parentOffset, '\n', '\n')
  const after = $to.parent.textBetween($to.parentOffset, Math.min($to.parentOffset + 1, $to.parent.content.size), '\n', '\n')
  return before === ' ' && /^\s?$/.test(after) ? { from: range.from - 1, to: range.to } : range
}

/** A focused chain that starts by deleting the typed "/query" (`line`: see lineRange). */
const removeQuery = (editor: Editor, range: Range, line = true) =>
  editor
    .chain()
    .focus()
    .deleteRange(line ? lineRange(editor.state.doc, range) : range)

const blockCommand = (type: BlockType) => (ctx: RunContext, range: Range) => {
  removeQuery(ctx.editor, range).run()
  setBlock(ctx.editor, type)
}

const listCommand = (type: ListType) => (ctx: RunContext, range: Range) => {
  removeQuery(ctx.editor, range).run()
  // Unlike the toolbar button, never toggles an existing list of this type off.
  const list = findList(ctx.editor.state.selection.$from)
  if (!list || listTypeOf(list.node) !== type) toggleList(ctx.editor, type)
}

const textCommand = (text: (o: SlashOptions) => string) => (ctx: RunContext, range: Range) => {
  const value = text(ctx.options)
  ctx.editor
    .chain()
    .focus()
    .command(({ tr }) => {
      tr.insertText(value, range.from, range.to)
      return true
    })
    .run()
}

/** A new block of `make`'s kind on this line if it's empty, else on a new line after the caret (like /code). */
const newBlock = (ctx: RunContext, range: Range, make: (chain: ReturnType<Editor['chain']>) => ReturnType<Editor['chain']>) => {
  const { editor } = ctx
  const line = lineRange(editor.state.doc, range)
  const empty = editor.state.doc.resolve(line.from).parent.content.size === line.to - line.from
  const chain = removeQuery(editor, range)
  if (!empty) chain.splitBlock()
  make(chain).run()
}

/** What /diagram starts with: a small flowchart to change. */
export const DIAGRAM_TEMPLATE = 'flowchart TD\n  A[Start] --> B{Ready?}\n  B -->|Yes| C[Go]\n  B -->|No| D[Wait]'

const tableAction = (action: TableAction) => (ctx: RunContext, range: Range) => {
  removeQuery(ctx.editor, range).run()
  tableCommand(action)(ctx.editor.state, ctx.editor.view.dispatch)
}

const tableCmd = (
  name: string,
  label: string,
  icon: IconName,
  action: TableAction,
  aliases: string[] = [],
  when?: SlashCommand['when'],
): SlashCommand => cmd({ name, label, group: 'Table', icon, aliases, inline: true, tableOnly: true, when, run: tableAction(action) })

/** Only offered with the caret in a checklist. */
const checklistCmd = (name: string, label: string, icon: IconName, action: ChecklistAction, aliases: string[] = []): SlashCommand =>
  cmd({
    name,
    label,
    group: 'Lists',
    icon,
    aliases,
    when: inChecklist,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      checklistCommand(action)(editor.state, editor.view.dispatch)
    },
  })

const dayOffset = (days: number) => {
  const d = new Date()
  d.setDate(d.getDate() + days)
  return d
}

type Spec = Omit<SlashCommand, 'hint' | 'aliases' | 'inline'> & { aliases?: string[]; inline?: boolean }

const cmd = (spec: Spec): SlashCommand => ({
  aliases: [],
  inline: false,
  hint: `/${spec.name}`,
  ...spec,
})

// ----------------------------------- callouts, columns, colours, folding

const ancestor = (doc: PMNode, pos: number, name: string): PMNode | null => {
  const $pos = doc.resolve(pos)
  for (let d = $pos.depth; d > 0; d--) if ($pos.node(d).type.name === name) return $pos.node(d)
  return null
}
const notInColumns = (doc: PMNode, pos: number) => !ancestor(doc, pos, 'columns')
const inColumns = (doc: PMNode, pos: number) => !!ancestor(doc, pos, 'columns')

const calloutCmd = (name: string, kind: CalloutKind, label: string, icon: IconName, aliases: string[] = []) =>
  cmd({
    name,
    label,
    group: 'Insert',
    icon,
    aliases,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      setCallout(editor, kind)
    },
  })

/** In the Insert group: callout boxes and columns. */
const BOX_COMMANDS: SlashCommand[] = [
  // ("/note" is the link to a note.)
  calloutCmd('callout', 'note', 'Note box', 'calloutNote', ['box', 'info', 'alert', 'admonition', 'notebox']),
  calloutCmd('tip', 'tip', 'Tip box', 'calloutTip', ['hint']),
  calloutCmd('important', 'important', 'Important box', 'calloutImportant'),
  calloutCmd('warning', 'warning', 'Warning box', 'calloutWarning', ['warn']),
  calloutCmd('caution', 'caution', 'Caution box', 'calloutCaution', ['danger']),
  cmd({
    name: 'columns',
    label: 'Two columns',
    group: 'Insert',
    icon: 'columns',
    aliases: ['cols', '2columns', 'twocolumns', 'layout', 'sidebyside'],
    when: notInColumns,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      insertColumns(2, editor.state, editor.view.dispatch)
    },
  }),
  cmd({
    name: 'columns3',
    label: 'Three columns',
    group: 'Insert',
    icon: 'columns3',
    aliases: ['3columns', 'threecolumns'],
    when: notInColumns,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      insertColumns(3, editor.state, editor.view.dispatch)
    },
  }),
  cmd({
    name: 'thirdcolumn',
    label: 'Add a third column',
    group: 'Insert',
    icon: 'columnAdd',
    aliases: ['addthirdcolumn', 'morecolumns'],
    when: (doc, pos) => (ancestor(doc, pos, 'columns')?.childCount ?? 3) < 3,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      addColumn(editor.state, editor.view.dispatch)
    },
  }),
  cmd({
    name: 'removecolumns',
    label: 'Remove columns (keep text)',
    group: 'Insert',
    icon: 'columnsOff',
    aliases: ['uncolumns', 'nocolumns', 'stack'],
    when: inColumns,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      removeColumns(editor.state, editor.view.dispatch)
    },
  }),
]

/** In the Text group: highlighter, text colour, folding. */
const TEXT_EXTRAS: SlashCommand[] = [
  cmd({
    name: 'highlight',
    label: 'Highlight',
    group: 'Text',
    icon: 'highlight',
    aliases: ['mark', 'marker', 'highlighter'],
    run: ({ editor }, range) => {
      removeQuery(editor, range, false).toggleMark('highlight').run()
    },
  }),
  cmd({
    name: 'color',
    label: 'Highlight or text colour…',
    group: 'Text',
    icon: 'color',
    aliases: ['colour', 'textcolor', 'textcolour', 'palette'],
    run: ({ editor }, range) => {
      removeQuery(editor, range, false).run()
      openColorPalette(editor)
    },
  }),
  cmd({
    name: 'fold',
    label: 'Fold or unfold this section',
    group: 'Text',
    icon: 'fold',
    aliases: ['collapse', 'unfold', 'expand'],
    when: (doc, pos) => headingAt(doc, pos) !== null,
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      toggleFoldAtCaret(editor.view)
    },
  }),
  cmd({
    name: 'foldall',
    label: 'Fold all sections',
    group: 'Text',
    icon: 'foldAll',
    aliases: ['collapseall'],
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      foldAll(editor.view, true)
    },
  }),
  cmd({
    name: 'unfoldall',
    label: 'Unfold all sections',
    group: 'Text',
    icon: 'unfoldAll',
    aliases: ['expandall'],
    run: ({ editor }, range) => {
      removeQuery(editor, range).run()
      foldAll(editor.view, false)
    },
  }),
]

const BUILT_INS: SlashCommand[] = [
  // Text
  cmd({ name: 'title', label: 'Title', group: 'Text', icon: 'title', aliases: ['h1'], run: blockCommand('title') }),
  cmd({ name: 'heading', label: 'Heading', group: 'Text', icon: 'heading', aliases: ['h2'], run: blockCommand('heading') }),
  cmd({
    name: 'subheading',
    label: 'Subheading',
    group: 'Text',
    icon: 'subheading',
    aliases: ['h3'],
    run: blockCommand('subheading'),
  }),
  cmd({ name: 'body', label: 'Body', group: 'Text', icon: 'body', aliases: ['text', 'paragraph'], run: blockCommand('body') }),
  cmd({ name: 'monospaced', label: 'Monospaced', group: 'Text', icon: 'mono', aliases: ['mono'], run: blockCommand('mono') }),
  ...TEXT_EXTRAS,

  // Lists
  cmd({
    name: 'checklist',
    label: 'Checklist',
    group: 'Lists',
    icon: 'checklist',
    aliases: ['todo', 'task', 'checkbox'],
    run: listCommand('checklist'),
  }),
  cmd({ name: 'bulleted', label: 'Bulleted list', group: 'Lists', icon: 'bulleted', aliases: ['bullet', 'ul'], run: listCommand('bulleted') }),
  cmd({ name: 'dashed', label: 'Dashed list', group: 'Lists', icon: 'dashed', aliases: ['dash'], run: listCommand('dashed') }),
  cmd({ name: 'numbered', label: 'Numbered list', group: 'Lists', icon: 'numbered', aliases: ['number', 'ol'], run: listCommand('numbered') }),
  // Tidying a checklist (only with the caret in one)
  checklistCmd('movechecked', 'Move checked items to bottom', 'moveChecked', 'moveCheckedToBottom', ['checkedtobottom', 'sortchecked', 'tidy']),
  checklistCmd('uncheckall', 'Uncheck all', 'uncheckAll', 'uncheckAll', ['untickall', 'resetchecklist']),
  checklistCmd('checkall', 'Check all', 'checkAll', 'checkAll', ['tickall', 'completeall']),
  checklistCmd('deletechecked', 'Delete checked items', 'deleteChecked', 'deleteChecked', ['removechecked', 'clearchecked', 'clearcompleted']),

  // Insert
  cmd({
    name: 'table',
    label: 'Table',
    group: 'Insert',
    icon: 'table',
    run: ({ editor }, range) => {
      removeQuery(editor, range).insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run()
    },
  }),
  cmd({
    name: 'code',
    label: 'Code block',
    group: 'Insert',
    icon: 'code',
    aliases: ['codeblock', '```'],
    run: ({ editor }, range) => {
      // An empty line becomes the code block; after text, a new one starts
      // (taking any text after the caret with it).
      const line = lineRange(editor.state.doc, range)
      const empty = editor.state.doc.resolve(line.from).parent.content.size === line.to - line.from
      const chain = removeQuery(editor, range)
      if (!empty) chain.splitBlock()
      chain.setCodeBlock().run()
    },
  }),
  cmd({
    name: 'quote',
    label: 'Quote',
    group: 'Insert',
    icon: 'quote',
    aliases: ['blockquote'],
    run: ({ editor }, range) => {
      const inQuote = editor.isActive('blockquote')
      const chain = removeQuery(editor, range)
      if (!inQuote) chain.setBlockquote()
      chain.run()
    },
  }),
  cmd({
    name: 'divider',
    label: 'Divider',
    group: 'Insert',
    icon: 'divider',
    aliases: ['hr', 'line', 'rule'],
    run: ({ editor }, range) => {
      removeQuery(editor, range).setHorizontalRule().run()
    },
  }),
  cmd({
    name: 'link',
    label: 'Link',
    group: 'Insert',
    icon: 'link',
    aliases: ['url'],
    inline: true,
    needs: 'link',
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.onLinkRequest?.()
    },
  }),
  cmd({
    name: 'image',
    label: 'Image',
    group: 'Insert',
    icon: 'image',
    aliases: ['picture', 'photo'],
    inline: true,
    needs: 'image',
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.onImageRequest?.()
    },
  }),
  cmd({
    name: 'note',
    label: 'Link to note',
    group: 'Insert',
    icon: 'note',
    aliases: ['notelink', 'wikilink', 'linknote', 'backlink'],
    inline: true,
    run: ({ editor }, range) => {
      // "[[" opens the list of notes (notelinks.ts), as if typed.
      removeQuery(editor, range, false).insertContent('[[').run()
    },
  }),
  cmd({
    name: 'emoji',
    label: 'Emoji…',
    group: 'Insert',
    icon: 'emoji',
    aliases: ['emojis', 'smiley', 'emoticon'],
    inline: true,
    run: ({ editor, host }, range) => {
      // As if ":" had been typed: the emoji list opens there, then typing narrows it.
      host.openEmoji?.(range.from)
      removeQuery(editor, range, false)
        .command(({ tr }) => {
          tr.insertText(':')
          return true
        })
        .run()
    },
  }),
  cmd({
    name: 'sketch',
    label: 'Sketch',
    group: 'Insert',
    icon: 'sketch',
    aliases: ['drawing', 'draw', 'handwriting'],
    inline: true,
    needs: 'sketch',
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.onSketchRequest?.()
    },
  }),
  cmd({
    name: 'formula',
    label: 'Formula (LaTeX)',
    group: 'Insert',
    icon: 'formula',
    aliases: ['math', 'latex', 'equation', 'tex', '$$'],
    run: (ctx, range) => newBlock(ctx, range, (chain) => chain.setNode('mathBlock')),
  }),
  cmd({
    name: 'diagram',
    label: 'Diagram (Mermaid)',
    group: 'Insert',
    icon: 'diagram',
    aliases: ['mermaid', 'flowchart', 'chart', 'graph'],
    run: (ctx, range) =>
      newBlock(ctx, range, (chain) =>
        chain.setCodeBlock({ language: 'mermaid' }).command(({ tr }) => {
          tr.insertText(DIAGRAM_TEMPLATE)
          return true
        }),
      ),
  }),
  cmd({
    name: 'csv',
    label: 'CSV file as table',
    group: 'Insert',
    icon: 'table',
    aliases: ['spreadsheet', 'import'],
    needs: 'csv',
    run: ({ editor, host }, range) => {
      removeQuery(editor, range).run()
      host.onCsvRequest?.()
    },
  }),

  ...BOX_COMMANDS,

  // Table (only with the caret in a table)
  tableCmd('row', 'Add row below', 'rowBelow', 'rowBelow', ['addrow', 'rowbelow']),
  tableCmd('rowabove', 'Add row above', 'rowAbove', 'rowAbove', ['addrowabove']),
  tableCmd('column', 'Add column right', 'colRight', 'colRight', ['col', 'addcolumn', 'columnright']),
  tableCmd('columnleft', 'Add column left', 'colLeft', 'colLeft', ['colleft', 'addcolumnleft']),
  tableCmd('deleterow', 'Delete row', 'deleteRow', 'deleteRow', ['removerow']),
  tableCmd('deletecolumn', 'Delete column', 'deleteCol', 'deleteCol', ['deletecol', 'removecolumn']),
  tableCmd('deletetable', 'Delete table', 'deleteTable', 'deleteTable', ['removetable']),
  // Not offered in a table with merged rows, which can't be sorted.
  tableCmd('sortaz', 'Sort column A→Z', 'sortAsc', 'sortAsc', ['sort', 'sortasc', 'ascending'], sortableAt),
  tableCmd('sortza', 'Sort column Z→A', 'sortDesc', 'sortDesc', ['sortdesc', 'descending', 'reversesort'], sortableAt),

  // Date & time
  cmd({
    name: 'today',
    label: 'Today',
    group: 'Date & time',
    icon: 'today',
    inline: true,
    run: textCommand((o) => formatDate(new Date(), o.dateFormat)),
  }),
  cmd({
    name: 'date',
    label: 'Pick a date…',
    group: 'Date & time',
    icon: 'date',
    aliases: ['calendar'],
    inline: true,
    run: (ctx, range) => {
      removeQuery(ctx.editor, range, false).run()
      ctx.openDatePicker()
    },
  }),
  cmd({
    name: 'time',
    label: 'Current time',
    group: 'Date & time',
    icon: 'time',
    aliases: ['clock'],
    inline: true,
    run: textCommand((o) => formatDate(new Date(), o.timeFormat)),
  }),
  cmd({
    name: 'datetime',
    label: 'Date and time',
    group: 'Date & time',
    icon: 'datetime',
    aliases: ['now'],
    inline: true,
    run: textCommand((o) => formatDateTime(new Date(), o.dateFormat, o.timeFormat)),
  }),
  cmd({
    name: 'tomorrow',
    label: 'Tomorrow',
    group: 'Date & time',
    icon: 'tomorrow',
    inline: true,
    run: textCommand((o) => formatDate(dayOffset(1), o.dateFormat)),
  }),
  cmd({
    name: 'yesterday',
    label: 'Yesterday',
    group: 'Date & time',
    icon: 'yesterday',
    inline: true,
    run: textCommand((o) => formatDate(dayOffset(-1), o.dateFormat)),
  }),
  cmd({
    name: 'remind',
    label: 'Reminder…',
    group: 'Date & time',
    icon: 'alarm',
    aliases: ['reminder', 'alarm'],
    inline: true,
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.openWhen?.('reminder')
    },
  }),
  cmd({
    name: 'countdown',
    label: 'Countdown…',
    group: 'Date & time',
    icon: 'hourglass',
    inline: true,
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.openWhen?.('countdown')
    },
  }),
  cmd({
    name: 'since',
    label: 'Days Since…',
    group: 'Date & time',
    icon: 'stopwatch',
    aliases: ['dayssince', 'streak'],
    inline: true,
    run: ({ editor, host }, range) => {
      removeQuery(editor, range, false).run()
      host.openWhen?.('since')
    },
  }),
]

/** A short label for a snippet without a description: its first line, Markdown markers removed. */
function snippetPreview(text: string): string {
  const line = text.split('\n').find((l) => l.trim()) ?? ''
  return line
    .replace(/^\s*(?:#{1,6}\s+|>\s*|[-*+]\s+(?:\[[ xX]\]\s+)?|\d+[.)]\s+)/, '')
    .replace(/[*_`~]/g, '')
    .replace(/\{(?:cursor|date|time|datetime)\}/g, '')
    .trim()
}

function snippetCommands(snippets: readonly Snippet[]): SlashCommand[] {
  const seen = new Set<string>()
  const result: SlashCommand[] = []
  for (const snippet of snippets) {
    const name = String(snippet.trigger ?? '').trim().replace(/^\/+/, '')
    if (!name || /\s/.test(name) || seen.has(name.toLowerCase())) continue
    seen.add(name.toLowerCase())
    const text = String(snippet.text ?? '')
    result.push(
      cmd({
        name,
        label: snippet.description?.trim() || snippetPreview(text) || name,
        group: 'Snippets',
        icon: 'snippet',
        snippet: text,
        run: ({ editor, options }, range) => insertSnippet(editor, range, text, options),
      }),
    )
  }
  return result
}

/** Built-ins (minus unavailable ones) followed by snippets; a snippet replaces a built-in with its name. */
function allCommands(snippets: readonly Snippet[], available: { link: boolean; image: boolean; csv: boolean; sketch: boolean }): SlashCommand[] {
  const user = snippetCommands(snippets)
  const taken = new Set(user.map((c) => c.name.toLowerCase()))
  const builtIns = BUILT_INS.filter((c) => !taken.has(c.name) && (!c.needs || available[c.needs])).map((c) =>
    c.aliases.some((a) => taken.has(a)) ? { ...c, aliases: c.aliases.filter((a) => !taken.has(a)) } : c,
  )
  return [...builtIns, ...user]
}

/** The commands, for the app's shortcuts panel. Link, Image, CSV and Sketch are included unless switched off. */
export function slashCommandList(
  options: Partial<Pick<SlashOptions, 'snippets'>> & { link?: boolean; image?: boolean; csv?: boolean; sketch?: boolean } = {},
): SlashCommandInfo[] {
  const available = { link: options.link ?? true, image: options.image ?? true, csv: options.csv ?? true, sketch: options.sketch ?? true }
  return allCommands(options.snippets ?? [], available).map(({ name, label, hint, group }) => ({ name, label, hint, group }))
}

/**
 * Filters and orders commands for a query: exact name/alias matches, then
 * name/alias prefixes, then label words, then substrings; ties keep the menu
 * order. A query starting with a space matches nothing ("a / b" is text).
 */
export function filterCommands<T extends { name: string; label: string; aliases: string[] }>(commands: T[], query: string): T[] {
  if (!query) return commands
  if (/^\s/.test(query)) return []
  const q = query.toLowerCase().replace(/\s+/g, ' ')
  const ranked: { command: T; rank: number; index: number }[] = []
  commands.forEach((command, index) => {
    const keys = [command.name, ...command.aliases].map((k) => k.toLowerCase())
    const label = command.label.toLowerCase()
    let rank = -1
    if (keys.includes(q)) rank = 0
    else if (keys.some((k) => k.startsWith(q))) rank = 1
    else if (label.startsWith(q) || label.split(/\s+/).some((w) => w.startsWith(q))) rank = 2
    else if (keys.some((k) => k.includes(q)) || label.includes(q)) rank = 3
    if (rank >= 0) ranked.push({ command, rank, index })
  })
  return ranked.sort((a, b) => a.rank - b.rank || a.index - b.index).map((r) => r.command)
}

// --------------------------------------------------------------- snippets

/** Marks where {cursor} was while the snippet is inserted (removed afterwards). */
export const CURSOR = ''

/** Copies a fragment with every text node's text passed through `f`. */
export function mapText(fragment: Fragment, f: (text: string) => string): Fragment {
  const nodes: PMNode[] = []
  fragment.forEach((node) => {
    if (node.isText) {
      const text = f(node.text ?? '')
      if (text) nodes.push(node.type.schema.text(text, node.marks))
    } else {
      nodes.push(node.copy(mapText(node.content, f)))
    }
  })
  return Fragment.from(nodes)
}

/**
 * Fills the placeholders {date}, {time} and {datetime} (in the user's
 * formats) and any `extra` ones (templates: {title}). The first {cursor}
 * becomes the CURSOR mark, later ones disappear. One pass, so a value is
 * never filled in again (a title may contain "{date}").
 */
export function placeholderFiller(
  now: Date,
  options: Pick<SlashOptions, 'dateFormat' | 'timeFormat'>,
  extra: Record<string, string> = {},
): { fill: (text: string) => string; cursorPlaced: () => boolean } {
  let cursorPlaced = false
  const names = ['datetime', 'date', 'time', 'cursor', ...Object.keys(extra)].join('|')
  const re = new RegExp(`\\{(${names})\\}`, 'g')
  const value = (name: string): string => {
    switch (name) {
      case 'datetime':
        return formatDateTime(now, options.dateFormat, options.timeFormat)
      case 'date':
        return formatDate(now, options.dateFormat)
      case 'time':
        return formatDate(now, options.timeFormat)
      case 'cursor':
        return cursorPlaced ? '' : ((cursorPlaced = true), CURSOR)
      default:
        return extra[name] ?? ''
    }
  }
  return { fill: (text) => text.replace(re, (_m, name: string) => value(name)), cursorPlaced: () => cursorPlaced }
}

const isSingleParagraph =(content: Fragment) => content.childCount === 1 && content.firstChild!.type.name === 'paragraph'

const inlineSnippetCache = new Map<string, boolean>()

/** One paragraph of Markdown: inserted into the current line (usable in table cells). */
function isInlineSnippet(text: string, schema: Schema): boolean {
  let inline = inlineSnippetCache.get(text)
  if (inline === undefined) {
    inline = isSingleParagraph(parseMarkdown(text, schema).content)
    if (inlineSnippetCache.size > 200) inlineSnippetCache.clear()
    inlineSnippetCache.set(text, inline)
  }
  return inline
}

/**
 * Replaces `range` with the snippet's Markdown. One paragraph goes into the
 * current line; anything else is inserted as blocks (on a line with text
 * before the caret, starting on a new line). Placeholders are filled in after
 * parsing, so a date can never turn into Markdown syntax.
 */
export function insertSnippet(editor: Editor, range: Range, text: string, options: SlashOptions) {
  const { fill, cursorPlaced } = placeholderFiller(new Date(), options)
  const parsed = parseMarkdown(text.replaceAll(CURSOR, ''), editor.schema)
  const content = mapText(parsed.content, fill)
  const inline = isSingleParagraph(content)
  if (!inline) range = lineRange(editor.state.doc, range)

  editor
    .chain()
    .focus()
    .command(({ tr }) => {
      tr.delete(range.from, range.to)
      const $pos = tr.doc.resolve(range.from)
      const newLine = [{ type: editor.schema.nodes.paragraph }]
      if (
        !inline &&
        content.firstChild?.type.name !== 'paragraph' &&
        $pos.parentOffset > 0 &&
        canSplit(tr.doc, range.from, 1, newLine)
      ) {
        tr.split(range.from, 1, newLine)
      }
      tr.replaceSelection(inline ? new Slice(content.firstChild!.content, 0, 0) : Slice.maxOpen(content))
      if (cursorPlaced()) moveToCursorMark(tr, tr.mapping.map(range.from, -1), tr.selection.to)
      tr.scrollIntoView()
      return true
    })
    .run()
}

function moveToCursorMark(tr: Transaction, from: number, to: number) {
  let found = -1
  tr.doc.nodesBetween(Math.max(0, from - 1), Math.min(tr.doc.content.size, to + 1), (node, pos) => {
    if (found !== -1) return false
    if (node.isText) {
      const i = node.text!.indexOf(CURSOR)
      if (i !== -1) found = pos + i
    }
    return true
  })
  if (found === -1) return
  tr.delete(found, found + 1)
  tr.setSelection(TextSelection.create(tr.doc, found))
}

// -------------------------------------------------------------- the plugin

export const slashKey = new PluginKey('notterSlash')
const datePickerKey = new PluginKey('notterDatePicker')

/** null outside a table cell; `inHeader`: the cell is in the table's first row. */
const tableCellAt = (doc: PMNode, pos: number): { inHeader: boolean } | null => {
  const $pos = doc.resolve(pos)
  for (let d = $pos.depth; d > 1; d--) {
    const role = $pos.node(d).type.spec.tableRole
    if (role === 'cell' || role === 'header_cell') return { inHeader: $pos.index(d - 2) === 0 }
  }
  return null
}

/** Where a "/" may open the menu: not in code, and after a space or at the start of a line. */
function slashAllowedAt(state: EditorState, range: Range): boolean {
  const $pos = state.doc.resolve(range.from)
  if ($pos.parent.type.spec.code) return false
  const code = state.schema.marks.code
  if (code && state.doc.rangeHasMark(range.from, Math.min(range.from + 1, range.to), code)) return false
  if ($pos.parentOffset === 0) return true
  const before = $pos.parent.textBetween($pos.parentOffset - 1, $pos.parentOffset, '\n', '\n')
  return /^\s$/.test(before)
}

/** The menu opens on typing, not on moving the caret next to an old "/word", pasting or undoing. */
const isTyping = (tr: Transaction) =>
  tr.docChanged && !tr.getMeta('paste') && !tr.getMeta('uiEvent') && !isHistoryTransaction(tr)

class SlashController {
  private menu: SlashMenu | null = null
  private props: SuggestionProps<SlashCommand, SlashCommand> | null = null
  private items: SlashCommand[] = []
  private shownKey = ''
  private wasActive = false
  private picker: DatePicker | null = null
  private pickerAt: { pos: number; doc: PMNode; selection: Selection } | null = null

  constructor(
    private editor: Editor,
    private host: SlashHost,
  ) {}

  plugins(): Plugin[] {
    return [this.pickerPlugin(), this.suggestionPlugin()]
  }

  /** Closes the menu and the date picker (e.g. when the editor becomes read-only). */
  close() {
    this.closePicker()
    const view = this.editor.view
    if (slashKey.getState(view.state)?.active) exitSuggestion(view, slashKey)
  }

  /** Commands available at `pos` that match `query`. */
  private available(query: string, doc: PMNode, pos: number): SlashCommand[] {
    const commands = allCommands(this.host.options().snippets, {
      link: !!this.host.onLinkRequest,
      image: !!this.host.onImageRequest,
      csv: !!this.host.onCsvRequest,
      sketch: !!this.host.onSketchRequest,
    })
    const cell = tableCellAt(doc, pos)
    const usable = cell
      ? commands.filter(
          (c) =>
            (c.inline || (c.snippet !== undefined && isInlineSnippet(c.snippet, this.editor.schema))) &&
            // Markdown tables start with their one header row: nothing goes above it.
            !(c.name === 'rowabove' && cell.inHeader),
        )
      : commands.filter((c) => !c.tableOnly)
    return filterCommands(
      usable.filter((c) => !c.when || c.when(doc, pos)),
      query,
    )
  }

  private suggestionPlugin(): Plugin {
    return Suggestion<SlashCommand, SlashCommand>({
      editor: this.editor,
      pluginKey: slashKey,
      char: '/',
      allowSpaces: true, // "/bulleted list"; closes when nothing matches
      allowedPrefixes: null, // checked in allow(), against the whole line
      decorationClass: 'slash-query',
      allow: ({ state, range, isActive }) => {
        this.wasActive = !!isActive // for shouldShow, called next
        return !(state.selection instanceof MultiSelection) && slashAllowedAt(state, range)
      },
      shouldShow: ({ query, range, transaction }) =>
        (this.wasActive || isTyping(transaction)) && this.available(query, transaction.doc, range.from).length > 0,
      command: ({ range, props }) => this.run(props, range),
      render: () => ({
        onStart: (props) => this.showMenu(props),
        onUpdate: (props) => this.showMenu(props),
        onExit: () => this.hideMenu(),
        onKeyDown: ({ event }) => this.menuKey(event),
      }),
    })
  }

  private showMenu(props: SuggestionProps<SlashCommand, SlashCommand>) {
    this.props = props
    const view = this.editor.view
    this.items = this.available(props.query, view.state.doc, props.range.from)
    if (!this.menu) {
      this.menu = new SlashMenu((index) => this.pick(index))
      document.body.appendChild(this.menu.el)
      this.listen(true)
    }
    // Re-render only when the list changes (onUpdate also fires after the
    // plugin's async item fetch, with the same query).
    const key = `${props.query}\n${this.items.map((c) => c.name).join('\n')}`
    if (key !== this.shownKey) {
      this.shownKey = key
      this.menu.render(this.items, props.query === '')
    }
    placePopup(this.menu.el, view, props.range.from, true)
  }

  private hideMenu() {
    this.menu?.destroy()
    this.menu = null
    this.props = null
    this.items = []
    this.shownKey = ''
    if (!this.picker) this.listen(false)
  }

  private menuKey(event: KeyboardEvent): boolean {
    if (!this.menu || !this.items.length) return false
    if (event.key === 'Escape') {
      event.stopPropagation() // the plugin closes the menu; nothing else should react
      return true
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return false
    switch (event.key) {
      case 'ArrowDown':
        this.menu.move(1)
        return true
      case 'ArrowUp':
        this.menu.move(-1)
        return true
      case 'Enter':
      case 'Tab':
        if (event.shiftKey) return false
        this.pick(this.menu.active)
        return true
      default:
        return false
    }
  }

  private pick(index: number) {
    const item = this.items[index]
    if (item && this.props) this.props.command(item)
  }

  /**
   * Runs a command by name at the caret, as if it had been typed there (the
   * app's command list). False when it isn't available here (e.g. a heading
   * inside a table cell).
   */
  runByName(name: string): boolean {
    const view = this.editor.view
    if (view.isDestroyed || !this.editor.isEditable) return false
    this.close()
    const at = view.state.selection.from
    const item = this.available('', view.state.doc, at).find((c) => c.name === name)
    if (!item) return false
    // Focus now: TipTap's focus() on an unfocused editor happens a frame later
    // and would take the caret back from a dialog the command opens (/link).
    view.focus()
    this.run(item, { from: at, to: at })
    return true
  }

  private run(item: SlashCommand, range: Range) {
    const ctx: RunContext = {
      editor: this.editor,
      options: this.host.options(),
      host: this.host,
      openDatePicker: () => this.openPicker(),
    }
    item.run(ctx, range)
    const view = this.editor.view
    if (!view.isDestroyed && slashKey.getState(view.state)?.active) exitSuggestion(view, slashKey)
  }

  // ------------------------------------------------------------ date picker

  private pickerPlugin(): Plugin {
    return new Plugin({
      key: datePickerKey,
      props: {
        handleKeyDown: (_view, event) => (this.picker ? this.picker.onKeyDown(event) : false),
        handleDOMEvents: {
          blur: () => {
            this.close()
            return false
          },
        },
      },
      view: () => ({
        // Any edit or caret move elsewhere closes the picker.
        update: (view: EditorView) => {
          const at = this.pickerAt
          if (at && (view.state.doc !== at.doc || !view.state.selection.eq(at.selection))) this.closePicker()
        },
        destroy: () => {
          this.closePicker()
          this.hideMenu()
        },
      }),
    })
  }

  private openPicker() {
    this.closePicker()
    const view = this.editor.view
    const { weekStartsOn } = this.host.options()
    this.picker = new DatePicker({
      weekStartsOn: weekStartsOn === 0 ? 0 : 1,
      onPick: (date) => this.insertPickedDate(date),
      onCancel: () => this.closePicker(),
    })
    const { selection, doc } = view.state
    this.pickerAt = { pos: selection.from, doc, selection }
    document.body.appendChild(this.picker.el)
    this.listen(true)
    placePopup(this.picker.el, view, selection.from, false)
  }

  private closePicker() {
    if (!this.picker) return
    this.picker.destroy()
    this.picker = null
    this.pickerAt = null
    if (!this.menu) this.listen(false)
  }

  private insertPickedDate(date: Date) {
    const text = formatDate(date, this.host.options().dateFormat)
    this.closePicker()
    this.editor
      .chain()
      .focus()
      .command(({ tr }) => {
        tr.insertText(text)
        return true
      })
      .run()
  }

  // ---------------------------------------------------------------- layout

  private listening = false

  /** Keeps the popups next to the caret while the page scrolls or resizes. */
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
    if (view.isDestroyed) return
    if (this.menu && this.props) placePopup(this.menu.el, view, this.props.range.from, true)
    if (this.picker && this.pickerAt) placePopup(this.picker.el, view, this.pickerAt.pos, false)
  }
}

/** The slash-command extension, plus ways to close its popups and run a command by name. */
export function createSlash(host: SlashHost): { extension: Extension; close: () => void; run: (name: string) => boolean } {
  let controller: SlashController | null = null
  const extension = Extension.create({
    name: 'notterSlash',
    // Before the other keymaps, so the open menu gets Enter, Tab and arrows.
    priority: 1100,
    addProseMirrorPlugins() {
      controller = new SlashController(this.editor, host)
      return controller.plugins()
    },
  })
  return { extension, close: () => controller?.close(), run: (name) => controller?.runByName(name) ?? false }
}
