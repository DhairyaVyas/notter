// Showing a note's Markdown as HTML outside the editor (History preview, printing
// a folder, "Save as Web Page") without letting the note do anything: only
// plain formatting survives, pictures come only from the notes folder, and links
// only go to web, email and phone addresses.

/** `decodeURI`, or the text unchanged when it isn't valid (a lone "%"). */
export function safeDecodeURI(s: string): string {
  try {
    return decodeURI(s)
  } catch {
    return s
  }
}

/** How many parts of `dir` (a note's folder) are the notes folder itself, for a note at `path` ("Work/x.md"). */
export function rootPartsOf(dir: string, path: string | null | undefined): number {
  const parts = dir.split(/[\\/]/).length
  return path ? Math.max(0, parts - (path.split('/').length - 1)) : parts
}

/**
 * The address to show a picture from: `src` as written in a note, resolved
 * against the note's folder `dir`. Returns '' for anything that would leave the
 * notes folder (`..` past it) or reach another computer: a `\\server\share`
 * path makes Windows send the user's login to that server, and so does an
 * `asset.localhost` address naming one.
 * `rootParts`: see `rootPartsOf`; `toFileUrl`: Tauri's `convertFileSrc`.
 */
export function imageUrl(
  src: string,
  dir: string,
  rootParts: number,
  toFileUrl: ((path: string) => string) | null,
): string {
  src = src.trim()
  if (/^(data:image\/|blob:)/i.test(src)) return src
  if (/^https?:/i.test(src)) {
    let host = ''
    try {
      host = new URL(src).hostname.toLowerCase()
    } catch {
      return ''
    }
    // The app's own addresses (files, add-ons) are only reached through this function.
    return host === 'localhost' || host.endsWith('.localhost') ? '' : src
  }
  if (/^[a-z][a-z0-9+.-]*:/i.test(src)) return ''
  if (!toFileUrl) return src
  const sep = dir.includes('\\') ? '\\' : '/'
  const parts = dir.split(/[\\/]/)
  for (const seg of safeDecodeURI(src).split('/')) {
    if (seg === '..') {
      if (parts.length <= rootParts) return ''
      parts.pop()
    } else if (/[\\:\0]/.test(seg)) return ''
    else if (seg && seg !== '.') parts.push(seg)
  }
  return toFileUrl(parts.join(sep))
}

/** Removed together with everything inside them. */
const DROP = new Set([
  'script',
  'style',
  'iframe',
  'frame',
  'frameset',
  'object',
  'embed',
  'applet',
  'meta',
  'link',
  'base',
  'form',
  'template',
  'svg',
  'math',
  'noscript',
  'noembed',
  'noframes',
  'title',
  'head',
  'textarea',
  'select',
  'option',
  'button',
  'audio',
  'video',
  'source',
  'track',
  'canvas',
  'dialog',
  'portal',
  'xmp',
  'plaintext',
  'listing',
])

/** Kept (with only the attributes below); any other element is replaced by what's inside it. */
const KEEP = new Set([
  'p',
  'br',
  'hr',
  'h1',
  'h2',
  'h3',
  'h4',
  'h5',
  'h6',
  'ul',
  'ol',
  'li',
  'blockquote',
  'pre',
  'code',
  'em',
  'strong',
  'b',
  'i',
  'u',
  's',
  'del',
  'ins',
  'mark',
  'span',
  'div',
  'sub',
  'sup',
  'kbd',
  'small',
  'table',
  'thead',
  'tbody',
  'tfoot',
  'tr',
  'th',
  'td',
  'caption',
  'img',
  'input',
  'a',
  'details',
  'summary',
])

const COLOR = /^(?:#[0-9a-f]{3,8}|[a-z]+|(?:rgb|hsl)a?\([\d\s.,%/-]+\))$/i
const NUMBER = /^\d{1,4}$/

export interface SanitizeOptions {
  /** The address to show a picture from ('' drops the picture). */
  image: (src: string) => string
  /** Keep web, email and phone links (else links become plain text). */
  links?: boolean
}

/** Only colours survive in a style attribute (highlights and coloured text). */
function safeStyle(style: string): string {
  const out: string[] = []
  for (const decl of style.split(';')) {
    const i = decl.indexOf(':')
    if (i < 0) continue
    const prop = decl.slice(0, i).trim().toLowerCase()
    const value = decl.slice(i + 1).trim()
    if ((prop === 'color' || prop === 'background-color' || prop === 'background') && COLOR.test(value))
      out.push(`${prop}: ${value}`)
  }
  return out.join('; ')
}

function cleanAttributes(el: Element, tag: string, opts: SanitizeOptions): void {
  const keep: [string, string][] = []
  const get = (name: string) => el.getAttribute(name)
  switch (tag) {
    case 'img': {
      const src = opts.image(get('src') ?? '')
      if (!src) {
        el.replaceWith(el.ownerDocument.createTextNode(get('alt') ?? ''))
        return
      }
      keep.push(['src', src])
      if (get('alt')) keep.push(['alt', get('alt')!])
      for (const n of ['width', 'height']) if (NUMBER.test(get(n) ?? '')) keep.push([n, get(n)!])
      break
    }
    case 'input':
      if (get('type') !== 'checkbox') {
        el.remove()
        return
      }
      keep.push(['type', 'checkbox'], ['disabled', ''])
      if (el.hasAttribute('checked')) keep.push(['checked', ''])
      break
    case 'a': {
      const href = (get('href') ?? '').trim()
      if (opts.links && /^(https?:|mailto:|tel:)/i.test(href)) keep.push(['href', href], ['rel', 'noopener noreferrer'])
      break
    }
    case 'code': {
      const lang = /^language-[\w+#.-]{1,30}$/.exec(get('class') ?? '')
      if (lang) keep.push(['class', lang[0]])
      break
    }
    case 'th':
    case 'td': {
      const align = get('align')
      if (align && /^(left|right|center)$/.test(align)) keep.push(['align', align])
      for (const n of ['colspan', 'rowspan']) if (NUMBER.test(get(n) ?? '')) keep.push([n, get(n)!])
      break
    }
    case 'ol':
      if (NUMBER.test(get('start') ?? '')) keep.push(['start', get('start')!])
      break
    case 'mark':
    case 'span': {
      const style = safeStyle(get('style') ?? '')
      if (style) keep.push(['style', style])
      break
    }
    case 'details':
      if (el.hasAttribute('open')) keep.push(['open', ''])
      break
  }
  for (const a of [...el.attributes]) el.removeAttribute(a.name)
  for (const [name, value] of keep) el.setAttribute(name, value)
}

function clean(node: Node, opts: SanitizeOptions): void {
  for (const child of [...node.childNodes]) {
    if (child.nodeType === Node.TEXT_NODE) continue
    if (child.nodeType !== Node.ELEMENT_NODE) {
      child.remove() // comments, processing instructions
      continue
    }
    const el = child as Element
    const tag = el.localName.toLowerCase()
    if (DROP.has(tag) || el.namespaceURI !== 'http://www.w3.org/1999/xhtml') {
      el.remove()
      continue
    }
    clean(el, opts)
    if (!KEEP.has(tag)) {
      el.replaceWith(...el.childNodes)
      continue
    }
    cleanAttributes(el, tag, opts)
  }
}

/**
 * `html` with only plain formatting left (see the lists above). It's parsed
 * in a separate, inactive document, so nothing in it loads or runs while it's
 * being cleaned.
 */
export function sanitizeHtml(html: string, opts: SanitizeOptions): string {
  const doc = new DOMParser().parseFromString(`<!doctype html><body>${html}`, 'text/html')
  clean(doc.body, opts)
  return doc.body.innerHTML
}
