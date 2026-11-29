// Small popups opened by the editor's own buttons: a menu of choices (callout
// type, columns) and the highlight/text colour palette. Plain DOM in
// document.body like the slash menu (.notter-popup, styled in editor.css);
// one at a time. They never take the focus (the editor keeps it and the
// keys are forwarded); a click elsewhere, Escape, scrolling or leaving the
// window closes them.

import { HIGHLIGHT_COLORS, TEXT_COLORS } from './markdown/formats'
import { SlashMenu, iconSvg, type IconName } from './slash-ui'

export interface Anchor {
  left: number
  top: number
  bottom: number
}

interface Current {
  el: HTMLElement
  anchor: Element | null
  close: () => void
}

let current: Current | null = null
/** The popup that a press on its own button just closed: the click that follows must not reopen it. */
let lastClosed: { anchor: Element | null; at: number } = { anchor: null, at: 0 }

export function closePopup() {
  current?.close()
}

const justClosed = (anchor: Element | null) =>
  !!anchor && lastClosed.anchor === anchor && Date.now() - lastClosed.at < 500

/** Below the anchor, or above it when there is more room there; kept on screen. */
export function placeNear(el: HTMLElement, rect: Anchor) {
  const margin = 8
  const gap = 6
  const vv = window.visualViewport
  const viewTop = vv ? vv.offsetTop : 0
  const viewBottom = vv ? vv.offsetTop + vv.height : window.innerHeight
  const viewWidth = document.documentElement.clientWidth || window.innerWidth
  const height = el.offsetHeight
  const below = viewBottom - rect.bottom - gap - margin
  const above = rect.top - viewTop - gap - margin
  const placeBelow = height <= below || below >= above
  const top = placeBelow ? rect.bottom + gap : rect.top - gap - height
  const left = Math.max(margin, Math.min(rect.left, viewWidth - el.offsetWidth - margin))
  el.style.top = `${Math.round(Math.max(viewTop + margin, top))}px`
  el.style.left = `${Math.round(left)}px`
  el.classList.toggle('is-above', !placeBelow)
}

/** Where a button is (or, without one, a point such as the caret). */
export function anchorRect(anchor: Element | null, fallback?: Anchor): Anchor {
  if (anchor) {
    const r = anchor.getBoundingClientRect()
    return { left: r.left, top: r.top, bottom: r.bottom }
  }
  return fallback ?? { left: 16, top: 16, bottom: 16 }
}

interface ShowOptions {
  el: HTMLElement
  anchor: Element | null
  rect: Anchor
  /** Keys while open; return true when handled. */
  onKey?: (event: KeyboardEvent) => boolean
}

function show({ el, anchor, rect, onKey }: ShowOptions): () => void {
  closePopup()
  // Keep the focus (and selection) in the editor; the click that follows does the work.
  el.addEventListener('mousedown', (event) => event.preventDefault())
  document.body.appendChild(el)
  placeNear(el, rect)

  const inside = (target: EventTarget | null) => target instanceof Node && el.contains(target)
  const press = (event: Event) => {
    if (inside(event.target)) return
    if (anchor && event.target instanceof Node && anchor.contains(event.target)) lastClosed = { anchor, at: Date.now() }
    close()
  }
  const key = (event: KeyboardEvent) => {
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      close()
    } else if (onKey?.(event)) {
      event.preventDefault()
      event.stopPropagation()
    } else if (!['Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) {
      close() // typing goes on in the note
    }
  }
  const scroll = (event: Event) => {
    if (!inside(event.target)) close()
  }
  const close = () => {
    if (current?.el !== el) return
    current = null
    el.remove()
    document.removeEventListener('mousedown', press, true)
    document.removeEventListener('touchstart', press, true)
    window.removeEventListener('keydown', key, true)
    window.removeEventListener('scroll', scroll, true)
    window.removeEventListener('resize', close)
    window.removeEventListener('blur', close)
  }
  document.addEventListener('mousedown', press, true)
  document.addEventListener('touchstart', press, true)
  window.addEventListener('keydown', key, true)
  window.addEventListener('scroll', scroll, true)
  window.addEventListener('resize', close)
  window.addEventListener('blur', close)
  current = { el, anchor, close }
  return close
}

// ------------------------------------------------------------------- menu

export interface Choice {
  label: string
  icon: IconName
  /** Shown on the right (e.g. "✓" for the current choice). */
  hint?: string
  run: () => void
}

/** A menu of choices under `anchor` (a second click on the same button closes it). */
export function openMenu(anchor: Element | null, choices: Choice[], label: string, rect = anchorRect(anchor)): void {
  if (justClosed(anchor) || !choices.length) return
  let close = () => {}
  const pick = (index: number) => {
    const choice = choices[index]
    close()
    choice?.run()
  }
  const menu = new SlashMenu(pick)
  menu.el.classList.add('notter-choice-menu')
  menu.el.setAttribute('aria-label', label)
  menu.render(
    choices.map((c) => ({ label: c.label, hint: c.hint ?? '', group: '', icon: c.icon })),
    false,
  )
  close = show({
    el: menu.el,
    anchor,
    rect,
    onKey: (event) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return false
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        menu.move(event.key === 'ArrowDown' ? 1 : -1)
        return true
      }
      if (event.key === 'Enter') {
        pick(menu.active)
        return true
      }
      return false
    },
  })
}

// ---------------------------------------------------------------- palette

export type PaletteKind = 'highlight' | 'text'

export interface PaletteOptions {
  /** The highlight and text colour keys at the selection (null: none). */
  highlight: string | null
  textColor: string | null
  /** A colour key, or null for "None" (removes both). */
  onPick: (kind: PaletteKind | null, key: string | null) => void
}

/** The highlight and text colour palette. */
export function openPalette(anchor: Element | null, options: PaletteOptions, rect = anchorRect(anchor)): void {
  if (justClosed(anchor)) return
  const el = document.createElement('div')
  el.className = 'notter-popup notter-palette'
  el.setAttribute('role', 'dialog')
  el.setAttribute('aria-label', 'Highlight and text colour')

  const buttons: HTMLButtonElement[] = []
  const actions: (() => void)[] = []
  let close = () => {}
  const button = (className: string, label: string, run: () => void, pressed: boolean) => {
    const b = document.createElement('button')
    b.type = 'button'
    b.tabIndex = -1
    b.className = className
    b.title = label
    b.setAttribute('aria-label', label)
    b.setAttribute('aria-pressed', String(pressed))
    const act = () => {
      close()
      run()
    }
    b.addEventListener('click', act)
    buttons.push(b)
    actions.push(act)
    return b
  }
  const row = (title: string, kind: PaletteKind) => {
    const heading = document.createElement('div')
    heading.className = 'notter-palette-label'
    heading.textContent = title
    const swatches = document.createElement('div')
    swatches.className = 'notter-palette-row'
    const choices = kind === 'highlight' ? HIGHLIGHT_COLORS : TEXT_COLORS
    const active = kind === 'highlight' ? options.highlight : options.textColor
    for (const c of choices) {
      const b = button(
        `notter-swatch is-${kind}`,
        kind === 'highlight' ? `${c.label} highlight` : `${c.label} text`,
        () => options.onPick(kind, c.key),
        active === c.key,
      )
      b.dataset.color = c.key
      b.innerHTML = kind === 'text' ? '<span aria-hidden="true">A</span>' : '<span aria-hidden="true"></span>'
      swatches.appendChild(b)
    }
    el.append(heading, swatches)
  }
  row('Highlight', 'highlight')
  row('Text colour', 'text')
  const none = button('notter-palette-none', 'No highlight or colour', () => options.onPick(null, null), false)
  none.innerHTML = `${iconSvg('calloutOff')}<span>None</span>`
  none.querySelector('svg')?.setAttribute('width', '16')
  el.appendChild(none)

  // Arrow keys move a highlight ring over the buttons; Enter picks.
  let active = -1
  const setActive = (index: number) => {
    buttons[active]?.classList.remove('is-active')
    active = (index + buttons.length) % buttons.length
    buttons[active].classList.add('is-active')
  }
  const perRow = HIGHLIGHT_COLORS.length
  close = show({
    el,
    anchor,
    rect,
    onKey: (event) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return false
      const step: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: perRow, ArrowUp: -perRow }
      if (event.key in step) {
        setActive(active === -1 ? 0 : Math.min(buttons.length - 1, Math.max(0, active + step[event.key])))
        return true
      }
      if (event.key === 'Enter' && active !== -1) {
        actions[active]()
        return true
      }
      return false
    },
  })
}
