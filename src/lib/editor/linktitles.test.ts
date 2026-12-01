// Pasted web addresses get the page's title (jsdom): the link, the title
// arriving later, edits in between, undo, code, Google Maps.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import type { EditorView } from '@tiptap/pm/view'
import { isGoogleMaps, mapsPlaceName, pastedUrl, tidyTitle } from './linktitles'
import { flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const URL_ = 'https://example.com/hotel'
const MAPS = 'https://www.google.com/maps/search/?api=1&query=Oludeniz+Beach'

const paste = (view: EditorView, text: string) => view.pasteText(text, new Event('paste') as ClipboardEvent)

/** A title that arrives when the test says so. */
function later() {
  let answer: (title: string | null) => void = () => {}
  const fetch = vi.fn((_url: string) => new Promise<string | null>((resolve) => (answer = resolve)))
  return { fetch, answer: async (title: string | null) => (answer(title), await flush()) }
}

/** "Stay at " with the caret at the end. */
function note(extra: Parameters<typeof mount>[1] = {}) {
  const m = mount('Stay at\n', extra)
  select(m.view, 'Stay at', { atEnd: true })
  typeText(m.view, ' ')
  return m
}

describe('pasting a web address', () => {
  it('makes a link showing the address, then the page title', async () => {
    const { fetch, answer } = later()
    const { editor, view } = note({ linkTitle: fetch })
    expect(paste(view, `  ${URL_}\n`)).toBe(true)
    expect(editor.getMarkdown()).toBe(`Stay at ${URL_}\n`)
    expect(editor.active().link).toBe(false) // typing on isn't part of the link
    expect(fetch).toHaveBeenCalledWith(URL_)

    await answer('Hotel  Lisboa –\n Rooms [Old Town]')
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa – Rooms [Old Town]](${URL_})\n`)
    typeText(view, ' tonight')
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa – Rooms [Old Town]](${URL_}) tonight\n`)
    editor.setMarkdown(editor.getMarkdown())
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa – Rooms [Old Town]](${URL_}) tonight\n`)
  })

  it('follows the link while typing goes on before and after it', async () => {
    const { fetch, answer } = later()
    const { editor, view } = note({ linkTitle: fetch })
    paste(view, URL_)
    typeText(view, ' for 3 nights')
    select(view, 'Stay', { collapse: true })
    typeText(view, 'We ')
    await answer('Hotel Lisboa')
    expect(editor.getMarkdown()).toBe(`We Stay at [Hotel Lisboa](${URL_}) for 3 nights\n`)
  })

  it('leaves the link alone if its text was changed meanwhile', async () => {
    const { fetch, answer } = later()
    const { editor, view } = note({ linkTitle: fetch })
    paste(view, URL_)
    select(view, 'hotel', { atEnd: true })
    typeText(view, 's')
    await answer('Hotel Lisboa')
    expect(editor.getMarkdown()).toBe(`Stay at [https://example.com/hotels](${URL_})\n`)

    // …or deleted it.
    const other = later()
    const m = note({ linkTitle: other.fetch })
    paste(m.view, URL_)
    select(m.view, URL_)
    key(m.view, { key: 'Backspace' })
    await other.answer('Hotel Lisboa')
    expect(m.editor.getMarkdown()).toBe('Stay at&#32;\n')
  })

  it('puts the title in as its own undo step', async () => {
    const { fetch, answer } = later()
    const { editor, view } = note({ linkTitle: fetch })
    paste(view, URL_)
    await answer('Hotel Lisboa')
    typeText(view, ' ok')
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa](${URL_}) ok\n`)
    editor.undo()
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa](${URL_})\n`)
    editor.undo()
    expect(editor.getMarkdown()).toBe(`Stay at ${URL_}\n`)
    editor.redo()
    expect(editor.getMarkdown()).toBe(`Stay at [Hotel Lisboa](${URL_})\n`)
  })

  it('keeps the address when there is no title (or it is the address)', async () => {
    const { fetch, answer } = later()
    const { editor, view } = note({ linkTitle: fetch })
    paste(view, URL_)
    await answer(null)
    expect(editor.getMarkdown()).toBe(`Stay at ${URL_}\n`)
    typeText(view, ' ')
    paste(view, 'https://example.org')
    await answer('  ')
    expect(editor.getMarkdown()).toBe(`Stay at ${URL_} https://example.org\n`)
  })

  it('works in a table cell', async () => {
    const fetch = vi.fn(async () => 'Hotel Lisboa')
    const { editor, view } = mount('| Day | Link |\n| --- | --- |\n| 1 | x |\n', { linkTitle: fetch })
    select(view, 'x')
    view.dispatch(view.state.tr.deleteSelection())
    paste(view, URL_)
    await flush()
    expect(editor.getMarkdown()).toBe(`| Day | Link |\n| --- | --- |\n| 1 | [Hotel Lisboa](${URL_}) |\n`)
  })

  it('stays plain text in code', async () => {
    const fetch = vi.fn(async () => 'Title')
    const { editor, view } = mount('```\nlet a\n```\n\nSee `code` here\n', { linkTitle: fetch })
    select(view, 'let a', { atEnd: true })
    paste(view, URL_)
    expect(editor.getMarkdown()).toBe(`\`\`\`\nlet a${URL_}\n\`\`\`\n\nSee \`code\` here\n`)
    // Inline code: pasted as usual (no title).
    select(view, 'ode', { collapse: true })
    paste(view, URL_)
    await flush()
    expect(fetch).not.toHaveBeenCalled()
    expect(view.state.doc.textContent).toContain(`c${URL_}ode`)
  })

  it('links selected text to the address, keeping the text', async () => {
    const fetch = vi.fn(async () => 'Title')
    const { editor, view } = mount('Hotel Lisboa\n', { linkTitle: fetch })
    select(view, 'Lisboa')
    paste(view, URL_)
    await flush()
    expect(fetch).not.toHaveBeenCalled()
    expect(editor.getMarkdown()).toBe(`Hotel [Lisboa](${URL_})\n`)
  })

  it('pastes other text as usual', async () => {
    const fetch = vi.fn(async () => 'Title')
    const { editor, view } = note({ linkTitle: fetch })
    expect(paste(view, `see ${URL_}`)).toBe(true) // ProseMirror's own paste
    await flush()
    expect(fetch).not.toHaveBeenCalled()
    expect(editor.getMarkdown()).toBe(`Stay at see ${URL_}\n`)
  })

  it('does nothing more when the setting is off', async () => {
    const fetch = vi.fn(async () => 'Title')
    const { editor, view } = note({ linkTitle: fetch, linkTitles: false })
    paste(view, URL_)
    await flush()
    expect(fetch).not.toHaveBeenCalled()
    expect(editor.getMarkdown()).toBe(`Stay at ${URL_}\n`)
    editor.setLinkTitles(true)
    select(view, 'Stay', { collapse: true })
    paste(view, 'https://example.org')
    await flush()
    expect(editor.getMarkdown()).toBe(`[Title](https://example.org)Stay at ${URL_}\n`)
  })

  it('names Google Maps places without asking for the page', async () => {
    const fetch = vi.fn(async () => 'Google Maps')
    const { editor, view } = note({ linkTitle: fetch })
    paste(view, MAPS)
    expect(editor.getMarkdown()).toBe(`Stay at [📍 Oludeniz Beach](${MAPS})\n`)
    editor.undo()
    expect(editor.getMarkdown()).toBe(`Stay at ${MAPS}\n`)

    // A Maps page without a place stays an address; a short link is asked for.
    const plain = 'https://www.google.com/maps/@36.55,29.11,15z'
    typeText(view, ' ')
    paste(view, plain)
    await flush()
    expect(fetch).not.toHaveBeenCalled()
    fetch.mockResolvedValueOnce('📍 Ölüdeniz')
    typeText(view, ' ')
    paste(view, 'https://maps.app.goo.gl/AbC123')
    await flush()
    expect(fetch).toHaveBeenCalledWith('https://maps.app.goo.gl/AbC123')
    expect(editor.getMarkdown()).toBe(`Stay at ${MAPS} ${plain} [📍 Ölüdeniz](https://maps.app.goo.gl/AbC123)\n`)
  })
})

describe('addresses', () => {
  it('recognises one pasted web address', () => {
    expect(pastedUrl(' https://example.com/a?b=c#d \n')).toBe('https://example.com/a?b=c#d')
    expect(pastedUrl('http://example.com')).toBe('http://example.com')
    expect(pastedUrl('example.com')).toBeNull()
    expect(pastedUrl('ftp://example.com')).toBeNull()
    expect(pastedUrl('https://example.com and more')).toBeNull()
    expect(pastedUrl('https://a.com\nhttps://b.com')).toBeNull()
    expect(pastedUrl('https://')).toBeNull()
  })

  it('finds the place in Google Maps addresses', () => {
    expect(mapsPlaceName(MAPS)).toBe('Oludeniz Beach')
    expect(mapsPlaceName('https://www.google.com/maps/place/Oludeniz+Beach/@36.5498,29.1179,15z/data=!3m1')).toBe('Oludeniz Beach')
    expect(mapsPlaceName('https://www.google.com/maps/place/%C3%96l%C3%BCdeniz/@36.55,29.11,15z')).toBe('Ölüdeniz')
    expect(mapsPlaceName('https://www.google.com/maps/search/pizza+near+Fethiye/@36.6,29.1,13z')).toBe('pizza near Fethiye')
    expect(mapsPlaceName('https://maps.google.com/?q=Eiffel+Tower')).toBe('Eiffel Tower')
    expect(mapsPlaceName('https://www.google.co.uk/maps?q=Big%20Ben')).toBe('Big Ben')
    expect(mapsPlaceName('https://www.google.com/maps/@36.55,29.11,15z')).toBeNull()
    expect(mapsPlaceName('https://maps.google.com/?q=36.55,29.11')).toBeNull()
    expect(mapsPlaceName('https://example.com/maps/place/Somewhere')).toBeNull()
    expect(mapsPlaceName('https://notgoogle.com/maps/place/Somewhere')).toBeNull()
    expect(isGoogleMaps('https://www.google.com/maps/@1,2,3z')).toBe(true)
    expect(isGoogleMaps('https://www.google.com/search?q=maps')).toBe(false)
  })

  it('tidies titles', () => {
    expect(tidyTitle('  a \n b ')).toBe('a b')
    expect(tidyTitle('   ')).toBeNull()
    expect(tidyTitle(null)).toBeNull()
    const long = tidyTitle('x'.repeat(300))!
    expect([...long]).toHaveLength(120)
    expect(long.endsWith('…')).toBe(true)
  })
})
