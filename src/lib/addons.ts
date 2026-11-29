// Formulas (KaTeX) and Diagrams (Mermaid): loading the optional add-ons into
// the page and drawing with them, for the editor (editor/visuals.ts).
//
// Nothing is loaded until a note with a formula or diagram is open and the
// add-on is installed (Settings → Add-ons). In the app the scripts come from
// the `addon:` scheme, which only serves the pinned, checked files (see
// src-tauri/src/webaddons.rs); KaTeX's stylesheet arrives with its fonts
// inlined. In the browser preview they load from the same pinned jsDelivr URLs.

import { api, isTauri, type AddonStatus } from './api'
import type { DiagramRenderer, DiagramResult, FormulaRenderer, FormulaResult, VisualHost, VisualKind } from './editor'

type AddonId = AddonStatus['id']

/** The versions pinned in webaddons.rs (the browser preview loads these). */
const CDN: Record<AddonId, string> = {
  katex: 'https://cdn.jsdelivr.net/npm/katex@0.19.1/dist/',
  mermaid: 'https://cdn.jsdelivr.net/npm/mermaid@11.17.2/dist/',
}

interface Katex {
  renderToString(tex: string, options: Record<string, unknown>): string
}

interface Mermaid {
  initialize(config: Record<string, unknown>): void
  render(id: string, text: string): Promise<{ svg: string }>
}

declare global {
  interface Window {
    katex?: Katex
    mermaid?: Mermaid
  }
}

// ------------------------------------------------------------- loading

async function baseUrl(id: AddonId): Promise<string> {
  if (!isTauri) return CDN[id]
  const { convertFileSrc } = await import('@tauri-apps/api/core')
  return `${convertFileSrc('', 'addon')}${id}/`
}

function loadScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => resolve()
    s.onerror = () => {
      s.remove()
      reject(new Error(`couldn't load ${src}`))
    }
    document.head.appendChild(s)
  })
}

let katexLoad: Promise<Katex> | null = null
let mermaidLoad: Promise<Mermaid> | null = null

function loadKatex(): Promise<Katex> {
  katexLoad ??= (async () => {
    if (isTauri) {
      const style = document.createElement('style')
      style.dataset.addon = 'katex'
      style.textContent = await api.addonCss('katex')
      document.head.appendChild(style)
    } else {
      const link = document.createElement('link')
      link.rel = 'stylesheet'
      link.href = `${CDN.katex}katex.min.css`
      document.head.appendChild(link)
    }
    if (!window.katex) await loadScript(`${await baseUrl('katex')}katex.min.js`)
    if (!window.katex) throw new Error('KaTeX did not start')
    return window.katex
  })()
  katexLoad.catch(() => (katexLoad = null))
  return katexLoad
}

function loadMermaid(): Promise<Mermaid> {
  mermaidLoad ??= (async () => {
    if (!window.mermaid) await loadScript(`${await baseUrl('mermaid')}mermaid.min.js`)
    if (!window.mermaid) throw new Error('Mermaid did not start')
    return window.mermaid
  })()
  mermaidLoad.catch(() => (mermaidLoad = null))
  return mermaidLoad
}

// ------------------------------------------------------------- drawing

/** The app shows the dark theme (setting, or the system's when it's "system"). */
export function isDark(): boolean {
  const t = document.documentElement.dataset.theme
  if (t === 'dark') return true
  if (t === 'light') return false
  return typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches
}

/** KaTeX's message without its prefix, e.g. "Expected '}', got 'EOF' at end of input". */
export function formulaError(e: unknown): string {
  const msg = e instanceof Error ? e.message : String(e)
  return msg.replace(/^KaTeX parse error:\s*/, '').trim() || 'it could not be read'
}

function katexRenderer(k: Katex): FormulaRenderer {
  const cache = new Map<string, FormulaResult>()
  return {
    render(tex, display) {
      const key = `${display ? 'D' : 'I'}${tex}`
      let r = cache.get(key)
      if (!r) {
        try {
          r = {
            html: k.renderToString(tex, {
              displayMode: display,
              throwOnError: true,
              strict: 'ignore',
              // No links, pictures or HTML from formulas.
              trust: false,
              maxExpand: 1000,
              maxSize: 50,
            }),
          }
        } catch (e) {
          r = { error: formulaError(e) }
        }
        if (cache.size > 2000) cache.clear()
        cache.set(key, r)
      }
      return r
    },
  }
}

/**
 * Mermaid's SVG made fit to show as an <img>: a fixed size from its viewBox
 * (instead of width="100%"), and only XML entities (it's written as HTML).
 */
export function svgForImage(svg: string): { svg: string; width: number; height: number } {
  const open = /<svg\b[^>]*>/.exec(svg)
  if (!open) return { svg, width: 0, height: 0 }
  const box = /\sviewBox="\s*([-\d.e]+)[\s,]+([-\d.e]+)[\s,]+([\d.e]+)[\s,]+([\d.e]+)\s*"/i.exec(open[0])
  const width = box ? Math.round(Number(box[3])) : 0
  const height = box ? Math.round(Number(box[4])) : 0
  let tag = open[0]
  if (width && height) {
    tag = tag
      .replace(/\s(width|height)="[^"]*"/g, '')
      .replace(/\sstyle="[^"]*"/, '')
      .replace(/^<svg/, `<svg width="${width}" height="${height}"`)
  }
  const body = (svg.slice(0, open.index) + tag + svg.slice(open.index + open[0].length))
    .replace(/&nbsp;/g, '&#160;')
    .replace(/<br\s*>/gi, '<br/>')
  return { svg: body, width, height }
}

/** Mermaid's error in plain words. */
export function diagramError(e: unknown): string {
  const msg = (e instanceof Error ? e.message : String(e ?? '')).trim()
  if (/no diagram type detected|unknown diagram/i.test(msg)) {
    return 'This isn’t a kind of diagram Mermaid knows. The first line says which kind, e.g. “flowchart TD”, “sequenceDiagram” or “pie”.'
  }
  const line = /(?:parse|lexical) error on line (\d+)/i.exec(msg)
  if (line) {
    const near = msg.split('\n')[1]?.replace(/^\.\.\./, '').trim()
    return `There’s a mistake on line ${line[1]} of this diagram${near ? `, near “${near.slice(-40)}”` : ''}.`
  }
  if (/maximum text size/i.test(msg)) return 'This diagram is too big to draw.'
  return `Couldn’t draw this diagram: ${msg.split('\n')[0] || 'unknown problem'}`
}

function mermaidRenderer(m: Mermaid): DiagramRenderer {
  const cache = new Map<string, DiagramResult>()
  let theme: string | null = null
  let queue: Promise<unknown> = Promise.resolve()
  let n = 0
  const key = (source: string) => `${isDark() ? 'd' : 'l'}\n${source}`
  return {
    cached: (source) => cache.get(key(source)),
    render(source) {
      const k = key(source)
      const known = cache.get(k)
      if (known) return Promise.resolve(known)
      // One at a time: Mermaid's settings are global.
      const job = queue.then(async (): Promise<DiagramResult> => {
        const again = cache.get(k)
        if (again) return again
        const want = isDark() ? 'dark' : 'default'
        if (theme !== want) {
          m.initialize({
            startOnLoad: false,
            securityLevel: 'strict',
            theme: want,
            // Plain SVG text (shown as a picture, HTML labels wouldn't be).
            htmlLabels: false,
            flowchart: { htmlLabels: false },
            suppressErrorRendering: true,
            fontFamily: 'ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, Helvetica, Arial, sans-serif',
          })
          theme = want
        }
        const id = `notter-diagram-${++n}`
        let result: DiagramResult
        try {
          result = svgForImage((await m.render(id, source)).svg)
        } catch (e) {
          result = { error: diagramError(e) }
        } finally {
          // Mermaid leaves its scratch element behind after an error.
          document.getElementById(id)?.remove()
          document.getElementById(`d${id}`)?.remove()
        }
        if (cache.size > 300) cache.clear()
        cache.set(k, result)
        return result
      })
      queue = job.catch(() => undefined)
      return job
    },
  }
}

// ------------------------------------------------------------- the host

const changed = new Set<() => void>()
let formulas: FormulaRenderer | null = null
let diagrams: DiagramRenderer | null = null
const failed = new Set<AddonId>()

/** Called when a renderer finished loading or the theme changed: draw again. Returns unsubscribe. */
export function onRenderersChanged(cb: () => void): () => void {
  changed.add(cb)
  return () => changed.delete(cb)
}
const notify = () => changed.forEach((cb) => cb())

if (typeof matchMedia === 'function') {
  // The system switched between light and dark (diagrams have a theme).
  matchMedia('(prefers-color-scheme: dark)').addEventListener?.('change', () => notify())
}

const HINT_KEY = 'notter.addonHint.'
const hintShown = new Set<VisualKind>()
const hintClosed = new Set<VisualKind>()

const seen = (kind: VisualKind) => {
  try {
    return localStorage.getItem(HINT_KEY + kind) === 'seen'
  } catch {
    return false
  }
}
const markSeen = (kind: VisualKind) => {
  try {
    localStorage.setItem(HINT_KEY + kind, 'seen')
  } catch {
    // private window: the hint may show again next time
  }
}

export interface HostOptions {
  /** Status of the add-ons (null while unknown). */
  status: () => AddonStatus[] | null
  /** Opens Settings → Add-ons. */
  openAddons: () => void
}

/**
 * What the editor draws formulas and diagrams with. The add-ons load the first
 * time they're needed; editors subscribed with onRenderersChanged() are told
 * when they're ready.
 */
export function createVisualHost(o: HostOptions): VisualHost {
  const installed = (id: AddonId) => !!o.status()?.find((a) => a.id === id && a.installed)
  const get = <T>(id: AddonId, current: T | null, load: () => Promise<T | null>): T | null => {
    if (!installed(id)) return null
    if (current || failed.has(id)) return current
    void load()
    return null
  }
  return {
    formulas: () =>
      get('katex', formulas, () =>
        loadKatex().then(
          (k) => {
            formulas = katexRenderer(k)
            notify()
            return formulas
          },
          (e) => {
            console.warn('[addons] formulas not loaded', e)
            failed.add('katex')
            return null
          },
        ),
      ),
    diagrams: () =>
      get('mermaid', diagrams, () =>
        loadMermaid().then(
          (m) => {
            diagrams = mermaidRenderer(m)
            notify()
            return diagrams
          },
          (e) => {
            console.warn('[addons] diagrams not loaded', e)
            failed.add('mermaid')
            return null
          },
        ),
      ),
    // Once per add-on: shown in the notes opened during one session, then not again.
    hint: (kind) => {
      const status = o.status()
      if (!status || installed(kind === 'formulas' ? 'katex' : 'mermaid') || hintClosed.has(kind)) return false
      if (hintShown.has(kind)) return true
      if (seen(kind)) return false
      hintShown.add(kind)
      markSeen(kind)
      return true
    },
    openAddons: (kind) => {
      hintClosed.add(kind)
      o.openAddons()
    },
    dismissHint: (kind) => {
      hintClosed.add(kind)
      markSeen(kind)
    },
  }
}

/** After an add-on was installed again (e.g. it failed to load before): try loading it next time. */
export function retryAddons() {
  failed.clear()
}
