// Formulas, diagrams and sketches in the editor (jsdom): drawn with
// decorations only, so viewing a note never changes its Markdown.

import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import { NodeSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import type { DiagramRenderer, FormulaRenderer, VisualHost } from './index'
import { DIAGRAM_TEMPLATE } from './slash'
import { flush, key, mount, select, stubLayout, typeText, unmountAll } from './test-utils'

beforeAll(stubLayout)
afterEach(unmountAll)

const formulas: FormulaRenderer = {
  render: (tex, display) => (tex.includes('\\bad') ? { error: 'Undefined control sequence' } : { html: `<b class="${display ? 'D' : 'I'}">${tex}</b>` }),
}
const diagrams: DiagramRenderer = {
  cached: (source) => (source.includes('oops') ? { error: 'There’s a mistake on line 1 of this diagram.' } : { svg: `<svg xmlns="http://www.w3.org/2000/svg"><text>${source}</text></svg>`, width: 100, height: 50 }),
  render: (source) => Promise.resolve(diagrams.cached(source)!),
}

function host(o: Partial<VisualHost> = {}): VisualHost {
  return { formulas: () => formulas, diagrams: () => diagrams, ...o }
}

/** What TipTap does when the editor gets the focus (jsdom has no real focus). */
const focus = (view: EditorView) => view.dispatch(view.state.tr.setMeta('focus', {}))

const shown = (el: HTMLElement) => [...el.querySelectorAll('.notter-formula')].map((e) => e.textContent)

describe('formulas', () => {
  it('are drawn when the caret is elsewhere, and the Markdown never changes', () => {
    const md = 'Area $\\pi r^2$ and $$E = mc^2$$ but $5 and $10 stay money.\n'
    const { element, editor, onChange } = mount(md, { visuals: host() })
    expect(shown(element)).toEqual(['\\pi r^2', 'E = mc^2'])
    expect(element.querySelector('.notter-formula.is-display')).not.toBeNull()
    // The source is still there, hidden.
    expect(element.querySelectorAll('.notter-formula-src.is-rendered')).toHaveLength(2)
    expect(editor.getMarkdown()).toBe(md)
    expect(onChange).not.toHaveBeenCalled()
  })

  it('show their source while the caret is in them', () => {
    const { element, view } = mount('Area $\\pi r^2$ here\n', { visuals: host() })
    select(view, 'r^2', { collapse: true })
    expect(shown(element)).toEqual(['\\pi r^2']) // not focused: still drawn
    focus(view)
    expect(shown(element)).toEqual([])
    expect(element.querySelector('.notter-formula-src:not(.is-rendered)')?.textContent).toBe('$\\pi r^2$')
    select(view, 'here', { collapse: true })
    expect(shown(element)).toEqual(['\\pi r^2'])
  })

  it('show mistakes in red with the reason', () => {
    const { element } = mount('See $\\bad{x}$\n', { visuals: host() })
    const el = element.querySelector('.notter-formula.is-error') as HTMLElement
    expect(el.textContent).toBe('$\\bad{x}$')
    expect(el.title).toContain('Undefined control sequence')
  })

  it('stay text in code and links', () => {
    const { element } = mount('Use `$x$` or [$y$](https://e.com)\n', { visuals: host() })
    expect(shown(element)).toEqual([])
  })

  it('stay as typed without the add-on, with a one-time hint', () => {
    const openAddons = vi.fn()
    const dismissHint = vi.fn()
    const { element, editor } = mount('A $x$ and $y$\n\n$$\nz\n$$\n', {
      visuals: host({ formulas: () => null, hint: () => true, openAddons, dismissHint }),
    })
    expect(shown(element)).toEqual([])
    expect(element.querySelectorAll('.notter-addon-hint')).toHaveLength(1)
    ;(element.querySelector('.notter-addon-hint-open') as HTMLElement).click()
    expect(openAddons).toHaveBeenCalledWith('formulas')
    ;(element.querySelector('.notter-addon-hint-close') as HTMLElement).click()
    expect(dismissHint).toHaveBeenCalledWith('formulas')
    expect(editor.getMarkdown()).toBe('A $x$ and $y$\n\n$$\nz\n$$\n')
  })

  it('appear once the add-on is ready (refreshVisuals)', () => {
    let ready = false
    const { element, editor } = mount('A $x$\n', { visuals: host({ formulas: () => (ready ? formulas : null) }) })
    expect(shown(element)).toEqual([])
    ready = true
    editor.refreshVisuals()
    expect(shown(element)).toEqual(['x'])
  })
})

describe('formula blocks', () => {
  it('show only the formula until clicked into', () => {
    const md = 'Before\n\n$$\na^2 + b^2 = c^2\n$$\n\nAfter\n'
    const { element, view, editor } = mount(md, { visuals: host() })
    const pre = element.querySelector('pre.math-block-source') as HTMLElement
    expect(pre.classList.contains('is-rendered')).toBe(true)
    expect(element.querySelector('.notter-math-block b')?.textContent).toBe('a^2 + b^2 = c^2')
    // Caret in the block: the source shows, with the formula under it.
    focus(view)
    select(view, 'b^2', { collapse: true })
    expect(pre.classList.contains('is-rendered')).toBe(false)
    expect(element.querySelector('.notter-math-block.is-preview')).not.toBeNull()
    expect(editor.getMarkdown()).toBe(md)
  })

  it('come from "$$" + Enter, take Enter as a new line, and are left with Enter on an empty line', () => {
    const { view, editor } = mount('Intro\n', { visuals: host() })
    select(view, 'Intro', { atEnd: true })
    key(view, { key: 'Enter' })
    typeText(view, '$$')
    expect(key(view, { key: 'Enter' })).toBe(true)
    typeText(view, 'x = 1')
    // Enter in a code-like block adds a line (TipTap's own Enter)...
    view.dispatch(view.state.tr.insertText('\n'))
    // ...and Enter on that empty last line leaves the block.
    expect(key(view, { key: 'Enter' })).toBe(true)
    typeText(view, 'Done')
    expect(editor.getMarkdown()).toBe('Intro\n\n$$\nx = 1\n$$\n\nDone\n')
  })

  it('/formula makes one', async () => {
    const { view, editor } = mount('Title\n', { visuals: host() })
    select(view, 'Title', { atEnd: true })
    key(view, { key: 'Enter' })
    expect(editor.runSlash('formula')).toBe(true)
    typeText(view, '\\sqrt{2}')
    await flush()
    expect(editor.getMarkdown()).toBe('Title\n\n$$\n\\sqrt{2}\n$$\n')
  })
})

describe('diagrams', () => {
  const md = '```mermaid\nflowchart TD\n  A --> B\n```\n\nText\n'

  it('show only the picture until clicked into', () => {
    const { element, view, editor } = mount(md, { visuals: host() })
    const pre = element.querySelector('pre') as HTMLElement
    expect(pre.classList.contains('is-rendered')).toBe(true)
    const img = element.querySelector('.notter-diagram img') as HTMLImageElement
    expect(img.src.startsWith('data:image/svg+xml')).toBe(true)
    focus(view)
    select(view, 'A --> B', { collapse: true })
    expect(pre.classList.contains('is-rendered')).toBe(false)
    expect(element.querySelector('.notter-diagram.is-preview img')).not.toBeNull()
    expect(editor.getMarkdown()).toBe(md)
  })

  it('explain mistakes in plain words', () => {
    const { element } = mount('```mermaid\noops\n```\n', { visuals: host() })
    expect(element.querySelector('.notter-diagram-error')?.textContent).toContain('mistake on line 1')
  })

  it('are drawn when the renderer has no answer yet', async () => {
    const render = vi.fn((source: string) => Promise.resolve({ svg: `<svg>${source}</svg>`, width: 10, height: 10 }))
    const { element } = mount(md, { visuals: host({ diagrams: () => ({ cached: () => undefined, render }) }) })
    expect(element.querySelector('.notter-diagram-wait')).not.toBeNull()
    await new Promise((r) => setTimeout(r, 10))
    expect(render).toHaveBeenCalledWith('flowchart TD\n  A --> B')
    expect(element.querySelector('.notter-diagram img')).not.toBeNull()
  })

  it('stay code without the add-on, with a hint', () => {
    const { element } = mount(md, { visuals: host({ diagrams: () => null, hint: (k) => k === 'diagrams' }) })
    expect(element.querySelector('pre')?.classList.contains('is-rendered')).toBe(false)
    expect(element.querySelector('.notter-addon-hint')?.textContent).toContain('Show diagrams')
  })

  it('/diagram starts from a small flowchart', () => {
    const { view, editor } = mount('Title\n', { visuals: host() })
    select(view, 'Title', { atEnd: true })
    key(view, { key: 'Enter' })
    expect(editor.runSlash('diagram')).toBe(true)
    expect(editor.getMarkdown()).toBe(`Title\n\n\`\`\`mermaid\n${DIAGRAM_TEMPLATE}\n\`\`\`\n`)
  })
})

describe('sketches', () => {
  it('/sketch asks the app for a drawing, which goes in as a picture called "Sketch"', () => {
    const onSketchRequest = vi.fn()
    const { view, editor } = mount('Title\n', { onSketchRequest })
    select(view, 'Title', { atEnd: true })
    expect(editor.runSlash('sketch')).toBe(true)
    expect(onSketchRequest).toHaveBeenCalled()
    editor.insertImage('../_attachments/a.svg', 'Sketch')
    expect(editor.getMarkdown()).toBe('Title![Sketch](../_attachments/a.svg)\n')
  })

  it('without the app hook there is no /sketch', () => {
    const { editor } = mount('Title\n')
    expect(editor.runSlash('sketch')).toBe(false)
  })

  it('an edited sketch replaces the old picture (a new file each time)', () => {
    const { view, editor } = mount('A ![Sketch](../_attachments/a.svg) B\n')
    expect(editor.replaceImage('../_attachments/a.svg', '../_attachments/b.svg')).toBe(true)
    expect(editor.getMarkdown()).toBe('A ![Sketch](../_attachments/b.svg) B\n')
    expect(view.state.selection).toBeInstanceOf(NodeSelection)
    expect(editor.replaceImage('../_attachments/gone.svg', 'x.svg')).toBe(false)
  })

  it('selecting an SVG picture offers "Edit Sketch"', () => {
    const onSketchEdit = vi.fn()
    const { view } = mount('A ![Sketch](../_attachments/a.svg) B\n', { onSketchEdit })
    let pos = -1
    view.state.doc.descendants((n, p) => {
      if (n.type.name === 'image') pos = p
    })
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)))
    const button = document.querySelector('.notter-sketch-edit') as HTMLButtonElement
    expect(button?.textContent).toBe('Edit Sketch')
    button.click()
    expect(onSketchEdit).toHaveBeenCalledWith('../_attachments/a.svg')
  })

  it('other pictures get no "Edit Sketch"', () => {
    const { view } = mount('A ![p](../_attachments/a.png) B\n', { onSketchEdit: vi.fn() })
    let pos = -1
    view.state.doc.descendants((n, p) => {
      if (n.type.name === 'image') pos = p
    })
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)))
    expect(document.querySelector('.notter-sketch-edit')).toBeNull()
  })
})
