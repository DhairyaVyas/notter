// [[Note links]] and #tags: the text scanner, decorations (which never change
// the Markdown), Ctrl/Cmd+click, and the "[[" and "#" autocompletes (jsdom).

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { TextSelection } from '@tiptap/pm/state'
import { markdownRoundTrip as rt, noteLinkKey, tagKey, type EditorOptions } from './index'
import { BREAK, OBJECT, scanText, type TextLink } from './linkscan'
import { backspace, flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const tags = (text: string) => scanText(text).flatMap((f) => (f.kind === 'tag' ? [f.tag] : []))
const links = (text: string) =>
  scanText(text).flatMap((f) => (f.kind === 'link' ? [f.alias ? `${f.target}|${f.alias}` : f.target] : []))

describe('scanning text', () => {
  it('finds tags like the core does', () => {
    expect(tags('#tag')).toEqual(['tag'])
    expect(tags('a #one, #two; (#three) [#four] "#five"')).toEqual(['one', 'two', 'three', 'four', 'five'])
    expect(tags('#work/meetings and #a/b/c')).toEqual(['work/meetings', 'a/b/c'])
    expect(tags('#café #日本 #naïve_ok #to-do')).toEqual(['café', '日本', 'naïve_ok', 'to-do'])
    expect(tags('end #done.')).toEqual(['done'])
    expect(tags('#work/ #a//b')).toEqual(['work', 'a'])
    expect(tags('#cafe\u0301')).toEqual(['cafe\u0301'])
    expect(tags(`${OBJECT}#after-image line\n#next`)).toEqual(['after-image', 'next'])
  })

  it('knows what is not a tag', () => {
    expect(tags('#1 #2024 #12-34 #_ #-')).toEqual([])
    expect(tags('C# and F#, a#b, x.#y ##double # heading')).toEqual([])
    expect(tags('emoji #🎉')).toEqual([])
    expect(tags('https://example.com/#anchor www.site.org/(#x) mailto:x')).toEqual([])
    expect(tags(`${BREAK}#code`)).toEqual([])
    expect(tags('[[Note #1]]')).toEqual([])
  })

  it('finds links', () => {
    expect(links('See [[Groceries|my list]] and [[ Trip  to   Lisbon ]].')).toEqual(['Groceries|my list', 'Trip to Lisbon'])
    expect(links('[[A|]] [[#hash]] [[x]]] [[[Nested]]]')).toEqual(['A', '#hash', 'x', 'Nested'])
    expect(links('[[]] [[ ]] [[|alias]] [[a\nb]] [[a]b]] [[a[b]] [[open')).toEqual([])
    expect(links(`[[a${BREAK}b]] [[a${OBJECT}b]]`)).toEqual([])
    expect(links(`[[${'x'.repeat(2000)}]]`)).toEqual([])
    const [l] = scanText('Go [[ Plan |the plan]]') as TextLink[]
    expect([l.from, l.to, l.targetFrom, l.targetTo, l.aliasFrom, l.aliasTo]).toEqual([3, 22, 6, 10, 12, 20])
  })

  it('folds keys like the core', () => {
    expect(noteLinkKey('  Café   Plans ')).toBe('cafe plans')
    expect(tagKey('#Work/Café/')).toBe('work/cafe')
  })
})

describe('Markdown round trip', () => {
  it('keeps links and tags exactly as written', () => {
    for (const md of [
      'See [[Groceries]] and [[Trip to Lisbon|the trip]].\n',
      '# Title #tag\n\n#work/meetings #café\n',
      '* [[A]]\n* #b\n',
      '| [[A\\|shown]] | #tag |\n| --- | --- |\n| x | y |\n',
      '`[[code]] #code`\n',
      '```\n[[code]] #include\n```\n',
    ]) {
      expect(rt(md)).toBe(md)
    }
  })

  it('never escapes the brackets of a link, even when the line needs escaping', () => {
    expect(rt('[[Foo]] costs 2\\*3\\*4\n')).toBe('[[Foo]] costs 2\\*3\\*4\n')
    expect(rt('\\[\\[Foo\\]\\] and \\_x\\_\n')).toBe('[[Foo]] and \\_x\\_\n')
    // Brackets that aren't a link are still escaped where needed.
    expect(rt('\\[x\\](y) [[Foo]] \\*a\\*\n')).toBe('\\[x\\](y) [[Foo]] \\*a\\*\n')
    // A link right before "(" would read as a Markdown link: everything is escaped.
    expect(rt('\\[\\[x\\]\\]\\(y\\)\n')).toBe(rt(rt('\\[\\[x\\]\\]\\(y\\)\n')))
  })
})

const noteMarkdown = '# Title\n\nSee [[Groceries]] and [[Trip|the trip]] #todo `#code [[x]]` [[Nope]]\n'

function mountLinks(md = noteMarkdown, extra: Partial<EditorOptions> = {}) {
  return mount(md, { linkExists: (t) => noteLinkKey(t) !== 'nope', ...extra })
}

const texts = (el: Element, selector: string) => [...el.querySelectorAll(selector)].map((e) => e.textContent)

describe('decorations', () => {
  it('shows links and tags without changing the text', () => {
    const { element, editor, onChange } = mountLinks()
    expect(texts(element, '.notter-note-link')).toEqual(['Groceries', 'the trip', 'Nope'])
    expect(texts(element, '.notter-note-link.is-unresolved')).toEqual(['Nope'])
    expect(texts(element, '.notter-tag')).toEqual(['#todo'])
    expect(element.querySelector('.notter-tag')!.getAttribute('data-tag')).toBe('todo')
    expect(element.querySelector('[data-note-link="Trip"]')).not.toBeNull()
    expect(editor.getMarkdown()).toBe(noteMarkdown)
    expect(onChange).not.toHaveBeenCalled()
  })

  it('shows the brackets only while the caret is in or next to the link', () => {
    const { element, view } = mountLinks()
    const shown = () => texts(element, '.notter-link-syntax.is-editing').join('')
    expect(shown()).toBe('')
    select(view, 'Groceries', { collapse: true })
    expect(shown()).toBe('[[]]')
    select(view, 'the trip', { atEnd: true })
    expect(shown()).toBe('[[Trip|]]')
    select(view, 'See', { collapse: true })
    expect(shown()).toBe('')
    // One character away already shows them (so arrow keys can step onto them).
    select(view, ' and [[Trip', { collapse: true })
    expect(shown()).toBe('[[]]')
    select(view, 'and [[Trip', { collapse: true })
    expect(shown()).toBe('[[]]')
    select(view, 'nd [[Trip', { collapse: true })
    expect(shown()).toBe('')
  })

  it('works without any options and follows edits', () => {
    const { element, view, editor } = mount('Plain [[Link]] #tag\n')
    expect(texts(element, '.notter-note-link')).toEqual(['Link'])
    expect(texts(element, '.notter-note-link.is-unresolved')).toEqual([])
    // Breaking the link removes it; typing it back restores it.
    select(view, ']]', { atEnd: true })
    backspace(view)
    expect(texts(element, '.notter-note-link')).toEqual([])
    typeText(view, ']')
    expect(texts(element, '.notter-note-link')).toEqual(['Link'])
    // A new tag on a new line.
    select(view, '#tag', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, 'more #new')
    expect(texts(element, '.notter-tag')).toEqual(['#tag', '#new'])
    expect(editor.getMarkdown()).toBe('Plain [[Link]] #tag\n\nmore #new\n')
  })

  it('needs the same formatting across the whole link', () => {
    const { element, tiptap, view } = mount('A [[Link]] here\n')
    select(view, 'Link')
    tiptap.commands.toggleBold()
    expect(texts(element, '.notter-note-link')).toEqual([])
    expect(tiptap.getHTML()).toContain('<strong>Link</strong>')
    view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, 1, view.state.doc.content.size - 1)))
    tiptap.commands.setBold()
    expect(texts(element, '.notter-note-link')).toEqual(['Link'])
  })

  it('redraws resolved state when the options change', () => {
    let known = new Set(['groceries'])
    const { element, editor } = mountLinks(noteMarkdown, { linkExists: (t) => known.has(noteLinkKey(t)) })
    expect(texts(element, '.notter-note-link.is-unresolved')).toEqual(['the trip', 'Nope'])
    known = new Set(['groceries', 'trip'])
    editor.refreshLinks()
    expect(texts(element, '.notter-note-link.is-unresolved')).toEqual(['Nope'])
    editor.setLinkOptions({ linkExists: () => true })
    expect(texts(element, '.notter-note-link.is-unresolved')).toEqual([])
    expect(editor.getMarkdown()).toBe(noteMarkdown)
  })
})

describe('clicks', () => {
  const click = (el: Element, init: MouseEventInit = {}) =>
    el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, ...init }))

  it('opens links and tags on Ctrl/Cmd+click only', () => {
    const openNoteLink = vi.fn()
    const openTag = vi.fn()
    const { element } = mountLinks(noteMarkdown, { openNoteLink, openTag })
    const [groceries, trip] = element.querySelectorAll('.notter-note-link')
    click(groceries)
    expect(openNoteLink).not.toHaveBeenCalled()
    click(groceries, { ctrlKey: true })
    expect(openNoteLink).toHaveBeenLastCalledWith('Groceries')
    click(trip, { metaKey: true })
    expect(openNoteLink).toHaveBeenLastCalledWith('Trip')
    const tag = element.querySelector('.notter-tag')!
    click(tag)
    expect(openTag).not.toHaveBeenCalled()
    click(tag, { ctrlKey: true })
    expect(openTag).toHaveBeenCalledWith('todo')
  })

  it('does nothing without callbacks', () => {
    const { element } = mount('[[A]] #b\n')
    expect(() => click(element.querySelector('.notter-note-link')!, { ctrlKey: true })).not.toThrow()
    expect(() => click(element.querySelector('.notter-tag')!, { ctrlKey: true })).not.toThrow()
  })
})

const NOTES = [
  { title: 'Groceries', folder: '' },
  { title: 'Grocery budget', folder: 'Personal' },
  { title: 'Trip to Lisbon', folder: 'Travel' },
]

const suggestNotes = (q: string) => NOTES.filter((n) => noteLinkKey(n.title).includes(noteLinkKey(q)))
const menu = () => document.querySelector('.notter-link-menu')
const labels = () => [...document.querySelectorAll('.notter-link-menu .notter-slash-label')].map((el) => el.textContent)
const hints = () => [...document.querySelectorAll('.notter-link-menu .notter-slash-hint')].map((el) => el.textContent)

/** A note "Title" with the caret at the end of a second line "Go ". */
function onLine(extra: Partial<EditorOptions> = {}) {
  const m = mount('Title\n\nGo\n', { suggestNotes, ...extra })
  select(m.view, 'Go', { atEnd: true })
  typeText(m.view, ' ')
  return m
}

describe('[[ autocomplete', () => {
  it('lists notes and inserts the picked one', async () => {
    const { view, editor, element } = onLine()
    typeText(view, '[[')
    await flush()
    expect(labels()).toEqual(['Groceries', 'Grocery budget', 'Trip to Lisbon'])
    expect(hints()).toEqual(['', 'Personal', 'Travel'])
    typeText(view, 'groc')
    await flush()
    expect(labels()).toEqual(['Groceries', 'Grocery budget', 'Link to new note “groc”'])
    key(view, { key: 'ArrowDown' })
    expect(key(view, { key: 'Enter' })).toBe(true)
    await flush()
    expect(menu()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nGo [[Grocery budget]]\n')
    expect(view.state.selection.from).toBe(view.state.doc.content.size - 1)
    expect(texts(element, '.notter-note-link')).toEqual(['Grocery budget'])
    // Typing goes on after the link.
    typeText(view, '!')
    expect(editor.getMarkdown()).toBe('Title\n\nGo [[Grocery budget]]!\n')
  })

  it('offers a new note when nothing matches, with Tab', async () => {
    const { view, editor } = onLine()
    typeText(view, '[[Someday  maybe')
    await flush()
    expect(labels()).toEqual(['Link to new note “Someday maybe”'])
    expect(key(view, { key: 'Tab' })).toBe(true)
    await flush()
    expect(editor.getMarkdown()).toBe('Title\n\nGo [[Someday maybe]]\n')
  })

  it('has no "new note" entry for an exact match, and closes on Escape', async () => {
    const { view, editor } = onLine()
    typeText(view, '[[groceries')
    await flush()
    expect(labels()).toEqual(['Groceries'])
    key(view, { key: 'Escape' })
    await flush()
    expect(menu()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nGo [[groceries\n')
    // Typing more after Escape keeps it closed.
    typeText(view, 'x')
    await flush()
    expect(menu()).toBeNull()
  })

  it('replaces only the title inside an existing link', async () => {
    const { view, editor } = mount('A [[Gr|shown]] and [[Tr]] here\n', { suggestNotes })
    select(view, 'Gr', { atEnd: true })
    typeText(view, 'o')
    await flush()
    expect(labels()?.[0]).toBe('Groceries')
    key(view, { key: 'Enter' })
    select(view, 'Tr', { atEnd: true })
    typeText(view, 'i')
    await flush()
    expect(labels()?.[0]).toBe('Trip to Lisbon')
    key(view, { key: 'Enter' })
    await flush()
    expect(editor.getMarkdown()).toBe('A [[Groceries|shown]] and [[Trip to Lisbon]] here\n')
  })

  it('stays out of code and needs suggestNotes', async () => {
    const { view } = mount('Title\n\n`code`\n', { suggestNotes })
    select(view, 'co', { atEnd: true })
    typeText(view, '[[')
    await flush()
    expect(menu()).toBeNull()

    const plain = onLine({ suggestNotes: undefined })
    typeText(plain.view, '[[gro')
    await flush()
    expect(menu()).toBeNull()
  })

  it('does not open when the caret just moves next to an old "[["', async () => {
    const { view } = mount('Old [[gro\n\nnext\n', { suggestNotes })
    select(view, 'gro', { atEnd: true })
    await flush()
    expect(menu()).toBeNull()
  })
})

describe('# autocomplete', () => {
  const suggestTags = (q: string) => ['work', 'work/meetings', 'Writing', '#bad tag', 'todo'].filter((t) => tagKey(t).startsWith(tagKey(q)))

  it('lists tags after a letter and inserts the picked one', async () => {
    const { view, editor } = onLine({ suggestTags })
    typeText(view, '#')
    await flush()
    expect(menu()).toBeNull() // "#" alone could be a heading
    typeText(view, 'w')
    await flush()
    expect(labels()).toEqual(['#work', '#work/meetings', '#Writing'])
    key(view, { key: 'ArrowDown' })
    key(view, { key: 'Enter' })
    await flush()
    expect(menu()).toBeNull()
    expect(editor.getMarkdown()).toBe('Title\n\nGo #work/meetings\n')
  })

  it('lets Enter start a new line when the tag is already complete', async () => {
    const { view, editor } = onLine({ suggestTags })
    typeText(view, '#todo')
    await flush()
    expect(labels()).toEqual(['#todo'])
    key(view, { key: 'Enter' })
    typeText(view, 'next')
    await flush()
    expect(editor.getMarkdown()).toBe('Title\n\nGo #todo\n\nnext\n')
  })

  it('only where a tag can start, and never as a heading', async () => {
    const { view } = onLine({ suggestTags })
    typeText(view, 'C#w')
    await flush()
    expect(menu()).toBeNull()
    // Suggestions that aren't valid tags are dropped.
    typeText(view, ' #b')
    await flush()
    expect(menu()).toBeNull()
    const m = mount('', { suggestTags })
    typeText(m.view, '# ')
    await flush()
    expect(menu()).toBeNull()
    expect(m.editor.active().block).toBe('title')
  })
})
