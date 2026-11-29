// Behaviour of the mounted editor (jsdom): commands, input rules, shortcuts,
// math ghost results, find/highlight, paste and links.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { Editor } from '@tiptap/core'
import { Slice } from '@tiptap/pm/model'
import { NodeSelection, TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { createEditor, type EditorOptions, type NotterEditor } from './index'

beforeAll(() => {
  // jsdom has no layout; ProseMirror only needs these not to throw.
  const rect = () => ({ x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON() {} })
  Range.prototype.getClientRects = () => [] as unknown as DOMRectList
  Range.prototype.getBoundingClientRect = rect as () => DOMRect
  Element.prototype.getClientRects = () => [] as unknown as DOMRectList
  document.elementFromPoint = () => null
})

let editors: NotterEditor[] = []
afterEach(() => {
  editors.forEach((e) => e.destroy())
  editors = []
  document.body.innerHTML = ''
  vi.useRealTimers()
})

function mount(markdown: string, extra: Partial<EditorOptions> = {}) {
  const element = document.createElement('div')
  document.body.appendChild(element)
  const onChange = vi.fn()
  const editor = createEditor({ element, markdown, resolveImage: (src) => `asset://notes/${src}`, onChange, ...extra })
  editors.push(editor)
  const tiptap = (element.querySelector('.ProseMirror') as HTMLElement & { editor: Editor }).editor
  const view = tiptap.view
  return { element, editor, onChange, tiptap, view }
}

/** Puts the cursor (or a selection) at text positions found by searching for `text`. */
function select(view: EditorView, text: string, { collapse = false, atEnd = false } = {}) {
  let found = -1
  view.state.doc.descendants((node, pos) => {
    if (found !== -1 || !node.isText) return
    const i = node.text!.indexOf(text)
    if (i !== -1) found = pos + i
  })
  if (found === -1) throw new Error(`"${text}" not found`)
  const from = atEnd ? found + text.length : found
  const to = collapse || atEnd ? from : found + text.length
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to)))
}

function typeText(view: EditorView, text: string) {
  for (const ch of text) {
    const { from, to } = view.state.selection
    const handled = view.someProp('handleTextInput', (f) => f(view, from, to, ch, () => view.state.tr.insertText(ch, from, to)))
    if (!handled) view.dispatch(view.state.tr.insertText(ch, from, to))
  }
}

function key(view: EditorView, init: KeyboardEventInit) {
  const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init })
  return view.someProp('handleKeyDown', (f) => f(view, event)) ?? false
}

const flush = async () => {
  for (let i = 0; i < 5; i++) await Promise.resolve()
}

describe('loading and saving', () => {
  it('gives back the Markdown it was opened with, without calling onChange', () => {
    const md = '# Groceries\n\n- [ ] Milk\n- [x] Eggs\n\n* bread\n\nrent = 1450\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n'
    const { editor, onChange } = mount(md)
    expect(editor.getMarkdown()).toBe(md)
    expect(onChange).not.toHaveBeenCalled()
  })

  it('setMarkdown replaces content without onChange or an undo step', () => {
    const { editor, onChange, view } = mount('first\n')
    typeText(view, 'x')
    expect(onChange).toHaveBeenCalledTimes(1)
    expect(editor.active().canUndo).toBe(true)
    editor.setMarkdown('second note\n')
    expect(editor.getMarkdown()).toBe('second note\n')
    expect(onChange).toHaveBeenCalledTimes(1)
    expect(editor.active().canUndo).toBe(false)
  })

  it('calls onChange on edits and reflects them in the Markdown', () => {
    const { editor, onChange, view } = mount('Hello\n')
    select(view, 'Hello', { atEnd: true })
    typeText(view, ' world')
    expect(onChange).toHaveBeenCalled()
    expect(editor.getMarkdown()).toBe('Hello world\n')
  })

  it('does not count clicking into a note ending with a list as an edit', () => {
    const { editor, onChange, view } = mount('* a\n')
    select(view, 'a', { collapse: true })
    expect(onChange).not.toHaveBeenCalled()
    expect(editor.active().canUndo).toBe(false)
    expect(editor.getMarkdown()).toBe('* a\n')
  })

  it('shows images through resolveImage but stores the original src', () => {
    const { element, editor } = mount('![cat](_attachments/cat.png)\n')
    expect(element.querySelector('img.note-image')!.getAttribute('src')).toBe('asset://notes/_attachments/cat.png')
    expect(editor.getMarkdown()).toBe('![cat](_attachments/cat.png)\n')
  })

  it('renders the DOM hooks the stylesheet relies on', () => {
    const { element } = mount('Title line\n\n- [x] done\n- [ ] open\n\n- dash\n\n* bullet\n')
    const root = element.querySelector('.notter-editor')!
    expect(root.firstElementChild!.textContent).toBe('Title line') // styled as the title
    expect(root.querySelector('ul[data-type="taskList"] > li[data-checked="true"] > label > input[type="checkbox"]')).not.toBeNull()
    expect(root.querySelector('li[data-checked="false"]')).not.toBeNull()
    expect(root.querySelector('ul[data-marker="-"]')!.textContent).toBe('dash')
    expect(root.querySelector('ul[data-marker="*"]')!.textContent).toBe('bullet')
  })

  it('shows a placeholder in an empty note', () => {
    const { element } = mount('', { placeholder: 'Title' })
    expect(element.querySelector('[data-placeholder="Title"]')).not.toBeNull()
  })
})

describe('formatting commands', () => {
  it('sets block types', () => {
    const { editor, view } = mount('line\n')
    select(view, 'line', { collapse: true })
    editor.setBlock('title')
    expect(editor.getMarkdown()).toBe('# line\n')
    expect(editor.active().block).toBe('title')
    editor.setBlock('heading')
    expect(editor.getMarkdown()).toBe('## line\n')
    editor.setBlock('subheading')
    expect(editor.getMarkdown()).toBe('### line\n')
    editor.setBlock('mono')
    expect(editor.getMarkdown()).toBe('```\nline\n```\n')
    expect(editor.active().block).toBe('mono')
    editor.setBlock('body')
    expect(editor.getMarkdown()).toBe('line\n')
  })

  it('turns several lines into one monospaced block and back into lines', () => {
    const { editor, view } = mount('one\n\ntwo\n\nthree\n')
    const end = view.state.doc.content.size - 1
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 1, end)))
    editor.setBlock('mono')
    expect(editor.getMarkdown()).toBe('```\none\ntwo\nthree\n```\n')
    editor.setBlock('body')
    expect(editor.getMarkdown()).toBe('one\n\ntwo\n\nthree\n')
  })

  it('toggles marks', () => {
    const { editor, view } = mount('make this bold\n')
    select(view, 'this')
    editor.toggleMark('bold')
    expect(editor.getMarkdown()).toBe('make **this** bold\n')
    expect(editor.active().bold).toBe(true)
    editor.toggleMark('italic')
    editor.toggleMark('underline')
    editor.toggleMark('strike')
    expect(editor.getMarkdown()).toBe('make ***~~<u>this</u>~~*** bold\n')
    expect(editor.active()).toMatchObject({ bold: true, italic: true, underline: true, strike: true })
  })

  it('toggles each list type and converts between them', () => {
    const { editor, view } = mount('item\n')
    select(view, 'item', { collapse: true })
    editor.toggleList('bulleted')
    expect(editor.getMarkdown()).toBe('* item\n')
    expect(editor.active().list).toBe('bulleted')
    editor.toggleList('dashed')
    expect(editor.getMarkdown()).toBe('- item\n')
    expect(editor.active().list).toBe('dashed')
    editor.toggleList('numbered')
    expect(editor.getMarkdown()).toBe('1. item\n')
    editor.toggleList('checklist')
    expect(editor.getMarkdown()).toBe('- [ ] item\n')
    expect(editor.active().list).toBe('checklist')
    editor.toggleList('bulleted')
    expect(editor.getMarkdown()).toBe('* item\n')
    editor.toggleList('bulleted')
    expect(editor.getMarkdown()).toBe('item\n')
    expect(editor.active().list).toBeNull()
  })

  it('does not merge a new bulleted list into a neighbouring dashed list', () => {
    const { editor, view } = mount('- dash\n\nnext\n')
    select(view, 'next', { collapse: true })
    editor.toggleList('bulleted')
    expect(editor.getMarkdown()).toBe('- dash\n\n* next\n')
  })

  it('joins lists that the file would read back as one', () => {
    const { editor, view } = mount('- a\n\n&nbsp;\n\n- b\n')
    // delete the empty line between the two lists
    let pos = -1
    view.state.doc.forEach((node, offset) => {
      if (node.type.name === 'paragraph' && node.childCount === 0 && pos === -1) pos = offset
    })
    view.dispatch(view.state.tr.delete(pos, pos + 2))
    expect(editor.getMarkdown()).toBe('- a\n- b\n')
  })

  it('inserts tables, links and images', () => {
    const { editor, view } = mount('text\n')
    select(view, 'text', { atEnd: true })
    editor.insertTable(2, 2)
    expect(editor.getMarkdown()).toBe('text\n\n|  |  |\n| --- | --- |\n|  |  |\n')

    const linked = mount('see docs\n')
    select(linked.view, 'docs')
    linked.editor.setLink('https://example.com/docs')
    expect(linked.editor.getMarkdown()).toBe('see [docs](https://example.com/docs)\n')
    expect(linked.editor.active().link).toBe(true)
    select(linked.view, 'docs', { collapse: true })
    linked.editor.setLink(null)
    expect(linked.editor.getMarkdown()).toBe('see docs\n')

    const img = mount('pic: \n')
    select(img.view, 'pic:', { atEnd: true })
    img.editor.insertImage('_attachments/p.png')
    expect(img.editor.getMarkdown()).toBe('pic:![](_attachments/p.png)\n')
  })

  it('inserts plain-text data (an imported CSV) as a table that survives saving', () => {
    const data = [
      ['Name', 'Notes', 'Price'],
      ['A | B', 'line one\nline two', '1,5'],
      ['  *not bold*  ', '# not a heading', ''],
      ['<b>x</b> & &amp;', 'C:\\path\\x', '[[Link]] #tag'],
      ['short row'],
    ]
    const { editor, view } = mount('Sales\n')
    select(view, 'Sales', { atEnd: true })
    editor.insertTableData(data)
    const md = editor.getMarkdown()
    expect(md.split('\n').slice(2, 4)).toEqual(['| Name | Notes | Price |', '| --- | --- | --- |'])
    expect(md).toContain('| A \\| B | line one<br>line two | 1,5 |')

    // Opened again, the cells are the same text (trimmed, padded) and saving changes nothing.
    const again = mount(md)
    expect(again.editor.getMarkdown()).toBe(md)
    const table = again.view.state.doc.child(1)
    expect(table.type.name).toBe('table')
    const cells: string[][] = []
    table.forEach((row) => {
      const out: string[] = []
      row.forEach((cell) => out.push(cell.textBetween(0, cell.content.size, '\n', '\n')))
      cells.push(out)
    })
    expect(cells).toEqual([
      ['Name', 'Notes', 'Price'],
      ['A | B', 'line one\nline two', '1,5'],
      ['*not bold*', '# not a heading', ''],
      ['<b>x</b> & &amp;', 'C:\\path\\x', '[[Link]] #tag'],
      ['short row', '', ''],
    ])
    expect(table.child(0).child(0).type.name).toBe('tableHeader')
    expect(table.child(1).child(0).type.name).toBe('tableCell')

    // Without a header row, an empty one goes on top.
    const plain = mount('')
    plain.editor.insertTableData([['1', '2']], false)
    expect(plain.editor.getMarkdown()).toBe('|  |  |\n| --- | --- |\n| 1 | 2 |\n')
  })

  it('undoes and redoes', () => {
    const { editor, view } = mount('a\n')
    select(view, 'a', { atEnd: true })
    typeText(view, 'b')
    expect(editor.getMarkdown()).toBe('ab\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('a\n')
    expect(editor.active().canRedo).toBe(true)
    editor.redo()
    expect(editor.getMarkdown()).toBe('ab\n')
  })

  it('notifies the toolbar and unsubscribes', () => {
    const { editor, view } = mount('one two\n')
    const cb = vi.fn()
    const off = editor.onSelectionUpdate(cb)
    select(view, 'two')
    expect(cb).toHaveBeenCalled()
    off()
    cb.mockClear()
    select(view, 'one')
    expect(cb).not.toHaveBeenCalled()
  })
})

describe('typing shortcuts', () => {
  const startList = (prefix: string) => {
    const { editor, view } = mount('')
    typeText(view, `${prefix}item`)
    return editor.getMarkdown()
  }

  it('starts lists from their Markdown prefix', () => {
    expect(startList('* ')).toBe('* item\n')
    expect(startList('- ')).toBe('- item\n')
    expect(startList('1. ')).toBe('1. item\n')
    expect(startList('[] ')).toBe('- [ ] item\n')
    expect(startList('[ ] ')).toBe('- [ ] item\n')
  })

  it('does not italicise multiplication', () => {
    const { editor, view } = mount('')
    typeText(view, '2 * 3 * 4 = 24')
    expect(editor.getMarkdown()).toBe('2 * 3 * 4 = 24\n')
    typeText(view, ' and *word*')
    expect(editor.getMarkdown()).toBe('2 * 3 * 4 = 24 and *word*\n')
  })

  it('Mod-Shift-L toggles a checklist', () => {
    const { editor, view } = mount('todo\n')
    select(view, 'todo', { collapse: true })
    expect(key(view, { key: 'l', ctrlKey: true, shiftKey: true })).toBe(true)
    expect(editor.getMarkdown()).toBe('- [ ] todo\n')
  })

  it('leaves Mod-F, Mod-N and Mod-Shift-F to the app', () => {
    const { view } = mount('text\n')
    expect(key(view, { key: 'f', ctrlKey: true })).toBe(false)
    expect(key(view, { key: 'n', ctrlKey: true })).toBe(false)
    expect(key(view, { key: 'f', ctrlKey: true, shiftKey: true })).toBe(false)
  })

  it('Enter in a table cell adds a line break', () => {
    const { editor, view } = mount('| a | b |\n| --- | --- |\n| 1 | 2 |\n')
    select(view, '1', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, 'x')
    expect(editor.getMarkdown()).toBe('| a | b |\n| --- | --- |\n| 1<br>x | 2 |\n')
  })
})

describe('math ghost results', () => {
  const md = 'rent = 1450\n\nfood = 600\n\nrent + food =\n\n```\nx =\n```\n'
  const evaluate = vi.fn(async (lines: string[]) =>
    lines.flatMap((l, line) => (l.trim() === 'rent + food =' ? [{ line, result: '2050' }] : [])),
  )

  it('shows results as decorations that are never saved, and Tab accepts them', async () => {
    vi.useFakeTimers()
    evaluate.mockClear()
    const { element, editor, view, onChange } = mount(md, { evaluateMath: evaluate })
    await vi.advanceTimersByTimeAsync(150)
    await flush()
    expect(evaluate).toHaveBeenCalledWith(['rent = 1450', 'food = 600', 'rent + food =', '', ''])
    const ghosts = element.querySelectorAll('.math-ghost')
    expect(ghosts).toHaveLength(1)
    expect(ghosts[0].textContent).toBe(' 2050')
    expect(editor.getMarkdown()).toBe(md)
    expect(onChange).not.toHaveBeenCalled()

    select(view, 'rent + food', { collapse: true })
    expect(key(view, { key: 'Tab' })).toBe(true)
    expect(editor.getMarkdown()).toBe('rent = 1450\n\nfood = 600\n\nrent + food = 2050\n\n```\nx =\n```\n')
    expect(element.querySelectorAll('.math-ghost')).toHaveLength(0)
  })

  it('clicking or tapping a result writes it into the note (phones have no Tab)', async () => {
    vi.useFakeTimers()
    const { element, editor } = mount(md, { evaluateMath: evaluate })
    await vi.advanceTimersByTimeAsync(150)
    await flush()
    const ghost = element.querySelector('.math-ghost')!
    ghost.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true }))
    expect(editor.getMarkdown()).toBe('rent = 1450\n\nfood = 600\n\nrent + food = 2050\n\n```\nx =\n```\n')
    expect(element.querySelectorAll('.math-ghost')).toHaveLength(0)
    vi.useRealTimers()
  })

  it('keeps Tab for lists when there is no ghost', async () => {
    const { editor, view } = mount('* a\n* b\n', { evaluateMath: evaluate })
    select(view, 'b', { collapse: true })
    key(view, { key: 'Tab' })
    expect(editor.getMarkdown()).toBe('* a\n  * b\n')
  })

  it('ignores stale responses and can be switched off', async () => {
    vi.useFakeTimers()
    let resolveFirst: (v: { line: number; result: string }[]) => void = () => {}
    const slow = vi.fn(
      (lines: string[]) =>
        new Promise<{ line: number; result: string }[]>((resolve) => {
          if (slow.mock.calls.length === 1) resolveFirst = resolve
          else resolve(lines.flatMap((l, line) => (l.trimEnd().endsWith('=') ? [{ line, result: 'new' }] : [])))
        }),
    )
    const { element, editor, view } = mount('1 + 1 =\n', { evaluateMath: slow })
    await vi.advanceTimersByTimeAsync(150)
    select(view, '1 + 1 =', { atEnd: true })
    typeText(view, ' ') // the document changes while the first request is pending
    resolveFirst([{ line: 0, result: 'old' }])
    await flush()
    expect(element.querySelector('.math-ghost')).toBeNull()
    await vi.advanceTimersByTimeAsync(150)
    await flush()
    expect(element.querySelector('.math-ghost')!.textContent).toBe('new')

    editor.setMathEnabled(false)
    expect(element.querySelector('.math-ghost')).toBeNull()
    const calls = slow.mock.calls.length
    typeText(view, 'x')
    await vi.advanceTimersByTimeAsync(300)
    expect(slow.mock.calls.length).toBe(calls)
  })
})

describe('find in note', () => {
  it('highlights case- and accent-insensitive matches and cycles through them', () => {
    const { element, editor, view } = mount('Café and CAFE\n\nnaïve café here\n')
    expect(editor.setHighlight('cafe')).toEqual({ count: 3 })
    expect(element.querySelectorAll('.find-match')).toHaveLength(3)
    expect(element.querySelectorAll('.find-match-current')).toHaveLength(1)
    expect(element.querySelector('.find-match-current')!.textContent).toBe('Café')

    editor.findNext()
    expect(element.querySelector('.find-match-current')!.textContent).toBe('CAFE')
    expect(view.state.doc.textBetween(view.state.selection.from, view.state.selection.to)).toBe('CAFE')
    editor.findNext()
    expect(element.querySelector('.find-match-current')!.textContent).toBe('café')
    editor.findNext()
    expect(element.querySelector('.find-match-current')!.textContent).toBe('Café')
    editor.findPrev()
    expect(element.querySelector('.find-match-current')!.textContent).toBe('café')

    expect(editor.setHighlight('NAIVE')).toEqual({ count: 1 })
    editor.clearHighlight()
    expect(element.querySelectorAll('.find-match')).toHaveLength(0)
    expect(editor.getMarkdown()).toBe('Café and CAFE\n\nnaïve café here\n')
  })

  it('updates highlights while typing and survives setMarkdown', () => {
    const { element, editor, view } = mount('one\n')
    expect(editor.setHighlight('two').count).toBe(0)
    select(view, 'one', { atEnd: true })
    typeText(view, ' two')
    expect(element.querySelectorAll('.find-match')).toHaveLength(1)
    editor.setMarkdown('two and two\n')
    expect(element.querySelectorAll('.find-match')).toHaveLength(2)
  })
})

describe('images and links', () => {
  it('saves pasted image files through onImageFile', async () => {
    const onImageFile = vi.fn(async (file: File) => `_attachments/${file.name}`)
    const { editor, view } = mount('x\n', { onImageFile })
    select(view, 'x', { atEnd: true })
    const file = new File(['png'], 'shot.png', { type: 'image/png' })
    const event = { clipboardData: { files: [file], getData: () => '' }, preventDefault() {} } as unknown as ClipboardEvent
    expect(view.someProp('handlePaste', (f) => f(view, event, Slice.empty))).toBe(true)
    await flush()
    expect(onImageFile).toHaveBeenCalledWith(file)
    expect(editor.getMarkdown()).toBe('x![](_attachments/shot.png)\n')
  })

  it('opens links on Ctrl/Cmd+click only', () => {
    const openLink = vi.fn()
    const { element } = mount('[site](https://example.com)\n', { openLink })
    const a = element.querySelector('a')!
    a.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
    expect(openLink).not.toHaveBeenCalled()
    a.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true }))
    expect(openLink).toHaveBeenCalledWith('https://example.com')
  })
})

describe('attachment chips', () => {
  const md = 'See [report.pdf](../_attachments/01j.pdf) now\n'
  const chipPos = (view: EditorView) => {
    let at = -1
    view.state.doc.descendants((n, pos) => {
      if (n.type.name === 'attachment') at = pos
    })
    return at
  }

  it('shows the file name and opens the file on a click', () => {
    const openLink = vi.fn()
    const { element, view } = mount(md, { openLink })
    const chip = element.querySelector('.attachment-chip')!
    expect(chip.textContent).toBe('report.pdf')
    expect(chip.getAttribute('data-ext')).toBe('pdf')
    const pos = chipPos(view)
    const node = view.state.doc.nodeAt(pos)!
    const click = new MouseEvent('click', { button: 0 })
    expect(view.someProp('handleClickOn', (f) => f(view, pos, node, pos, click, true))).toBe(true)
    expect(openLink).toHaveBeenCalledWith('../_attachments/01j.pdf', 'report.pdf')
  })

  it('Backspace and Delete remove the whole chip', () => {
    const { editor, view } = mount(md)
    select(view, ' now', { collapse: true })
    key(view, { key: 'Backspace' })
    expect(editor.getMarkdown()).toBe('See  now\n')
    editor.setMarkdown(md)
    select(view, 'See ', { atEnd: true })
    key(view, { key: 'Delete' })
    expect(editor.getMarkdown()).not.toContain('report.pdf')
  })

  it('a CSV table goes below the line with its chip, never over a selected chip', () => {
    const { editor, view } = mount('Top\n\nSee [data.csv](_attachments/x.csv) here\n\nEnd\n')
    select(view, 'Top', { atEnd: true })
    editor.insertTableData([['a', 'b'], ['1', '2']], true, '_attachments/x.csv')
    expect(editor.getMarkdown()).toBe('Top\n\nSee [data.csv](_attachments/x.csv) here\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nEnd\n')
    editor.setMarkdown('See [data.csv](_attachments/x.csv)\n')
    let at = -1
    view.state.doc.descendants((n, pos) => {
      if (n.type.name === 'attachment') at = pos
    })
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, at)))
    editor.insertTableData([['a'], ['1']])
    expect(editor.getMarkdown()).toContain('[data.csv](_attachments/x.csv)')
  })

  it('attached files are inserted as chips', () => {
    const { editor, view } = mount('x\n')
    select(view, 'x', { atEnd: true })
    editor.insertFileLink('notes.pdf', '_attachments/n.pdf')
    expect(editor.getMarkdown()).toBe('x[notes.pdf](_attachments/n.pdf)\n')
  })
})

describe('slash commands from the command list', () => {
  it('runs a command at the caret, as if typed', () => {
    const onImageRequest = vi.fn()
    const { editor, view } = mount('Plan\n', { onImageRequest })
    select(view, 'Plan', { atEnd: true })
    expect(editor.runSlash('heading')).toBe(true)
    expect(editor.getMarkdown()).toBe('## Plan\n')
    expect(editor.runSlash('image')).toBe(true)
    expect(onImageRequest).toHaveBeenCalledOnce()
    expect(editor.runSlash('no-such-command')).toBe(false)
  })
})

describe('table rows and columns', () => {
  const TABLE = '| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n'

  it('adds rows and columns where the caret is, moving it into the new cells', () => {
    const { editor, view } = mount(TABLE)
    select(view, '1', { atEnd: true })
    expect(editor.active().table).toEqual({ inHeader: false, rows: 3, cols: 2 })
    expect(editor.tableAction('colRight')).toBe(true)
    typeText(view, 'x')
    expect(editor.tableAction('rowBelow')).toBe(true)
    typeText(view, 'y')
    expect(editor.tableAction('rowAbove')).toBe(true)
    typeText(view, 'z')
    expect(editor.tableAction('colLeft')).toBe(true)
    typeText(view, 'w')
    expect(editor.getMarkdown()).toBe(
      [
        '| A |  |  | B |',
        '| --- | --- | --- | --- |',
        '| 1 |  | x | 2 |',
        '|  | w | z |  |',
        '|  |  | y |  |',
        '| 3 |  |  | 4 |',
        '',
      ].join('\n'),
    )
  })

  it('never puts a row above the header; deleting the header makes the next row the header', () => {
    const { editor, view } = mount(TABLE)
    select(view, 'A', { atEnd: true })
    expect(editor.active().table?.inHeader).toBe(true)
    expect(editor.tableAction('rowAbove')).toBe(false)
    expect(editor.tableAction('deleteRow')).toBe(true)
    expect(editor.getMarkdown()).toBe('| 1 | 2 |\n| --- | --- |\n| 3 | 4 |\n')
    const table = view.state.doc.firstChild!
    expect(table.child(0).child(0).type.name).toBe('tableHeader')
    expect(table.child(1).child(0).type.name).toBe('tableCell')
  })

  it('deletes columns, and the whole table with its last row or column', () => {
    const { editor, view } = mount(`Before\n\n${TABLE}\nAfter\n`)
    select(view, '2', { atEnd: true })
    expect(editor.tableAction('deleteCol')).toBe(true)
    expect(editor.getMarkdown()).toBe('Before\n\n| A |\n| --- |\n| 1 |\n| 3 |\n\nAfter\n')
    select(view, '1', { atEnd: true })
    expect(editor.tableAction('deleteCol')).toBe(true)
    expect(editor.getMarkdown()).toBe('Before\n\nAfter\n')
    expect(editor.active().table).toBeNull()
    expect(editor.tableAction('rowBelow')).toBe(false)
  })

  it('has slash commands that only show up in a table', () => {
    const { editor, view } = mount(`Text\n\n${TABLE}`)
    select(view, 'Text', { atEnd: true })
    expect(editor.runSlash('column')).toBe(false)
    select(view, '4', { atEnd: true })
    expect(editor.runSlash('column')).toBe(true)
    expect(editor.runSlash('deletetable')).toBe(true)
    expect(editor.getMarkdown()).toBe('Text\n')
  })

  it('"/note" starts a [[link]]', () => {
    const suggestNotes = vi.fn(() => [{ title: 'Budget', folder: '' }])
    const { editor, view } = mount('See\n', { suggestNotes })
    select(view, 'See', { atEnd: true })
    expect(editor.runSlash('note')).toBe(true)
    expect(view.state.doc.textContent).toBe('See[[')
    expect(suggestNotes).toHaveBeenCalled()
  })
})

describe('pasting or dropping a CSV file', () => {
  const paste = (view: EditorView, files: File[]) =>
    view.someProp('handlePaste', (f) => f(view, { clipboardData: { files } } as unknown as ClipboardEvent, Slice.empty))

  it('puts a small CSV file in as a table; other files are attached', async () => {
    const saved: string[] = []
    const onImageFile = vi.fn(async (f: File) => (saved.push(f.name), `_attachments/${f.name}`))
    const fileAsTable = vi.fn(async (f: File) => (f.name.endsWith('.csv') ? [['a', 'b'], ['1', '2']] : null))
    const { editor, view } = mount('Data\n', { onImageFile, fileAsTable })
    select(view, 'Data', { atEnd: true })
    expect(paste(view, [new File(['a,b\n1,2'], 'small.csv')])).toBe(true)
    await flush()
    expect(saved).toEqual([])
    expect(editor.getMarkdown()).toContain('| a | b |\n| --- | --- |\n| 1 | 2 |')
    paste(view, [new File(['%PDF'], 'report.pdf')])
    await flush()
    expect(saved).toEqual(['report.pdf'])
    expect(editor.getMarkdown()).toContain('[report.pdf](_attachments/report.pdf)')
  })

  it('attaches a CSV file that is too big for a table', async () => {
    const onImageFile = vi.fn(async (f: File) => `_attachments/${f.name}`)
    const { editor, view } = mount('Data\n', { onImageFile, fileAsTable: async () => null })
    select(view, 'Data', { atEnd: true })
    paste(view, [new File(['a,b'], 'big.csv')])
    await flush()
    expect(editor.getMarkdown()).toContain('[big.csv](_attachments/big.csv)')
  })
})
