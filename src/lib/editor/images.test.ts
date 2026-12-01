import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { NodeSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import { mount, stubLayout, typeText, unmountAll } from './test-utils'

beforeEach(stubLayout)
afterEach(unmountAll)

function imagePos(view: EditorView): number {
  let pos = -1
  view.state.doc.descendants((n, p) => {
    if (pos === -1 && n.type.name === 'image') pos = p
  })
  return pos
}

/** The picture's parts, with the picture `shown` px wide on screen and `room` px of text width. */
function parts(element: HTMLElement, shown = 200, room = 0) {
  const wrap = element.querySelector('.note-image-wrap') as HTMLElement
  const img = wrap.querySelector('img.note-image') as HTMLImageElement
  img.getBoundingClientRect = () => ({ width: shown }) as DOMRect
  if (room) Object.defineProperty(wrap.parentElement!, 'clientWidth', { value: room, configurable: true })
  const [left, right] = [...wrap.querySelectorAll('.note-image-handle')] as HTMLElement[]
  return { wrap, img, left, right }
}

const pointer = (el: HTMLElement, type: string, clientX: number) =>
  el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: 'mouse', button: 0, clientX }))

function drag(handle: HTMLElement, dx: number) {
  pointer(handle, 'pointerdown', 100)
  pointer(handle, 'pointermove', 100 + dx / 2)
  pointer(handle, 'pointermove', 100 + dx)
  pointer(handle, 'pointerup', 100 + dx)
}

describe('resizing pictures', () => {
  it('shows the picture through resolveImage, with its saved width', () => {
    const { element, editor } = mount('![Cat|300](_attachments/cat.png)\n', { resolveImage: (src) => `asset://notes/${src}` })
    const { img, left, right } = parts(element)
    expect(img.getAttribute('src')).toBe('asset://notes/_attachments/cat.png')
    expect(img.getAttribute('alt')).toBe('Cat')
    expect(img.style.width).toBe('300px')
    expect(left.classList.contains('is-left') && right.classList.contains('is-right')).toBe(true)
    expect(editor.getMarkdown()).toBe('![Cat|300](_attachments/cat.png)\n')
  })

  it('setImageWidth sets and removes the width, one undo step each', () => {
    const { element, editor, tiptap, view } = mount('A ![Cat](cat.png) B\n')
    const { img } = parts(element)
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, imagePos(view))))
    expect(tiptap.commands.setImageWidth(250)).toBe(true)
    expect(editor.getMarkdown()).toBe('A ![Cat|250](cat.png) B\n')
    expect(img.style.width).toBe('250px')
    expect(view.state.selection).toBeInstanceOf(NodeSelection) // still selected
    expect(tiptap.commands.setImageWidth(null)).toBe(true)
    expect(editor.getMarkdown()).toBe('A ![Cat](cat.png) B\n')
    expect(img.style.width).toBe('')
    editor.undo()
    expect(editor.getMarkdown()).toBe('A ![Cat|250](cat.png) B\n')
    editor.undo()
    expect(editor.getMarkdown()).toBe('A ![Cat](cat.png) B\n')
    // Not a picture, or not a usable width: nothing happens.
    expect(tiptap.commands.setImageWidth(300, 0)).toBe(false)
    expect(tiptap.commands.setImageWidth(-3, imagePos(view))).toBe(false)
  })

  it('the width is an ordinary attribute too', () => {
    const { editor, tiptap, view } = mount('![Cat](cat.png)\n')
    view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, imagePos(view))))
    tiptap.commands.updateAttributes('image', { width: 180 })
    expect(editor.getMarkdown()).toBe('![Cat|180](cat.png)\n')
  })

  it('dragging the bottom-right handle changes the width; letting go is one undo step', () => {
    const { element, editor, onChange } = mount('Some text\n\n![Cat](cat.png)\n')
    const { img, right } = parts(element, 200)
    pointer(right, 'pointerdown', 100)
    pointer(right, 'pointermove', 160)
    expect(img.style.width).toBe('260px') // live
    expect(onChange).not.toHaveBeenCalled() // saved only when letting go
    pointer(right, 'pointerup', 160)
    expect(editor.getMarkdown()).toBe('Some text\n\n![Cat|260](cat.png)\n')
    expect(img.style.width).toBe('260px')
    editor.undo()
    expect(editor.getMarkdown()).toBe('Some text\n\n![Cat](cat.png)\n')
    expect(img.style.width).toBe('')
  })

  it('the bottom-left handle grows the picture when dragged to the left', () => {
    const { element, editor } = mount('![Cat](cat.png)\n')
    drag(parts(element, 200).left, -50)
    expect(editor.getMarkdown()).toBe('![Cat|250](cat.png)\n')
  })

  it('keeps between 48 px and the width of the text', () => {
    const { element, editor } = mount('![Cat|300](cat.png)\n')
    drag(parts(element, 300).right, -1000)
    expect(editor.getMarkdown()).toBe('![Cat|48](cat.png)\n')
    drag(parts(element, 48, 640).right, 5000)
    expect(editor.getMarkdown()).toBe('![Cat|640](cat.png)\n')
  })

  it('double-clicking a handle goes back to the picture’s own size', () => {
    const { element, editor, view } = mount('![Cat|300](cat.png)\n')
    const { right, img } = parts(element)
    for (let i = 0; i < 2; i++) {
      pointer(right, 'pointerdown', 100)
      pointer(right, 'pointerup', 100)
    }
    expect(editor.getMarkdown()).toBe('![Cat](cat.png)\n')
    expect(img.style.width).toBe('')
    expect(view.state.selection).toBeInstanceOf(NodeSelection)
    editor.undo()
    expect(editor.getMarkdown()).toBe('![Cat|300](cat.png)\n')
  })

  it('a single click on a handle just selects the picture', () => {
    const { element, editor, view } = mount('Text ![Cat|300](cat.png)\n')
    const { right } = parts(element)
    pointer(right, 'pointerdown', 100)
    pointer(right, 'pointerup', 101)
    expect(view.state.selection).toBeInstanceOf(NodeSelection)
    expect(editor.getMarkdown()).toBe('Text ![Cat|300](cat.png)\n')
  })

  it('does nothing in a note that cannot be edited', () => {
    const { element, editor, onChange } = mount('![Cat](cat.png)\n')
    editor.setEditable(false)
    const { right, img } = parts(element, 200)
    drag(right, 80)
    expect(img.style.width).toBe('')
    expect(onChange).not.toHaveBeenCalled()
    expect(editor.getMarkdown()).toBe('![Cat](cat.png)\n')
    // The stylesheet hides the handles there.
    expect(element.querySelector('.notter-editor')!.getAttribute('contenteditable')).toBe('false')
  })

  it('a cancelled drag (e.g. the system took the touch) changes nothing', () => {
    const { element, editor } = mount('![Cat](cat.png)\n')
    const { right, img } = parts(element, 200)
    pointer(right, 'pointerdown', 100)
    pointer(right, 'pointermove', 180)
    pointer(right, 'pointercancel', 180)
    expect(img.style.width).toBe('')
    expect(editor.getMarkdown()).toBe('![Cat](cat.png)\n')
  })

  it('sketches resize the same way and keep their width when edited again', () => {
    const { element, editor } = mount('A ![Sketch](../_attachments/a.svg) B\n')
    drag(parts(element, 400).right, -100)
    expect(editor.getMarkdown()).toBe('A ![Sketch|300](../_attachments/a.svg) B\n')
    expect(editor.replaceImage('../_attachments/a.svg', '../_attachments/b.svg')).toBe(true)
    expect(editor.getMarkdown()).toBe('A ![Sketch|300](../_attachments/b.svg) B\n')
  })

  it('typing the Markdown of a sized picture makes one', () => {
    const { editor, view } = mount('\n')
    typeText(view, 'See ![Cat|120](cat.png)')
    expect(editor.getMarkdown()).toBe('See ![Cat|120](cat.png)\n')
  })

  it('HTML pictures (pasted or copied) keep a pixel width, nothing else', () => {
    const { editor, tiptap } = mount('\n')
    tiptap.commands.insertContent('<img src="a.png" alt="A" width="120" height="90"><img src="b.png" width="50%">')
    expect(editor.getMarkdown()).toBe('![A|120](a.png)![](b.png)\n')
  })
})
