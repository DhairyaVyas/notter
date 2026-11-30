// Heading index for the app's outline panel: Title, Heading and Subheading
// lines (h1-h3) in document order, and the dividers (---) between them.

import type { Node as PMNode } from '@tiptap/pm/model'
import type { EditorView } from '@tiptap/pm/view'

export interface OutlineItem {
  /** 1-3: a Title, Heading or Subheading line; 0: a divider (text is empty). */
  level: 0 | 1 | 2 | 3
  text: string
  /** Document position of the heading (or divider) node: `doc.nodeAt(pos)` is it. */
  pos: number
}

export function extractOutline(doc: PMNode): OutlineItem[] {
  const items: OutlineItem[] = []
  doc.descendants((node, pos) => {
    if (node.type.name === 'heading') {
      const level = Number(node.attrs.level)
      const text = node.textContent.replace(/\s+/g, ' ').trim()
      if (text && level >= 1 && level <= 3) items.push({ level: level as 1 | 2 | 3, text, pos })
    } else if (node.type.name === 'horizontalRule') {
      // Only a divider between two headings shows, and only one in a row.
      const last = items[items.length - 1]
      if (last && last.level !== 0) items.push({ level: 0, text: '', pos })
    }
    // Headings can sit in quotes and list items, never inside a line.
    return !node.isTextblock
  })
  while (items.length && items[items.length - 1].level === 0) items.pop()
  return items
}

export function sameOutline(a: readonly OutlineItem[], b: readonly OutlineItem[]): boolean {
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i++) {
    if (a[i].pos !== b[i].pos || a[i].level !== b[i].level || a[i].text !== b[i].text) return false
  }
  return true
}

/** The heading's DOM element, or null if `pos` is not a heading. */
export function headingDOM(view: EditorView, pos: number): HTMLElement | null {
  if (pos < 0 || pos >= view.state.doc.content.size) return null
  if (view.state.doc.nodeAt(pos)?.type.name !== 'heading') return null
  const dom = view.nodeDOM(pos)
  return dom instanceof HTMLElement ? dom : null
}

function scrollParent(el: HTMLElement): HTMLElement | null {
  for (let node = el.parentElement; node; node = node.parentElement) {
    const { overflowY } = getComputedStyle(node)
    if ((overflowY === 'auto' || overflowY === 'scroll' || overflowY === 'overlay') && node.scrollHeight > node.clientHeight) {
      return node
    }
  }
  return null
}

const prefersReducedMotion = () =>
  typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches

/** Smoothly scrolls `el` to just below the top of its scroll container. */
export function scrollToTop(el: HTMLElement, margin = 12) {
  const behavior: ScrollBehavior = prefersReducedMotion() ? 'auto' : 'smooth'
  const container = scrollParent(el)
  if (container) {
    const top = container.scrollTop + el.getBoundingClientRect().top - container.getBoundingClientRect().top - margin
    if (typeof container.scrollTo === 'function') container.scrollTo({ top: Math.max(0, top), behavior })
    else container.scrollTop = Math.max(0, top)
  } else if (typeof el.scrollIntoView === 'function') {
    el.scrollIntoView({ block: 'start', behavior })
  }
}
