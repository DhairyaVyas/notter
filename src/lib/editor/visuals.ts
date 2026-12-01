// Formulas, diagrams and sketches in the editor.
//
// - Formulas: "$…$" / "$$…$$" in text and "$$" blocks (formula-scan.ts).
//   With the Formulas add-on (KaTeX) they are drawn by decoration widgets;
//   the source is hidden until the caret is in it, then shown for editing.
// - Diagrams: code blocks with the language "mermaid". With the Diagrams add-on
//   the picture is drawn under the code while the caret is in the block, and
//   instead of it otherwise (click the picture to edit). Drawn lazily (when
//   scrolled into view), cached by source.
// - Without an add-on the text stays as typed, plus a small one-time hint.
//
// Decorations only: the document, and so the Markdown file, never changes
// just from viewing. The renderers come from the app (`VisualHost`); after
// they change (add-on installed or removed, theme switched) call
// refreshVisuals().
//
// Also here: the "Edit Sketch" button on a selected SVG picture.

import type { Mark, Node as PMNode } from '@tiptap/pm/model'
import { NodeSelection, Plugin, PluginKey, Selection, TextSelection, type EditorState } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { scanFormulas } from './formula-scan'
import { BREAK, OBJECT } from './linkscan'

export type FormulaResult = { html: string } | { error: string }
export type DiagramResult = { svg: string; width: number; height: number } | { error: string }

export interface FormulaRenderer {
  /** HTML of the formula (synchronous; cache inside if it's slow). */
  render(tex: string, display: boolean): FormulaResult
}

export interface DiagramRenderer {
  /** The result for this source if it's already known. */
  cached(source: string): DiagramResult | undefined
  render(source: string): Promise<DiagramResult>
}

export type VisualKind = 'formulas' | 'diagrams'

export interface VisualHost {
  /** The formula renderer, or null (not installed, or still loading: call refreshVisuals() when it's ready). */
  formulas(): FormulaRenderer | null
  diagrams(): DiagramRenderer | null
  /** Show the "add-on" hint for this kind next to the first formula / diagram. */
  hint?(kind: VisualKind): boolean
  /** The hint was clicked: open Settings → Add-ons. */
  openAddons?(kind: VisualKind): void
  /** The hint's × was clicked. */
  dismissHint?(kind: VisualKind): void
}

type Item =
  | { kind: 'formula'; from: number; to: number; tex: string; display: boolean }
  | { kind: 'math' | 'diagram'; pos: number; end: number; source: string }

interface VisualState {
  items: Item[]
  /** Bumped by refreshVisuals(): widgets are drawn again. */
  gen: number
  /** The editor has the focus: only then does the caret open a formula or diagram for editing. */
  focused: boolean
}

export const visualsKey = new PluginKey<VisualState>('notterVisuals')

/** Code blocks drawn as diagrams. */
export const isDiagramBlock = (node: PMNode) =>
  node.type.name === 'codeBlock' && /^mermaid\b/i.test(String(node.attrs.language ?? '').trim())

// --------------------------------------------------------- finding them

interface Found {
  from: number
  to: number
  tex: string
  display: boolean
}

const blockFormulas = new WeakMap<PMNode, Found[]>()

/** Formulas in a textblock (offsets in its content). Code and links don't count. */
export function formulasIn(block: PMNode): Found[] {
  let found = blockFormulas.get(block)
  if (found) return found
  let text = ''
  const segments: { from: number; to: number; marks: readonly Mark[] }[] = []
  block.forEach((child, offset) => {
    if (child.isText) {
      const t = child.text!
      if (child.marks.some((m) => m.type.name === 'code' || m.type.name === 'link')) text += BREAK.repeat(t.length)
      else {
        segments.push({ from: offset, to: offset + t.length, marks: child.marks })
        text += t
      }
    } else text += child.type.name === 'hardBreak' ? '\n' : OBJECT.repeat(child.nodeSize)
  })
  found = text.includes('$')
    ? scanFormulas(text).filter((f) => {
        // One formatting throughout (e.g. not half bold), as Markdown would write it.
        let first: readonly Mark[] | null = null
        for (const s of segments) {
          if (s.to <= f.from || s.from >= f.to) continue
          if (first === null) first = s.marks
          else if (!sameMarks(first, s.marks)) return false
        }
        return true
      })
    : []
  blockFormulas.set(block, found)
  return found
}

const sameMarks = (a: readonly Mark[], b: readonly Mark[]) => a.length === b.length && a.every((m, i) => m.eq(b[i]))

function findItems(doc: PMNode): Item[] {
  const items: Item[] = []
  doc.descendants((node, pos) => {
    if (node.type.name === 'mathBlock') {
      items.push({ kind: 'math', pos, end: pos + node.nodeSize, source: node.textContent })
      return false
    }
    if (isDiagramBlock(node)) {
      items.push({ kind: 'diagram', pos, end: pos + node.nodeSize, source: node.textContent })
      return false
    }
    if (!node.isTextblock) return true
    if (node.type.spec.code) return false
    for (const f of formulasIn(node)) items.push({ kind: 'formula', from: pos + 1 + f.from, to: pos + 1 + f.to, tex: f.tex, display: f.display })
    return false
  })
  return items
}

/** The caret (or selection) is in this item: show its source. */
function isEditing(item: Item, state: EditorState): boolean {
  const { from, to } = state.selection
  if (item.kind === 'formula') return from <= item.to && to >= item.from
  const start = item.pos + 1
  const end = item.end - 1
  return (from >= start && from <= end) || (to >= start && to <= end)
}

// ------------------------------------------------------------- drawing

/** Clicks and taps on a drawn formula or diagram are handled by the widget, not the editor. */
const ownEvents = () => true

const DELIMS = (item: Item) => (item.kind === 'formula' ? (item.display ? 2 : 1) : 0)

function formulaWidget(item: Extract<Item, { kind: 'formula' }>, result: FormulaResult) {
  return (view: EditorView, getPos: () => number | undefined) => {
    const el = document.createElement('span')
    el.className = item.display ? 'notter-formula is-display' : 'notter-formula'
    el.setAttribute('contenteditable', 'false')
    fillFormula(el, result, item.display ? `$$${item.tex}$$` : `$${item.tex}$`)
    el.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !view.editable) return
      e.preventDefault()
      const at = getPos()
      if (at === undefined) return
      // The caret goes just before the closing "$".
      placeCaret(view, at + (item.to - item.from) - DELIMS(item))
    })
    return el
  }
}

function fillFormula(el: HTMLElement, result: FormulaResult, source: string) {
  if ('html' in result) el.innerHTML = result.html
  else {
    el.classList.add('is-error')
    el.textContent = source
    el.title = `This formula has a mistake: ${result.error}`
  }
}

/** A drawn block (formula or diagram), after its source block. */
function blockWidget(item: Extract<Item, { kind: 'math' | 'diagram' }>, host: VisualHost, preview: boolean, lastDrawn: Map<number, string>) {
  return (view: EditorView, getPos: () => number | undefined) => {
    const el = document.createElement('div')
    el.className = `notter-visual ${item.kind === 'math' ? 'notter-math-block' : 'notter-diagram'}${preview ? ' is-preview' : ''}`
    el.setAttribute('contenteditable', 'false')
    if (!preview) el.title = item.kind === 'math' ? 'Click to edit the formula' : 'Click to edit the diagram'
    el.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !view.editable || preview) return
      e.preventDefault()
      const at = getPos()
      if (at !== undefined) placeCaret(view, at - 1) // end of the block's text
    })
    if (item.kind === 'math') {
      const r = host.formulas()
      if (!item.source.trim()) el.classList.add('is-empty')
      else if (r) fillFormula(el, r.render(item.source, true), item.source)
      return el
    }
    const r = host.diagrams()
    if (!r) return el
    const blockStart = item.pos
    const show = (res: DiagramResult) => {
      el.classList.remove('is-loading')
      el.replaceChildren()
      if ('svg' in res) {
        const img = document.createElement('img')
        img.alt = 'Diagram'
        img.draggable = false
        img.src = svgDataUrl(res.svg)
        if (res.width) img.width = res.width
        if (res.height) img.height = res.height
        el.appendChild(img)
        lastDrawn.set(blockStart, img.src)
      } else {
        const msg = document.createElement('div')
        msg.className = 'notter-diagram-error'
        msg.textContent = res.error
        el.appendChild(msg)
      }
    }
    if (!item.source.trim()) {
      el.classList.add('is-empty')
      return el
    }
    const known = r.cached(item.source)
    if (known) {
      show(known)
      return el
    }
    // While it's drawn: the previous picture of this block (typing in it), or a note.
    el.classList.add('is-loading')
    const previous = lastDrawn.get(blockStart)
    if (previous) {
      const img = document.createElement('img')
      img.alt = ''
      img.src = previous
      el.appendChild(img)
    } else {
      const wait = document.createElement('div')
      wait.className = 'notter-diagram-wait'
      wait.textContent = 'Drawing the diagram…'
      el.appendChild(wait)
    }
    // Typing in the block: wait for a pause before drawing.
    setTimeout(
      () =>
        whenVisible(el, () => {
          void r.render(item.source).then(show, (e) => show({ error: `Couldn’t draw this diagram: ${e}` }))
        }),
      preview ? 350 : 0,
    )
    return el
  }
}

const svgDataUrl = (svg: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`

// Draw diagrams only once they're (nearly) on screen.
let observer: IntersectionObserver | null = null
const pending = new Map<Element, () => void>()
function whenVisible(el: Element, run: () => void) {
  if (!el.isConnected) return // replaced meanwhile (typing)
  if (typeof IntersectionObserver === 'undefined') return run()
  // Forget pictures that left the page before they were drawn.
  for (const old of pending.keys()) {
    if (!old.isConnected) {
      observer?.unobserve(old)
      pending.delete(old)
    }
  }
  observer ??= new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue
        observer!.unobserve(e.target)
        const f = pending.get(e.target)
        pending.delete(e.target)
        f?.()
      }
    },
    { rootMargin: '300px 0px' },
  )
  pending.set(el, run)
  observer.observe(el)
}

function hintWidget(kind: VisualKind, host: VisualHost, block: boolean, refresh: () => void) {
  return () => {
    const el = document.createElement(block ? 'div' : 'span')
    el.className = `notter-addon-hint${block ? ' is-block' : ''}`
    el.setAttribute('contenteditable', 'false')
    const open = document.createElement('button')
    open.type = 'button'
    open.className = 'notter-addon-hint-open'
    open.textContent = kind === 'formulas' ? 'Show formulas: Settings → Add-ons' : 'Show diagrams: Settings → Add-ons'
    const close = document.createElement('button')
    close.type = 'button'
    close.className = 'notter-addon-hint-close'
    close.setAttribute('aria-label', 'Hide this tip')
    close.title = 'Hide this tip'
    close.textContent = '×'
    for (const b of [open, close]) b.addEventListener('mousedown', (e) => e.preventDefault())
    open.addEventListener('click', () => {
      host.openAddons?.(kind)
      refresh()
    })
    close.addEventListener('click', () => {
      host.dismissHint?.(kind)
      refresh()
    })
    el.append(open, close)
    return el
  }
}

function placeCaret(view: EditorView, pos: number) {
  const doc = view.state.doc
  const at = Math.max(0, Math.min(pos, doc.content.size))
  view.dispatch(view.state.tr.setSelection(TextSelection.near(doc.resolve(at))).scrollIntoView())
  view.focus()
}

function buildDecorations(state: EditorState, items: Item[], gen: number, host: VisualHost, editable: boolean, lastDrawn: Map<number, string>, refresh: () => void): DecorationSet {
  if (!items.length) return DecorationSet.empty
  const decos: Decoration[] = []
  const formulas = host.formulas()
  const diagrams = host.diagrams()
  const hinted = new Set<VisualKind>()
  const hint = (kind: VisualKind, pos: number, block: boolean) => {
    if (hinted.has(kind) || !host.hint?.(kind)) return
    hinted.add(kind)
    decos.push(Decoration.widget(pos, hintWidget(kind, host, block, refresh), { side: 1, key: `hint:${kind}:${gen}`, ignoreSelection: true, stopEvent: ownEvents, marks: [] }))
  }
  for (const item of items) {
    const editing = editable && isEditing(item, state)
    if (item.kind === 'formula') {
      if (!formulas) {
        hint('formulas', item.to, false)
        continue
      }
      if (editing) {
        decos.push(Decoration.inline(item.from, item.to, { class: 'notter-formula-src' }))
        continue
      }
      const result = formulas.render(item.tex, item.display)
      decos.push(Decoration.inline(item.from, item.to, { class: 'notter-formula-src is-rendered' }))
      decos.push(
        Decoration.widget(item.from, formulaWidget(item, result), {
          side: -1,
          key: `f:${gen}:${item.display ? 'd' : 'i'}:${item.to - item.from}:${item.tex}`,
          ignoreSelection: true,
          stopEvent: ownEvents,
          marks: [],
        }),
      )
      continue
    }
    const renderer = item.kind === 'math' ? formulas : diagrams
    if (!renderer) {
      hint(item.kind === 'math' ? 'formulas' : 'diagrams', item.end, true)
      continue
    }
    // An empty block keeps showing its (empty) source, so it can still be clicked.
    if (!item.source.trim()) continue
    if (!editing) decos.push(Decoration.node(item.pos, item.end, { class: 'is-rendered' }))
    decos.push(
      Decoration.widget(item.end, blockWidget(item, host, editing, lastDrawn), {
        side: -1,
        key: `${item.kind}:${gen}:${editing ? 'p' : 'r'}:${item.pos}:${item.source}`,
        ignoreSelection: true,
        stopEvent: ownEvents,
        marks: [],
      }),
    )
  }
  return DecorationSet.create(state.doc, decos)
}

/** The plugin that draws formulas and diagrams. */
export function visualsPlugin(getHost: () => VisualHost | undefined): Plugin<VisualState> {
  let view: EditorView | null = null
  let cache: { items: Item[]; gen: number; editing: string; editable: boolean; set: DecorationSet } | null = null
  const lastDrawn = new Map<number, string>()
  const refresh = () => {
    if (view && !view.isDestroyed) refreshVisuals(view)
  }
  return new Plugin<VisualState>({
    key: visualsKey,
    state: {
      init: (_config, state) => ({ items: findItems(state.doc), gen: 0, focused: false }),
      apply(tr, value, _old, state) {
        // TipTap marks focus changes on a transaction ("focus" / "blur").
        const focused = tr.getMeta('focus') ? true : tr.getMeta('blur') ? false : value.focused
        const meta = tr.getMeta(visualsKey) as { refresh?: boolean } | undefined
        if (meta?.refresh) return { items: findItems(state.doc), gen: value.gen + 1, focused }
        if (!tr.docChanged) return focused === value.focused ? value : { ...value, focused }
        return { items: findItems(state.doc), gen: value.gen, focused }
      },
    },
    view(v) {
      view = v
      return {
        destroy() {
          view = null
          lastDrawn.clear()
        },
      }
    },
    props: {
      decorations(state) {
        const host = getHost()
        const st = visualsKey.getState(state)
        if (!host || !st?.items.length) return DecorationSet.empty
        // A note that was just opened (caret at the start, no focus) shows everything drawn.
        const editable = (view?.editable ?? true) && st.focused
        const editing = editable ? st.items.map((it, i) => (isEditing(it, state) ? i : '')).join(',') : ''
        if (cache && cache.items === st.items && cache.gen === st.gen && cache.editing === editing && cache.editable === editable) return cache.set
        const set = buildDecorations(state, st.items, st.gen, host, editable, lastDrawn, refresh)
        cache = { items: st.items, gen: st.gen, editing, editable, set }
        return set
      },
      handleKeyDown(v, event) {
        // Up/down arrows into a block shown only as its picture: open it for editing.
        if ((event.key !== 'ArrowDown' && event.key !== 'ArrowUp') || event.shiftKey || event.altKey || event.ctrlKey || event.metaKey) return false
        const { state } = v
        if (!state.selection.empty || !getHost()) return false
        const down = event.key === 'ArrowDown'
        if (!v.endOfTextblock(down ? 'down' : 'up')) return false
        const $from = state.selection.$from
        if ($from.depth < 1) return false
        const edge = down ? $from.after() : $from.before()
        const next = Selection.findFrom(state.doc.resolve(edge), down ? 1 : -1, true)
        if (!next || !(next instanceof TextSelection)) return false
        const block = next.$from.parent
        const hidden = (block.type.name === 'mathBlock' && !!getHost()?.formulas()) || (isDiagramBlock(block) && !!getHost()?.diagrams())
        if (!hidden) return false
        const at = down ? next.$from.start() : next.$from.end()
        v.dispatch(state.tr.setSelection(TextSelection.create(state.doc, at)).scrollIntoView())
        return true
      },
    },
  })
}

/** Draws everything again (renderers changed: add-on installed or removed, theme switched). */
export function refreshVisuals(view: EditorView) {
  if (!visualsKey.get(view.state)) return
  view.dispatch(view.state.tr.setMeta(visualsKey, { refresh: true }).setMeta('addToHistory', false))
}

// ------------------------------------------------------------- sketches

/** An SVG picture in the note (sketches are saved as SVG files). */
export const isSketchSrc = (src: string) =>
  /^data:image\/svg\+xml/i.test(src) || (!/^[a-z][a-z0-9+.-]*:/i.test(src) && /\.svg$/i.test(src.split(/[?#]/)[0]))

/**
 * Selecting an SVG picture (click or tap) shows an "Edit Sketch" button on it;
 * double-clicking opens it straight away. `onEdit` gets the picture's src.
 */
export function sketchEditPlugin(getEdit: () => ((src: string) => void) | undefined): Plugin {
  let button: HTMLButtonElement | null = null
  let shownFor: { pos: number; src: string } | null = null
  let viewRef: EditorView | null = null

  const hide = () => {
    button?.remove()
    button = null
    shownFor = null
    window.removeEventListener('scroll', place, true)
    window.removeEventListener('resize', place)
  }
  function place() {
    if (!button || !shownFor || !viewRef) return
    const img = viewRef.nodeDOM(shownFor.pos)
    if (!(img instanceof HTMLElement)) return hide()
    const r = img.getBoundingClientRect()
    button.style.left = `${Math.max(8, r.right - button.offsetWidth - 8)}px`
    button.style.top = `${Math.max(8, r.top + 8)}px`
  }
  const selectedSketch = (state: EditorState) => {
    const sel = state.selection
    if (!(sel instanceof NodeSelection) || sel.node.type.name !== 'image') return null
    const src = String(sel.node.attrs.src ?? '')
    return isSketchSrc(src) ? { pos: sel.from, src } : null
  }

  return new Plugin({
    key: new PluginKey('notterSketchEdit'),
    view(view) {
      viewRef = view
      const update = (v: EditorView) => {
        const edit = getEdit()
        const hit = edit && v.editable ? selectedSketch(v.state) : null
        if (!hit) return hide()
        if (shownFor && shownFor.pos === hit.pos && shownFor.src === hit.src) return place()
        hide()
        shownFor = hit
        button = document.createElement('button')
        button.type = 'button'
        button.className = 'notter-popup notter-sketch-edit'
        button.textContent = 'Edit Sketch'
        button.addEventListener('mousedown', (e) => e.preventDefault())
        button.addEventListener('click', () => {
          const src = shownFor?.src
          hide()
          if (src) getEdit()?.(src)
        })
        document.body.appendChild(button)
        window.addEventListener('scroll', place, true)
        window.addEventListener('resize', place)
        place()
      }
      update(view)
      return { update, destroy: hide }
    },
    props: {
      handleDoubleClickOn(view, _pos, node) {
        if (node.type.name !== 'image' || !view.editable) return false
        const src = String(node.attrs.src ?? '')
        const edit = getEdit()
        if (!edit || !isSketchSrc(src)) return false
        hide()
        edit(src)
        return true
      },
      handleDOMEvents: {
        blur: () => {
          // Clicking the button keeps the focus (mousedown is cancelled), so this is a real blur.
          setTimeout(() => {
            if (viewRef && !viewRef.hasFocus()) hide()
          }, 150)
          return false
        },
      },
    },
  })
}
