// Everything the app can do, for the Ctrl/Cmd+/ command list: each command has
// a name, its keyboard shortcut (if any) and what it does.

import { api, call } from './api'
import { shortcutKeys } from './capture'
import { formatDate, slashCommandList } from './editor'
import { copyAsMarkdown, copyNote, exportNote, printNote, canPrint } from './share'
import { store } from './store.svelte'
import { backUpAllNotes } from './backup'
import { templateMenuCentered } from './templateMenus'
import { openNoteWindow } from './windows'
import { sortTable } from './tableMenu'
import { runChecklistAction } from './checklistMenu'
import { checkForUpdates } from './updates.svelte'

export interface Command {
  id: string
  label: string
  group: string
  /** e.g. "Mod+Shift+F" (Mod = Ctrl, or ⌘ on a Mac). */
  keys?: string
  /** Extra words to match when searching. */
  keywords?: string
  run?: () => void
}

const isMac = () => store.info?.platform === 'macos'
/** Computers open notes in their own windows; phones show one screen at a time. */
const canOpenWindows = () => !!store.info && store.info.platform !== 'android' && store.info.platform !== 'ios'
const isPhone = () => store.info?.platform === 'android' || store.info?.platform === 'ios'
/** Phones (••• → All Commands): no keyboard-only rows, nothing about panels a phone doesn't have. */
const NOT_ON_PHONES = new Set(['select-all', 'line-break', 'math', 'palette', 'sidebar', 'list', 'outline'])

/** "Mod+Shift+F" -> "Ctrl+Shift+F" or "⌘⇧F". */
export function keyLabel(keys: string, mac = isMac()): string {
  const parts = keys.split('+')
  if (!mac) return parts.map((p) => (p === 'Mod' ? 'Ctrl' : p)).join('+')
  const sym: Record<string, string> = { Mod: '⌘', Shift: '⇧', Alt: '⌥', Ctrl: '⌃', Enter: '↩', Delete: '⌫' }
  return parts.map((p) => sym[p] ?? p).join('')
}

function editor(fn: (ed: NonNullable<typeof store.activeEditor>) => void): (() => void) | undefined {
  const ed = store.activeEditor
  const note = store.selected
  if (!ed || !note || note.deleted != null) return undefined
  return () => fn(ed)
}

function onNote(fn: (id: string) => void): (() => void) | undefined {
  const id = store.selectedId
  return id ? () => fn(id) : undefined
}

export function buildCommands(): Command[] {
  const s = store.settings
  const note = store.selected
  const mac = isMac()
  const live = note && note.deleted == null
  const cmds: Command[] = [
    // Notes
    { id: 'new-note', group: 'Notes', label: 'New Note', keys: 'Mod+N', run: () => void store.newNote() },
    ...(store.info?.canChooseFolder
      ? [{ id: 'quick-note', group: 'Notes', label: 'New Quick Note', keys: s?.captureEnabled ? shortcutKeys(s.captureShortcut, mac) : undefined, keywords: 'capture jot window shortcut anywhere', run: () => void api.captureOpen().catch((e) => store.showError(e)) }]
      : []),
    { id: 'today-note', group: 'Notes', label: "Today's Note", keys: 'Mod+D', keywords: 'daily journal diary date', run: () => void store.openDailyNote() },
    { id: 'from-template', group: 'Notes', label: 'New Note from Template…', keywords: 'templates', run: () => templateMenuCentered() },
    { id: 'new-folder', group: 'Notes', label: 'New Folder', keys: 'Mod+Shift+N', run: () => void store.newFolder(store.view.kind === 'folder' ? store.view.path : '') },
    { id: 'search', group: 'Notes', label: 'Search All Notes', keys: 'Mod+Shift+F', run: () => void store.searchAllNotes() },
    {
      id: 'switch',
      group: 'Notes',
      label: 'Go to Note…',
      keys: 'Mod+K',
      keywords: 'quick switcher open jump find title',
      run: () => {
        store.paletteNotes = true
        store.paletteOpen = true
      },
    },
    { id: 'find', group: 'Notes', label: 'Find in Note', keys: 'Mod+F', run: onNote(() => { store.findOpen = true; store.replaceOpen = false }) },
    { id: 'replace', group: 'Notes', label: 'Find and Replace', keys: mac ? 'Mod+Alt+F' : 'Mod+H', keywords: 'replace all change substitute rename text word', run: editor(() => { store.findOpen = true; store.replaceOpen = true }) },
    ...(live
      ? [
          { id: 'pin', group: 'Notes', label: note.pinned ? 'Unpin Note' : 'Pin Note', run: onNote((id) => void store.togglePin(id)) },
          { id: 'history', group: 'Notes', label: 'Version History…', keywords: 'versions undo restore older backup', run: onNote((id) => (store.history = { kind: 'note', id })) },
          { id: 'word-count', group: 'Notes', label: 'Word Count', keywords: 'words characters statistics reading time length', run: editor(() => store.showWordCount()) },
          { id: 'duplicate', group: 'Notes', label: 'Duplicate Note', keywords: 'copy', run: onNote((id) => void store.duplicateNote(id)) },
          ...(canOpenWindows()
            ? [
                ...(store.solo ? [] : [{ id: 'new-window', group: 'Notes', label: 'Open Note in New Window', keywords: 'window separate detach', run: onNote((id) => void openNoteWindow(id, note.title, false).catch((e) => store.showError(e))) }]),
                { id: 'side-by-side', group: 'Notes', label: 'Open Note Side by Side', keywords: 'window split two notes compare', run: onNote((id) => void openNoteWindow(id, note.title, true).catch((e) => store.showError(e))) },
              ]
            : []),
          { id: 'move', group: 'Notes', label: 'Move Note to…', keywords: 'folder', run: onNote((id) => (store.moveTarget = id)) },
          store.isArchived(note)
            ? { id: 'archive', group: 'Notes', label: 'Move Note Out of Archive', keywords: 'unarchive restore', run: onNote((id) => void store.unarchiveNote(id)) }
            : { id: 'archive', group: 'Notes', label: 'Archive Note', keywords: 'hide store away', run: onNote((id) => void store.archiveNote(id)) },
          { id: 'copy-text', group: 'Notes', label: 'Copy Note as Text', keywords: 'share clipboard', run: onNote((id) => void copyNote(id, 'text')) },
          { id: 'copy-md', group: 'Notes', label: 'Copy Note as Markdown', keywords: 'share clipboard raw source', run: onNote((id) => void copyNote(id, 'markdown')) },
          { id: 'copy-selection-md', group: 'Notes', label: 'Copy Selection as Markdown (or the whole note)', keys: 'Mod+Shift+C', keywords: 'share clipboard raw source selected text', run: onNote((id) => void copyAsMarkdown(id)) },
          { id: 'export-md', group: 'Notes', label: 'Save Note as Markdown File…', keywords: 'share export', run: onNote((id) => void exportNote(id, 'md')) },
          { id: 'export-html', group: 'Notes', label: 'Save Note as Web Page…', keywords: 'share export html', run: onNote((id) => void exportNote(id, 'html')) },
          ...(canPrint() ? [{ id: 'print', group: 'Notes', label: 'Print or Save as PDF…', keywords: 'share export', keys: undefined, run: onNote((id) => void printNote(id)) }] : []),
          note.locked
            ? { id: 'unlock-note', group: 'Notes', label: 'Remove Lock from Note', keywords: 'password', run: onNote((id) => void store.removeLock(id)) }
            : { id: 'lock-note', group: 'Notes', label: 'Lock Note', keywords: 'password private secure', run: onNote((id) => void store.lockNote(id)) },
          { id: 'delete', group: 'Notes', label: 'Delete Note', keys: mac ? 'Mod+Delete' : 'Delete', keywords: 'trash remove', run: onNote((id) => void store.deleteNote(id)) },
        ]
      : []),
    ...(store.lockStatus?.unlocked
      ? [{ id: 'lock-now', group: 'Notes', label: 'Lock Now (close all locked notes)', keywords: 'password', run: () => void store.lockNow() }]
      : []),
    // Go
    { id: 'back', group: 'Go', label: 'Back', keys: mac ? 'Mod+[' : 'Alt+←', keywords: 'previous history mouse', run: () => void store.goBack() },
    { id: 'forward', group: 'Go', label: 'Forward', keys: mac ? 'Mod+]' : 'Alt+→', keywords: 'next history mouse', run: () => void store.goForward() },
    { id: 'all', group: 'Go', label: 'Go to All Notes', run: () => void store.selectView({ kind: 'all' }) },
    { id: 'recover', group: 'Go', label: 'Recover Notes Deleted Permanently…', keywords: 'undelete history restore', run: () => (store.history = { kind: 'deleted' }) },
    { id: 'trash', group: 'Go', label: 'Go to Recently Deleted', keywords: 'trash bin', run: () => void store.selectView({ kind: 'trash' }) },
    { id: 'settings', group: 'Go', label: 'Settings', keys: 'Mod+,', keywords: 'preferences options', run: () => store.openSettings() },
    // View
    { id: 'outline', group: 'View', label: s?.outlineVisible ? 'Hide Outline' : 'Show Outline', keys: 'Mod+Shift+O', keywords: 'headings index contents toc', run: () => void store.updateSettings({ outlineVisible: !s?.outlineVisible }) },
    {
      id: 'focus',
      group: 'View',
      label: store.focus ? 'Leave Focus Mode' : 'Focus Mode',
      keys: 'F11',
      keywords: 'distraction free zen full screen writing',
      run: note ? () => (store.focus = !store.focus) : undefined,
    },
    { id: 'sidebar', group: 'View', label: s?.sidebarCollapsed ? 'Show Folders' : 'Hide Folders', keywords: 'sidebar', run: () => void store.updateSettings({ sidebarCollapsed: !s?.sidebarCollapsed }) },
    { id: 'list', group: 'View', label: s?.listCollapsed ? 'Show Note List' : 'Hide Note List', run: () => void store.updateSettings({ listCollapsed: !s?.listCollapsed }) },
    { id: 'sort-updated', group: 'View', label: 'Sort by Date Edited', keywords: 'modified order', run: () => void store.updateSettings({ sortBy: 'updated' }) },
    { id: 'sort-created', group: 'View', label: 'Sort by Date Created', keywords: 'order', run: () => void store.updateSettings({ sortBy: 'created' }) },
    { id: 'sort-title', group: 'View', label: 'Sort by Title', keywords: 'name alphabetical order', run: () => void store.updateSettings({ sortBy: 'title' }) },
    { id: 'theme-light', group: 'View', label: 'Light Appearance', keywords: 'theme', run: () => void store.updateSettings({ theme: 'light' }) },
    { id: 'theme-dark', group: 'View', label: 'Dark Appearance', keywords: 'theme night', run: () => void store.updateSettings({ theme: 'dark' }) },
    { id: 'theme-system', group: 'View', label: 'Appearance Like the System', keywords: 'theme auto', run: () => void store.updateSettings({ theme: 'system' }) },
    // Editing (in a note)
    { id: 'undo', group: 'Editing', label: 'Undo', keys: 'Mod+Z', run: editor((ed) => ed.undo()) },
    { id: 'redo', group: 'Editing', label: 'Redo', keys: mac ? 'Mod+Shift+Z' : 'Mod+Y', run: editor((ed) => ed.redo()) },
    { id: 'select-all', group: 'Editing', label: 'Select Paragraph, Note, Everything', keys: 'Mod+A', keywords: 'select all' },
    { id: 'slash', group: 'Editing', label: 'Insert Anything (type / in a note)', keys: '/', keywords: 'slash commands date time table code' },
    { id: 'emoji-colon', group: 'Editing', label: 'Insert an Emoji (type : and a name, like :pin)', keys: ':', keywords: 'emoji smiley picker' },
    { id: 'math', group: 'Editing', label: 'Keep a Math Result', keys: 'Tab', keywords: 'calculate =' },
    { id: 'today', group: 'Editing', label: "Insert Today's Date", keywords: 'date', run: editor((ed) => ed.insertText(formatToday('date'))) },
    { id: 'now', group: 'Editing', label: 'Insert Current Time', keywords: 'time clock', run: editor((ed) => ed.insertText(formatToday('time'))) },
    { id: 'line-break', group: 'Editing', label: 'Line Break in the Same Paragraph', keys: 'Shift+Enter' },
    { id: 'checked-to-bottom', group: 'Editing', label: 'Move Checked Items to Bottom', keywords: 'checklist todo tidy sort done ticked', run: editor((ed) => runChecklistAction(ed, 'moveCheckedToBottom')) },
    { id: 'uncheck-all', group: 'Editing', label: 'Uncheck All', keywords: 'checklist todo reset untick clear boxes', run: editor((ed) => runChecklistAction(ed, 'uncheckAll')) },
    { id: 'check-all', group: 'Editing', label: 'Check All', keywords: 'checklist todo tick done complete boxes', run: editor((ed) => runChecklistAction(ed, 'checkAll')) },
    { id: 'delete-checked', group: 'Editing', label: 'Delete Checked Items', keywords: 'checklist todo remove done completed ticked', run: editor((ed) => runChecklistAction(ed, 'deleteChecked')) },
    { id: 'sort-table-az', group: 'Editing', label: 'Sort Table Column A→Z', keywords: 'table rows order ascending alphabetical', run: editor((ed) => sortTable(ed, 'sortAsc')) },
    { id: 'sort-table-za', group: 'Editing', label: 'Sort Table Column Z→A', keywords: 'table rows order descending reverse alphabetical', run: editor((ed) => sortTable(ed, 'sortDesc')) },
    { id: 'move-up', group: 'Editing', label: 'Move Line Up', keys: 'Alt+↑', keywords: 'move paragraph block list item row heading section reorder', run: editor((ed) => ed.moveLines('up')) },
    { id: 'move-down', group: 'Editing', label: 'Move Line Down', keys: 'Alt+↓', keywords: 'move paragraph block list item row heading section reorder', run: editor((ed) => ed.moveLines('down')) },
    // Several cursors: computers only (it needs a keyboard).
    ...(canOpenWindows()
      ? [
          { id: 'cursor-above', group: 'Editing', label: 'Add Cursor Above', keys: 'Mod+Alt+↑', keywords: 'multiple cursors multi cursor caret column edit several lines', run: editor((ed) => ed.addCursor('up')) },
          { id: 'cursor-below', group: 'Editing', label: 'Add Cursor Below', keys: 'Mod+Alt+↓', keywords: 'multiple cursors multi cursor caret column edit several lines', run: editor((ed) => ed.addCursor('down')) },
          { id: 'select-next', group: 'Editing', label: 'Select Next Match', keys: 'Mod+Shift+D', keywords: 'multiple cursors multi select occurrence same word rename add selection', run: editor((ed) => ed.selectNextMatch()) },
          { id: 'select-all-matches', group: 'Editing', label: 'Select All Matches', keywords: 'multiple cursors multi select every occurrence same word rename change all', run: editor((ed) => ed.selectAllMatches()) },
        ]
      : []),
    // Formatting
    { id: 'bold', group: 'Formatting', label: 'Bold', keys: 'Mod+B', run: editor((ed) => ed.toggleMark('bold')) },
    { id: 'italic', group: 'Formatting', label: 'Italic', keys: 'Mod+I', run: editor((ed) => ed.toggleMark('italic')) },
    { id: 'underline', group: 'Formatting', label: 'Underline', keys: 'Mod+U', run: editor((ed) => ed.toggleMark('underline')) },
    { id: 'strike', group: 'Formatting', label: 'Strikethrough', keys: 'Mod+Shift+S', run: editor((ed) => ed.toggleMark('strike')) },
    { id: 'highlight', group: 'Formatting', label: 'Highlight', keys: 'Mod+Shift+H', keywords: 'marker yellow', run: editor((ed) => ed.toggleHighlight()) },
    { id: 'checklist', group: 'Formatting', label: 'Checklist', keys: 'Mod+Shift+L', keywords: 'todo task', run: editor((ed) => ed.toggleList('checklist')) },
    { id: 'bullets', group: 'Formatting', label: 'Bulleted List', keys: 'Mod+Shift+8', run: editor((ed) => ed.toggleList('bulleted')) },
    { id: 'numbers', group: 'Formatting', label: 'Numbered List', keys: 'Mod+Shift+7', run: editor((ed) => ed.toggleList('numbered')) },
    { id: 'title', group: 'Formatting', label: 'Title', keys: 'Mod+Alt+1', keywords: 'heading h1', run: editor((ed) => ed.setBlock('title')) },
    { id: 'heading', group: 'Formatting', label: 'Heading', keys: 'Mod+Alt+2', keywords: 'h2', run: editor((ed) => ed.setBlock('heading')) },
    { id: 'subheading', group: 'Formatting', label: 'Subheading', keys: 'Mod+Alt+3', keywords: 'h3', run: editor((ed) => ed.setBlock('subheading')) },
    { id: 'body', group: 'Formatting', label: 'Body Text', keys: 'Mod+Alt+0', keywords: 'paragraph normal', run: editor((ed) => ed.setBlock('body')) },
    { id: 'mono', group: 'Formatting', label: 'Monospaced', keywords: 'code', run: editor((ed) => ed.setBlock('mono')) },
    { id: 'attach', group: 'Editing', label: 'Attach a File (PDF, document, …)', keywords: 'attachment upload pdf', run: editor(() => store.attachFile?.()) },
    { id: 'import-csv', group: 'Editing', label: 'Import CSV…', keywords: 'spreadsheet table excel comma', run: editor(() => store.importCsv?.()) },
    { id: 'table', group: 'Formatting', label: 'Insert Table', keywords: 'grid', run: editor((ed) => ed.insertTable(3, 3)) },
    // App
    { id: 'sync', group: 'App', label: 'Sync Now', keywords: 'cloud', run: s?.sync.provider !== 'none' ? () => void call('sync_now').catch((e) => store.showError(e)) : undefined },
    { id: 'backup', group: 'App', label: 'Back Up All Notes…', keywords: 'backup export zip archive save copy', run: () => void backUpAllNotes() },
    ...(store.info?.canChooseFolder
      ? [
          { id: 'show-folder', group: 'App', label: 'Show Notes Folder', keywords: 'explorer finder files', run: () => void api.showNotesFolder(store.selectedId ?? undefined).catch((e) => store.showError(e)) },
        ]
      : []),
    // Updates are installed from the main window (a note's own window can't).
    ...(!store.solo
      ? [{ id: 'updates', group: 'App', label: 'Check for Updates', keywords: 'new version upgrade download', run: () => void checkForUpdates().then((m) => store.notify(m)).catch((e) => store.showError(e)) }]
      : []),
    { id: 'palette', group: 'App', label: 'Show All Commands and Shortcuts', keys: 'Mod+/', keywords: 'help keyboard' },
    ...slashRows(),
  ]
  return isPhone() ? cmds.filter((c) => !NOT_ON_PHONES.has(c.id)) : cmds
}

/** Today's date or the current time in the user's chosen format. */
function formatToday(kind: 'date' | 'time'): string {
  const pattern = kind === 'date' ? (store.settings?.dateFormat ?? 'D MMM YYYY') : (store.settings?.timeFormat ?? 'HH:mm')
  return formatDate(new Date(), pattern)
}

/** What you can type after "/" in a note; chosen here, it runs at the caret of the open note. */
export function slashRows(): Command[] {
  return slashCommandList({ snippets: store.settings?.snippets ?? [] }).map((c) => ({
    id: `slash-${c.name}`,
    label: c.label,
    group: 'Type / in a Note',
    keys: c.hint,
    keywords: `slash ${c.group} ${c.name}`,
    run: editor((ed) => {
      if (!ed.runSlash(c.name)) store.notify(`“${c.label}” can't be used here.`)
    }),
  }))
}
