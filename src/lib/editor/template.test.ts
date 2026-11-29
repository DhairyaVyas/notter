// Templates: placeholders filled like snippets, the caret where {cursor} was,
// and the daily note's title (jsdom).

import { afterEach, beforeAll, describe, expect, it } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import { fillTemplate, markdownRoundTrip, type TemplateOptions } from './index'
import { mount, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

// Sunday 29 November 2026, 14:05.
const now = new Date(2026, 10, 29, 14, 5, 9)
const o = (extra: Partial<TemplateOptions> = {}): TemplateOptions => ({ dateFormat: 'D MMM YYYY', timeFormat: 'HH:mm', now, ...extra })

describe('fillTemplate', () => {
  it('fills {date}, {time}, {datetime} and {title}', () => {
    const t = '# Meeting {date}\n\nAt {time} ({datetime}) about {title}.\n'
    expect(fillTemplate(t, o()).markdown).toBe('# Meeting 29 Nov 2026\n\nAt 14:05 (29 Nov 2026 14:05) about New Note.\n')
    expect(fillTemplate(t, o({ title: 'Budget' })).markdown).toContain('about Budget.')
    // Other words in braces stay as they are; a value is never filled in twice.
    expect(fillTemplate('# T\n\n{name} {title}\n', o({ title: '{date}' })).markdown).toBe('# T\n\n{name} {date}\n')
  })

  it('never turns a value into Markdown', () => {
    const md = fillTemplate('# Log\n\n{date}\n', o({ dateFormat: 'D. MMMM' })).markdown
    expect(md).not.toMatch(/^29\. November$/m) // would be a numbered list
    expect(markdownRoundTrip(md)).toBe(md)
    expect(fillTemplate('{title}\n', o({ title: '# not a heading *x*' })).markdown).toBe('\\# not a heading \\*x\\*\n')
  })

  it('remembers where {cursor} was (and only the first one)', () => {
    const r = fillTemplate('# Plan\n\n- [ ] {cursor}\n- [ ] Two {cursor}\n\n| a | b |\n| --- | --- |\n| x | y |\n', o())
    expect(r.markdown).toBe('# Plan\n\n- [ ] &nbsp;\n- [ ] Two&#32;\n\n| a | b |\n| --- | --- |\n| x | y |\n')
    expect(r.caret).toEqual({ block: 1, from: 0, to: 0 })
    expect(fillTemplate('# A\n\nSay **hi {cursor}** there\n', o()).caret).toEqual({ block: 1, from: 7, to: 7 })
    // No {cursor}: the end of the note.
    expect(fillTemplate('# A\n\nText\n', o()).caret).toBe('end')
  })

  it('selects the title when it is just {title} and none was chosen', () => {
    expect(fillTemplate('# {title}\n\nBody {date}\n', o()).caret).toEqual({ block: 0, from: 0, to: 8 })
    expect(fillTemplate('# {title}\n\nBody\n', o({ title: 'Trip' })).caret).toBe('end')
  })

  it('gives daily notes their own title, whatever the template is called', () => {
    const title = 'Sunday, 29 November 2026'
    expect(fillTemplate('', o({ title, replaceTitle: true }))).toEqual({ markdown: `# ${title}\n`, caret: 'end' })
    const t = '\n&nbsp;\n\nDaily template\n\n## Plan for {date}\n\n- [ ] {cursor}\n\n## Notes about {title}\n'
    const r = fillTemplate(t, o({ title, replaceTitle: true }))
    expect(r.markdown).toBe(`# ${title}\n\n## Plan for 29 Nov 2026\n\n- [ ] &nbsp;\n\n## Notes about ${title}\n`)
    expect(r.caret).toEqual({ block: 2, from: 0, to: 0 })
    // A template starting with a list keeps it, under the title.
    expect(fillTemplate('- [ ] Water plants\n', o({ title, replaceTitle: true })).markdown).toBe(`# ${title}\n\n- [ ] Water plants\n`)
  })
})

describe('a note made from a template', () => {
  it('opens with the caret where {cursor} was', () => {
    const r = fillTemplate('# Meeting {date}\n\n**Attendees:** {cursor}\n\n## Notes\n', o())
    const { editor, view } = mount(r.markdown)
    editor.placeCaret(r.caret)
    typeText(view, 'Ann')
    expect(editor.getMarkdown()).toBe('# Meeting 29 Nov 2026\n\n**Attendees:** Ann\n\n## Notes\n')
    expect(editor.active().canUndo).toBe(true) // typing is undoable, the template isn't
  })

  it('gets back an empty last line for the caret (empty last lines are not saved)', () => {
    const r = fillTemplate('# Journal\n\nToday:\n\n{cursor}\n', o())
    expect(r.markdown).toBe('# Journal\n\nToday:\n')
    const { editor, view } = mount(r.markdown)
    editor.placeCaret(r.caret)
    typeText(view, 'Sunny')
    expect(editor.getMarkdown()).toBe('# Journal\n\nToday:\n\nSunny\n')
  })

  it('selects "New Note" in a {title} heading, so typing replaces it', () => {
    const r = fillTemplate('# {title}\n\nBody\n', o())
    const { editor, view } = mount(r.markdown)
    editor.placeCaret(r.caret)
    typeText(view, 'Groceries')
    expect(editor.getMarkdown()).toBe('# Groceries\n\nBody\n')
  })

  it('puts the caret at the end without {cursor}', () => {
    const { editor, view } = mount('# Sunday\n')
    editor.placeCaret('end')
    typeText(view, 'x')
    expect(editor.getMarkdown()).toBe('# Sunday\n\nx\n')
  })
})

describe('textBlocks (word count)', () => {
  it('lists the text of every line, or of the selection', () => {
    const { editor, view } = mount('# Title\n\nOne two\\\nthree\n\n- [ ] Task\n\n| a | b |\n| --- | --- |\n| c | d |\n')
    expect(editor.textBlocks()).toEqual(['Title', 'One two\nthree', 'Task', 'a', 'b', 'c', 'd', ''])
    expect(editor.textBlocks(true)).toBeNull()
    // Select from "two" to "Ta".
    let from = -1
    let to = -1
    view.state.doc.descendants((node, pos) => {
      if (node.isText && node.text === 'One two') from = pos + 4
      if (node.isText && node.text === 'Task') to = pos + 2
    })
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to)))
    expect(editor.textBlocks(true)).toEqual(['two\nthree', 'Ta'])
  })
})
