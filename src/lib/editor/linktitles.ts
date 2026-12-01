// Pasting a lone web address: it becomes a link whose text is the address,
// and the page's title (asked for in the background, see `fetchTitle`)
// replaces that text when it arrives, as its own undo step, so Ctrl/Cmd+Z
// gives the address back. The link is followed through later edits; the
// title only goes in if the link is still there with the address as its text.
//
// Google Maps links need no page: the place's name is in the address
// ("📍 Oludeniz Beach"). Short Maps links (maps.app.goo.gl/…) are asked for
// like any page (the app follows them to the full address).
//
// Not in code blocks or inline code, and not with text selected: then
// pasting an address links the selected text instead (TipTap's Link
// extension, linkOnPaste).

import { Extension } from '@tiptap/core'
import { closeHistory } from '@tiptap/pm/history'
import type { Mark, Node as PMNode, Slice } from '@tiptap/pm/model'
import { Plugin, PluginKey } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'

export interface LinkTitleHost {
  /** The "Show page titles for pasted links" setting. */
  enabled(): boolean
  /** The page's title, or null. Without it only Google Maps links get one. */
  fetchTitle?: (url: string) => Promise<string | null>
}

/** A pasted link waiting for its title: where its text is now. */
interface Pending {
  id: number
  from: number
  to: number
  url: string
}

type Meta = { add: Pending } | { done: number }

export const linkTitlesKey = new PluginKey<Pending[]>('notterLinkTitles')
const MAX_TITLE = 120
const MAX_PENDING = 20
let nextId = 1

// ------------------------------------------------------------------ text

/** The text if it's exactly one http(s) address (spaces around it are fine), else null. */
export function pastedUrl(text: string): string | null {
  const t = text.trim()
  if (!/^https?:\/\/[^\s<>"`]+$/i.test(t)) return null
  try {
    return new URL(t).hostname ? t : null
  } catch {
    return null
  }
}

/** Spaces tidied, cut to about 120 characters; null if nothing is left. */
export function tidyTitle(title: string | null | undefined): string | null {
  const t = String(title ?? '').replace(/\s+/g, ' ').trim()
  if (!t) return null
  const chars = [...t]
  return chars.length <= MAX_TITLE ? t : `${chars.slice(0, MAX_TITLE - 1).join('').trimEnd()}…`
}

const parse = (url: string): URL | null => {
  try {
    return new URL(url)
  } catch {
    return null
  }
}

const hostOf = (u: URL) => u.hostname.toLowerCase().replace(/^www\./, '')
/** google.com, google.de, google.co.uk, google.com.tr, … */
const googleDomain = (host: string) => /^google\.[a-z]{2,3}(?:\.[a-z]{2,3})?$/.test(host)

/** google.com/maps/…, maps.google.de/… (the same rules as linktitle.rs in the app). */
export function isGoogleMaps(url: string): boolean {
  const u = parse(url)
  if (!u) return false
  const host = hostOf(u)
  return (googleDomain(host) && u.pathname.startsWith('/maps')) || (host.startsWith('maps.') && googleDomain(host.slice(5)))
}

const decodePart = (s: string) => {
  const spaced = s.replace(/\+/g, ' ')
  try {
    return decodeURIComponent(spaced)
  } catch {
    return spaced
  }
}

/**
 * The place a Google Maps link shows, from the address alone:
 * `/maps/place/<name>/…`, `/maps/search/<query>/…`, `?api=1&query=…` or
 * `?q=…`. Null for other links and for bare coordinates.
 */
export function mapsPlaceName(url: string): string | null {
  const u = parse(url)
  if (!u || !isGoogleMaps(url)) return null
  const parts = u.pathname.split('/')
  let name: string | null = null
  for (let i = 0; i + 2 < parts.length; i++) {
    if (parts[i] !== 'maps' || (parts[i + 1] !== 'place' && parts[i + 1] !== 'search')) continue
    const part = parts[i + 2]
    if (part && !part.startsWith('@') && !part.startsWith('data=')) name = decodePart(part)
    break
  }
  name ??= u.searchParams.get('query') ?? u.searchParams.get('q')
  const tidy = (name ?? '').replace(/\s+/g, ' ').trim()
  return /\p{L}/u.test(tidy) ? tidy : null
}

// ---------------------------------------------------------------- plugin

const isLinkTo = (node: PMNode | null | undefined, url: string) =>
  !!node?.marks.some((m) => m.type.name === 'link' && m.attrs.href === url)

/** The marks of the pasted link's text if it is still exactly the address, linked to it; else null. */
function intactLink(doc: PMNode, p: Pending): readonly Mark[] | null {
  if (p.to > doc.content.size) return null
  const $from = doc.resolve(p.from)
  const $to = doc.resolve(p.to)
  if (!$from.sameParent($to) || doc.textBetween(p.from, p.to) !== p.url) return null
  let linked = true
  doc.nodesBetween(p.from, p.to, (node) => {
    if (node.isInline && !(node.isText && isLinkTo(node, p.url))) linked = false
    return !node.isInline
  })
  // Not part of a longer link (typing inside it, or another one next to it).
  if (!linked || isLinkTo($from.nodeBefore, p.url) || isLinkTo($to.nodeAfter, p.url)) return null
  return doc.nodeAt(p.from)?.marks ?? null
}

/** Puts the title in as the link's text (if the link is untouched) and stops following it. */
function putTitle(view: EditorView, id: number, title: string | null) {
  if (view.isDestroyed) return
  const { state } = view
  const p = linkTitlesKey.getState(state)?.find((x) => x.id === id)
  if (!p) return
  const tr = state.tr.setMeta(linkTitlesKey, { done: id } satisfies Meta)
  const text = tidyTitle(title)
  const marks = text && text !== p.url ? intactLink(state.doc, p) : null
  if (text && marks) {
    const { selection } = state
    tr.replaceWith(p.from, p.to, state.schema.text(text, marks))
    // Typing on right after the link stays outside it.
    if (selection.empty && selection.from === p.to) {
      tr.setStoredMarks(state.storedMarks ?? marks.filter((m) => m.type.name !== 'link'))
    }
    closeHistory(tr) // its own undo step…
  }
  view.dispatch(tr)
  // …and what's typed next is another one.
  if (marks && !view.isDestroyed) view.dispatch(closeHistory(view.state.tr))
}

function pasteUrl(view: EditorView, slice: Slice, host: LinkTitleHost, titleOf: (url: string) => Promise<string | null>): boolean {
  if (!host.enabled() || !view.editable) return false
  const { state } = view
  const { selection, schema } = state
  const link = schema.marks.link
  if (!link || !selection.empty) return false
  const url = pastedUrl(slice.content.textBetween(0, slice.content.size, '\n', '\n'))
  if (!url) return false
  const { $from } = selection
  if ($from.parent.type.spec.code || !$from.parent.type.allowsMarkType(link)) return false
  // Inside another link, or in inline code: paste as usual.
  const around = link.isInSet($from.nodeBefore?.marks ?? [])
  if (around && $from.nodeAfter && around.isInSet($from.nodeAfter.marks)) return false
  const marks = (state.storedMarks ?? $from.marks()).filter((m) => m.type !== link)
  if (marks.some((m) => m.type.name === 'code')) return false

  const id = nextId++
  const tr = state.tr.replaceSelectionWith(schema.text(url, [link.create({ href: url })]), false)
  const pending: Pending = { id, from: tr.mapping.map(selection.from, -1), to: tr.mapping.map(selection.from, 1), url }
  // Typing on after the paste isn't part of the link.
  tr.setStoredMarks(marks)
  tr.setMeta('paste', true).setMeta(linkTitlesKey, { add: pending } satisfies Meta).scrollIntoView()
  view.dispatch(tr)

  const place = mapsPlaceName(url)
  if (place) putTitle(view, id, `📍 ${place}`)
  // Other Maps pages are only called "Google Maps".
  else if (isGoogleMaps(url)) putTitle(view, id, null)
  else void titleOf(url).then((title) => putTitle(view, id, title))
  return true
}

function linkTitlesPlugin(host: LinkTitleHost): Plugin<Pending[]> {
  // Each address is asked for once (a failed answer may be retried later).
  const asked = new Map<string, Promise<string | null>>()
  const titleOf = (url: string): Promise<string | null> => {
    const fetchTitle = host.fetchTitle
    if (!fetchTitle) return Promise.resolve(null)
    let answer = asked.get(url)
    if (!answer) {
      try {
        answer = Promise.resolve(fetchTitle(url)).catch(() => null)
      } catch {
        answer = Promise.resolve(null)
      }
      asked.set(url, answer)
      void answer.then((title) => title || asked.delete(url))
      if (asked.size > 100) asked.delete(asked.keys().next().value!)
    }
    return answer
  }

  return new Plugin<Pending[]>({
    key: linkTitlesKey,
    state: {
      init: () => [],
      apply(tr, pending) {
        let next = pending
        if (tr.docChanged && next.length) {
          // Text typed just before or after the link isn't part of it.
          next = next
            .map((p) => ({ ...p, from: tr.mapping.map(p.from, 1), to: tr.mapping.map(p.to, -1) }))
            .filter((p) => p.from < p.to)
        }
        const meta = tr.getMeta(linkTitlesKey) as Meta | undefined
        if (meta && 'add' in meta) next = [...next, meta.add].slice(-MAX_PENDING)
        if (meta && 'done' in meta) next = next.filter((p) => p.id !== meta.done)
        return next
      },
    },
    props: {
      handlePaste: (view, _event, slice) => pasteUrl(view, slice, host, titleOf),
    },
  })
}

/** The extension: pasted addresses get their page's title. */
export function createLinkTitles(host: LinkTitleHost): Extension {
  return Extension.create({
    name: 'notterLinkTitles',
    // Before TipTap's own paste handling (the Link extension's paste rule).
    priority: 1000,
    addProseMirrorPlugins() {
      return [linkTitlesPlugin(host)]
    },
  })
}
