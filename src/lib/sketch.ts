// Sketches: hand-drawn strokes, saved as an ordinary SVG picture in
// _attachments (any app can show it) with the strokes themselves kept inside
// the file (<metadata id="notter-sketch">, JSON), so Notter can open it again
// for editing. Own code, no libraries; the drawing editor is SketchEditor.svelte.
//
// A stroke is a list of points (x, y, pressure) in page pixels. It's drawn as
// a smooth curve through the midpoints between them; strokes from a pen with
// changing pressure become an outline whose width follows the pressure.

export type SketchTool = 'pen' | 'marker'

export interface Stroke {
  tool: SketchTool
  /** "#rrggbb". */
  color: string
  /** Line width in page pixels (for a pen with pressure: the width at medium pressure). */
  size: number
  /** x, y, pressure (0–1) for each point, one after another. */
  points: number[]
}

export interface Sketch {
  /** The page size the strokes were drawn on (pixels). */
  width: number
  height: number
  strokes: Stroke[]
}

/** Ink colours: black, blue, red, green, orange, purple (they look the same in light and dark mode: sketches are on white paper). */
export const SKETCH_COLORS = ['#1f1f1f', '#2463d6', '#d93b30', '#2b9348', '#f29e0c', '#8b4fd8'] as const
/** Pen widths: fine, medium, bold. A marker is three times as wide. */
export const SKETCH_SIZES = [2, 4, 8] as const
export const MARKER_SCALE = 3
export const MARKER_OPACITY = 0.35
/** Room left around the strokes when the picture is cropped. */
const MARGIN = 16
const FORMAT = 1

// ------------------------------------------------------------------ paths

const num = (n: number) => {
  const r = Math.round(n * 10) / 10
  return Object.is(r, -0) ? '0' : String(r)
}

interface Pt {
  x: number
  y: number
  p: number
}

function pointsOf(s: Stroke): Pt[] {
  const out: Pt[] = []
  for (let i = 0; i + 2 < s.points.length; i += 3) out.push({ x: s.points[i], y: s.points[i + 1], p: s.points[i + 2] })
  return out
}

/** The width a stroke is drawn with. */
export const strokeWidth = (s: Stroke) => (s.tool === 'marker' ? s.size * MARKER_SCALE : s.size)

/** The pressure changes along the stroke (a pen): draw it as an outline. */
function hasPressure(pts: Pt[]): boolean {
  if (pts.length < 3) return false
  let min = 1
  let max = 0
  for (const q of pts) {
    min = Math.min(min, q.p)
    max = Math.max(max, q.p)
  }
  return max - min > 0.08
}

/** A smooth curve through the points (quadratic curves between midpoints). */
function centerline(pts: Pt[]): string {
  if (pts.length === 1) return `M${num(pts[0].x)} ${num(pts[0].y)}h0`
  let d = `M${num(pts[0].x)} ${num(pts[0].y)}`
  if (pts.length === 2) return `${d}L${num(pts[1].x)} ${num(pts[1].y)}`
  for (let i = 1; i < pts.length - 1; i++) {
    const a = pts[i]
    const b = pts[i + 1]
    d += `Q${num(a.x)} ${num(a.y)} ${num((a.x + b.x) / 2)} ${num((a.y + b.y) / 2)}`
  }
  const last = pts[pts.length - 1]
  return `${d}L${num(last.x)} ${num(last.y)}`
}

/** An outline around the points, as wide as the pressure says, with round ends. */
function outline(pts: Pt[], size: number): string {
  // Smooth the pressure a little so the edge doesn't wobble.
  const w = pts.map((_, i) => {
    const a = pts[Math.max(0, i - 1)].p
    const b = pts[i].p
    const c = pts[Math.min(pts.length - 1, i + 1)].p
    const p = (a + 2 * b + c) / 4
    return Math.max(0.5, size * (0.35 + 1.3 * p)) / 2
  })
  const left: { x: number; y: number }[] = []
  const right: { x: number; y: number }[] = []
  for (let i = 0; i < pts.length; i++) {
    const a = pts[Math.max(0, i - 1)]
    const b = pts[Math.min(pts.length - 1, i + 1)]
    let dx = b.x - a.x
    let dy = b.y - a.y
    const len = Math.hypot(dx, dy) || 1
    dx /= len
    dy /= len
    left.push({ x: pts[i].x - dy * w[i], y: pts[i].y + dx * w[i] })
    right.push({ x: pts[i].x + dy * w[i], y: pts[i].y - dx * w[i] })
  }
  const side = (ps: { x: number; y: number }[]) => {
    let d = ''
    for (let i = 1; i < ps.length - 1; i++) {
      const a = ps[i]
      const b = ps[i + 1]
      d += `Q${num(a.x)} ${num(a.y)} ${num((a.x + b.x) / 2)} ${num((a.y + b.y) / 2)}`
    }
    const last = ps[ps.length - 1]
    return `${d}L${num(last.x)} ${num(last.y)}`
  }
  const rEnd = w[w.length - 1]
  const rStart = w[0]
  const back = right.slice().reverse()
  return (
    `M${num(left[0].x)} ${num(left[0].y)}${side(left)}` +
    `A${num(rEnd)} ${num(rEnd)} 0 0 1 ${num(back[0].x)} ${num(back[0].y)}` +
    `${side(back)}A${num(rStart)} ${num(rStart)} 0 0 1 ${num(left[0].x)} ${num(left[0].y)}Z`
  )
}

/** How to draw a stroke: SVG path data, filled (an outline) or stroked (a line). */
export function strokePath(s: Stroke): { d: string; fill: boolean } {
  const pts = pointsOf(s)
  if (!pts.length) return { d: '', fill: false }
  if (s.tool === 'pen' && hasPressure(pts)) return { d: outline(pts, s.size), fill: true }
  return { d: centerline(pts), fill: false }
}

/** The smallest box around all strokes (including their width), or null if there are none. */
export function sketchBounds(strokes: readonly Stroke[]): { x: number; y: number; width: number; height: number } | null {
  let x0 = Infinity
  let y0 = Infinity
  let x1 = -Infinity
  let y1 = -Infinity
  for (const s of strokes) {
    const r = (strokeWidth(s) * (s.tool === 'pen' ? 1.65 : 1)) / 2
    for (let i = 0; i + 2 < s.points.length; i += 3) {
      x0 = Math.min(x0, s.points[i] - r)
      y0 = Math.min(y0, s.points[i + 1] - r)
      x1 = Math.max(x1, s.points[i] + r)
      y1 = Math.max(y1, s.points[i + 1] + r)
    }
  }
  if (x0 === Infinity) return null
  return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
}

/** Whether a point is within `radius` of the stroke's line (for the eraser). */
export function strokeHit(s: Stroke, x: number, y: number, radius: number): boolean {
  const reach = radius + strokeWidth(s) / 2
  const p = s.points
  if (p.length >= 3 && p.length < 6) return Math.hypot(p[0] - x, p[1] - y) <= reach
  for (let i = 0; i + 5 < p.length; i += 3) {
    const ax = p[i]
    const ay = p[i + 1]
    const bx = p[i + 3]
    const by = p[i + 4]
    const dx = bx - ax
    const dy = by - ay
    const len2 = dx * dx + dy * dy
    const t = len2 ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / len2)) : 0
    if (Math.hypot(ax + t * dx - x, ay + t * dy - y) <= reach) return true
  }
  return false
}

// ------------------------------------------------------------------- SVG

const escapeXml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
const unescapeXml = (s: string) => s.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&amp;/g, '&')

/**
 * The sketch as an SVG file: white paper cropped to the drawing (plus a
 * margin), the strokes as paths, and the strokes again as data for editing.
 */
export function sketchToSvg(sketch: Sketch): string {
  const strokes = sketch.strokes.filter((s) => s.points.length >= 3)
  const b = sketchBounds(strokes) ?? { x: 0, y: 0, width: 0, height: 0 }
  const x = Math.max(0, Math.floor(b.x - MARGIN))
  const y = Math.max(0, Math.floor(b.y - MARGIN))
  const width = Math.max(48, Math.ceil(Math.min(sketch.width, b.x + b.width + MARGIN) - x))
  const height = Math.max(48, Math.ceil(Math.min(sketch.height, b.y + b.height + MARGIN) - y))
  const data = {
    v: FORMAT,
    w: Math.round(sketch.width),
    h: Math.round(sketch.height),
    s: strokes.map((s) => ({
      t: s.tool,
      c: s.color,
      w: s.size,
      p: s.points.map((n, i) => (i % 3 === 2 ? Math.round(n * 100) / 100 : Math.round(n * 10) / 10)),
    })),
  }
  const paths = strokes
    .map((s) => {
      const { d, fill } = strokePath(s)
      const opacity = s.tool === 'marker' ? ` ${fill ? 'fill' : 'stroke'}-opacity="${MARKER_OPACITY}"` : ''
      return fill
        ? `<path d="${d}" fill="${s.color}"${opacity}/>`
        : `<path d="${d}" fill="none" stroke="${s.color}" stroke-width="${num(strokeWidth(s))}"${opacity}/>`
    })
    .join('\n')
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="${x} ${y} ${width} ${height}">\n` +
    `<title>Sketch</title>\n` +
    `<metadata id="notter-sketch">${escapeXml(JSON.stringify(data))}</metadata>\n` +
    `<rect x="${x}" y="${y}" width="${width}" height="${height}" fill="#ffffff"/>\n` +
    `<g stroke-linecap="round" stroke-linejoin="round">\n${paths}\n</g>\n</svg>\n`
  )
}

const isColor = (c: unknown): c is string => typeof c === 'string' && /^#[0-9a-f]{6}$/i.test(c)
const isNum = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n)

/**
 * The text of `<metadata id="notter-sketch">…</metadata>`, found with indexOf: a
 * pattern with `[^>]*` around the id was quadratic on a picture full of
 * "<metadata " (any synced .svg is read when it's double-clicked).
 */
function sketchMetadata(svg: string): string | null {
  const id = svg.indexOf('id="notter-sketch"')
  if (id < 0) return null
  const open = svg.lastIndexOf('<metadata', id)
  if (open < 0 || !/[\s]/.test(svg[open + 9] ?? '') || svg.slice(open, id).includes('>')) return null
  const start = svg.indexOf('>', id)
  const end = start < 0 ? -1 : svg.indexOf('</metadata>', start)
  return end < 0 ? null : svg.slice(start + 1, end)
}

/** The strokes saved in a sketch's SVG, or null if it wasn't drawn in Notter (or is damaged). */
export function svgToSketch(svg: string): Sketch | null {
  const body = sketchMetadata(svg)
  if (body === null) return null
  let data: unknown
  try {
    data = JSON.parse(unescapeXml(body.trim()))
  } catch {
    return null
  }
  const d = data as { v?: unknown; w?: unknown; h?: unknown; s?: unknown }
  if (!d || d.v !== FORMAT || !isNum(d.w) || !isNum(d.h) || d.w <= 0 || d.h <= 0 || !Array.isArray(d.s)) return null
  const strokes: Stroke[] = []
  for (const raw of d.s as { t?: unknown; c?: unknown; w?: unknown; p?: unknown }[]) {
    if (!raw || (raw.t !== 'pen' && raw.t !== 'marker') || !isColor(raw.c) || !isNum(raw.w) || raw.w <= 0 || raw.w > 100) return null
    if (!Array.isArray(raw.p) || raw.p.length % 3 !== 0 || !raw.p.every(isNum)) return null
    strokes.push({ tool: raw.t, color: raw.c.toLowerCase(), size: raw.w, points: raw.p as number[] })
  }
  return { width: d.w, height: d.h, strokes }
}

/** The text of a picture's src when it's a data: URL (the browser preview keeps sketches that way), else null. */
export function dataUrlText(src: string): string | null {
  const m = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(src)
  if (!m) return null
  try {
    if (!m[2]) return decodeURIComponent(m[3])
    const bin = atob(m[3])
    const bytes = new Uint8Array(bin.length)
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
    return new TextDecoder().decode(bytes)
  } catch {
    return null
  }
}
