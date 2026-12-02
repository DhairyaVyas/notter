// Pictures in a note (also sketches, which are SVG pictures): shown through
// `resolveImage` (the file keeps its own src), and resized by dragging.
// `resolveImage` may answer later (a promise): pictures of locked notes are
// decrypted in memory first.
//
// - Hovering or selecting a picture shows a handle at its bottom corners.
//   Dragging one changes the width live (the height follows), between 48 px
//   and the width of the text. Letting go is one undo step that saves the
//   width in the note: "![Cat|300](…)" (markdown/imagesize.ts).
// - Double-clicking (or double-tapping) a handle goes back to the picture's
//   own size.
// - Pointer events, so a mouse, a pen and a finger all work. No handles when
//   the note can't be edited.

import { nodeInputRule, type Attribute } from '@tiptap/core'
import { Image, inputRegex, type ImageOptions } from '@tiptap/extension-image'
import { closeHistory } from '@tiptap/pm/history'
import type { Node as PMNode } from '@tiptap/pm/model'
import { NodeSelection } from '@tiptap/pm/state'
import { imageWidth, MIN_IMAGE_WIDTH, splitImageSize } from './markdown/imagesize'

declare module '@tiptap/core' {
  interface Commands<ReturnType> {
    notterImage: {
      /** Sets the width (px) of the selected picture, or the one at `pos`. null: back to its own size. */
      setImageWidth: (width: number | null, pos?: number) => ReturnType
    }
  }
}

/** Two taps on a handle within this time (ms) are a double tap. */
const DOUBLE_TAP = 400
/** Moving less than this (px) is a tap, not a drag. */
const TAP_SLOP = 3

type Side = 'left' | 'right'

/** The address to show a picture from: right away, or once it's ready ('' = nothing to show). */
export type ResolveImage = (src: string) => string | Promise<string>

export const NotterImage = Image.extend<ImageOptions & { resolveImage: ResolveImage }>({
  addOptions() {
    return { ...this.parent!(), resolveImage: (src: string) => src }
  },
  addAttributes() {
    const attrs: Record<string, Attribute> = { ...this.parent?.() }
    // Only the width is kept (the picture keeps its shape); it's a whole number of px.
    delete attrs.height
    attrs.width = {
      default: null,
      parseHTML: (el) => imageWidth(el.getAttribute('width')),
      renderHTML: (a) => (imageWidth(a.width) ? { width: imageWidth(a.width) } : {}),
    }
    return attrs
  },
  addCommands() {
    return {
      ...this.parent?.(),
      setImageWidth:
        (width, pos) =>
        ({ tr, dispatch }) => {
          const at = pos ?? (tr.selection instanceof NodeSelection ? tr.selection.from : -1)
          const node = at >= 0 ? tr.doc.nodeAt(at) : null
          if (!node || node.type.name !== this.name) return false
          const w = width === null ? null : imageWidth(width)
          if (width !== null && w === null) return false
          if (dispatch && imageWidth(node.attrs.width) !== w) {
            const selected = tr.selection instanceof NodeSelection && tr.selection.from === at
            closeHistory(tr) // its own undo step, even right after typing
            tr.setNodeMarkup(at, undefined, { ...node.attrs, width: w })
            // Replacing the picture could drop its selection.
            if (selected) tr.setSelection(NodeSelection.create(tr.doc, at))
          }
          return true
        },
    }
  },
  addInputRules() {
    // Typing "![Cat|300](cat.png)" makes a picture 300 px wide.
    return [
      nodeInputRule({
        find: inputRegex,
        type: this.type,
        getAttributes: ([, , alt, src, title]) => {
          const { label, width } = splitImageSize(alt ?? '')
          return { src, alt: label || null, title, width }
        },
      }),
    ]
  },
  addNodeView() {
    const resolve = this.options.resolveImage
    return ({ node: initial, getPos, editor }) => {
      const wrap = document.createElement('span')
      wrap.className = 'note-image-wrap'
      wrap.contentEditable = 'false'
      const img = document.createElement('img')
      img.className = 'note-image'
      wrap.append(img)

      let current = initial
      /** The src the picture shows (or waits for), as written in the note. */
      let shown: string | null = null
      const show = (src: string) => {
        if (img.getAttribute('src') !== src) img.setAttribute('src', src)
      }
      const apply = (node: PMNode) => {
        current = node
        const raw = String(node.attrs.src ?? '')
        const src = resolve(raw)
        if (typeof src === 'string') {
          shown = raw
          show(src)
        } else if (raw !== shown) {
          shown = raw
          img.removeAttribute('src')
          void src.then(
            (url) => shown === raw && show(url),
            () => shown === raw && img.removeAttribute('src'),
          )
        }
        for (const name of ['alt', 'title'] as const) {
          if (node.attrs[name]) img.setAttribute(name, String(node.attrs[name]))
          else img.removeAttribute(name)
        }
        const width = imageWidth(node.attrs.width)
        img.style.width = width ? `${width}px` : ''
      }
      apply(initial)

      // ---- resizing

      let drag: { id: number; side: Side; handle: HTMLElement; x: number; start: number; min: number; max: number; width: number; moved: boolean } | null = null
      let lastTap = 0

      /** The width the text has where the picture is (its line's content box). */
      const textWidth = () => {
        const block = wrap.parentElement
        if (!block) return Infinity
        const style = getComputedStyle(block)
        const w = Math.floor(block.clientWidth - (parseFloat(style.paddingLeft) || 0) - (parseFloat(style.paddingRight) || 0))
        return w > 0 ? w : Infinity
      }

      const commit = (width: number | null) => {
        const pos = getPos()
        if (typeof pos !== 'number') return
        editor.chain().setImageWidth(width, pos).setNodeSelection(pos).run()
      }

      const end = (e: PointerEvent, cancelled: boolean) => {
        if (!drag || e.pointerId !== drag.id) return
        const d = drag
        drag = null
        wrap.classList.remove('is-resizing')
        if (d.handle.hasPointerCapture?.(e.pointerId)) d.handle.releasePointerCapture(e.pointerId)
        apply(current) // the live width; the saved one comes back with the update
        if (cancelled || !editor.isEditable) return
        if (d.moved) {
          lastTap = 0
          commit(d.width)
          return
        }
        // A tap selects the picture; a second one right after: back to its own size.
        const now = Date.now()
        if (now - lastTap < DOUBLE_TAP) {
          lastTap = 0
          commit(null)
        } else {
          lastTap = now
          const pos = getPos()
          if (typeof pos === 'number') editor.commands.setNodeSelection(pos)
        }
      }

      const handleFor = (side: Side) => {
        const handle = document.createElement('span')
        handle.className = `note-image-handle is-${side}`
        handle.setAttribute('aria-hidden', 'true')
        handle.title = 'Drag to resize. Double-click: original size'
        handle.addEventListener('pointerdown', (e) => {
          if (!editor.isEditable || drag || (e.pointerType === 'mouse' && e.button !== 0)) return
          e.preventDefault()
          e.stopPropagation()
          const start = img.getBoundingClientRect().width || img.naturalWidth || MIN_IMAGE_WIDTH
          const max = Math.max(textWidth(), MIN_IMAGE_WIDTH)
          drag = { id: e.pointerId, side, handle, x: e.clientX, start, min: Math.min(MIN_IMAGE_WIDTH, start), max, width: start, moved: false }
          handle.setPointerCapture?.(e.pointerId)
          wrap.classList.add('is-resizing')
        })
        handle.addEventListener('pointermove', (e) => {
          if (!drag || e.pointerId !== drag.id) return
          e.preventDefault()
          const dx = e.clientX - drag.x
          if (Math.abs(dx) >= TAP_SLOP) drag.moved = true
          if (!drag.moved) return
          // The left handle grows the picture when dragged to the left.
          const wanted = drag.side === 'right' ? drag.start + dx : drag.start - dx
          drag.width = Math.round(Math.min(drag.max, Math.max(drag.min, wanted)))
          img.style.width = `${drag.width}px`
        })
        handle.addEventListener('pointerup', (e) => end(e, false))
        handle.addEventListener('pointercancel', (e) => end(e, true))
        handle.addEventListener('lostpointercapture', (e) => end(e, true))
        wrap.append(handle)
      }
      handleFor('left')
      handleFor('right')
      // Never drag the picture away while resizing it.
      wrap.addEventListener('dragstart', (e) => {
        if (drag) e.preventDefault()
      })

      return {
        dom: wrap,
        update: (node: PMNode) => {
          if (node.type !== initial.type) return false
          if (!drag) apply(node)
          else current = node
          return true
        },
        // The handles are ours: the editor doesn't select text or start a drag from them.
        stopEvent: (event: Event) => event.target instanceof Element && event.target.classList.contains('note-image-handle'),
        destroy: () => {
          drag = null
        },
      }
    }
  },
})
