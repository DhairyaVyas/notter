import { describe, expect, it } from 'vitest'
import { dataUrlText, sketchBounds, sketchToSvg, strokeHit, strokePath, svgToSketch, type Sketch, type Stroke } from './sketch'

const line = (tool: Stroke['tool'], points: number[], color = '#1f1f1f', size = 4): Stroke => ({ tool, color, size, points })

const sample: Sketch = {
  width: 800,
  height: 600,
  strokes: [
    line('pen', [100, 100, 0.5, 120, 110, 0.5, 140, 130, 0.5, 160, 160, 0.5]),
    line('marker', [200, 200, 0.5, 260, 205, 0.5, 320, 210, 0.5], '#f29e0c', 8),
    // A pen with pressure: drawn as an outline.
    line('pen', [300, 300, 0.2, 320, 310, 0.5, 340, 330, 0.9, 360, 360, 0.6], '#2463d6', 2),
    // A dot.
    line('pen', [400, 400, 0.5]),
  ],
}

describe('sketch SVG files', () => {
  it('keep their strokes for editing', () => {
    const svg = sketchToSvg(sample)
    const back = svgToSketch(svg)
    expect(back).toEqual(sample)
  })

  it('round strokes to save space, and still read back', () => {
    const s: Sketch = { width: 300.4, height: 200, strokes: [line('pen', [10.123, 20.987, 0.33333, 50.55, 60.44, 0.66666])] }
    expect(svgToSketch(sketchToSvg(s))).toEqual({
      width: 300,
      height: 200,
      strokes: [line('pen', [10.1, 21, 0.33, 50.6, 60.4, 0.67])],
    })
  })

  it('are pictures other apps can show: white paper cropped to the drawing, paths for the strokes', () => {
    const svg = sketchToSvg(sample)
    expect(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"')).toBe(true)
    // Cropped: from the leftmost stroke (minus margin) to the rightmost.
    const box = /viewBox="([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+)"/.exec(svg)!.slice(1).map(Number)
    expect(box[0]).toBeGreaterThan(70)
    expect(box[0]).toBeLessThan(100)
    expect(box[0] + box[2]).toBeGreaterThan(400)
    expect(box[0] + box[2]).toBeLessThan(440)
    expect(svg).toContain('<rect')
    expect(svg).toContain('fill="#ffffff"')
    expect((svg.match(/<path /g) ?? []).length).toBe(4)
    expect(svg).toContain('stroke-opacity="0.35"') // the marker
    expect(svg).toContain('fill="#2463d6"') // the pressure stroke is an outline
    // Well-formed XML.
    const doc = new DOMParser().parseFromString(svg, 'image/svg+xml')
    expect(doc.querySelector('parsererror')).toBeNull()
    expect(doc.documentElement.getAttribute('width')).toBe(String(box[2]))
  })

  it('refuse pictures not drawn in Notter, or damaged data', () => {
    expect(svgToSketch('<svg xmlns="http://www.w3.org/2000/svg"><circle r="4"/></svg>')).toBeNull()
    const svg = sketchToSvg(sample)
    expect(svgToSketch(svg.replace('"v":1', '"v":9'))).toBeNull()
    expect(svgToSketch(svg.replace('#2463d6', 'red'))).toBeNull()
    expect(svgToSketch(svg.replace('"t":"marker"', '"t":"laser"'))).toBeNull()
    expect(svgToSketch(svg.replace(/"p":\[[^\]]*\]/, '"p":[1,2]'))).toBeNull()
    expect(svgToSketch(svg.replace('{"v"', '{v'))).toBeNull()
  })

  it('read a crafted picture quickly', () => {
    const svg = '<svg>' + '<metadata '.repeat(100_000) + '</svg>'
    const start = performance.now()
    expect(svgToSketch(svg)).toBeNull()
    expect(svgToSketch(svg + 'id="notter-sketch">{}</metadata>')).toBeNull()
    expect(performance.now() - start).toBeLessThan(500)
  })

  it('escape the data so the file stays valid XML', () => {
    const svg = sketchToSvg(sample)
    const meta = /<metadata[^>]*>([\s\S]*?)<\/metadata>/.exec(svg)![1]
    expect(meta).not.toMatch(/[<>]/)
  })
})

describe('strokes', () => {
  it('are smooth curves through the midpoints', () => {
    const { d, fill } = strokePath(line('pen', [0, 0, 0.5, 10, 0, 0.5, 20, 10, 0.5]))
    expect(fill).toBe(false)
    expect(d).toBe('M0 0Q10 0 15 5L20 10')
  })

  it('follow the pressure as an outline', () => {
    const { d, fill } = strokePath(line('pen', [0, 0, 0.1, 10, 0, 0.5, 20, 0, 0.9]))
    expect(fill).toBe(true)
    expect(d).toMatch(/^M.*A.*A.*Z$/)
  })

  it('know their bounds, including their width', () => {
    expect(sketchBounds([])).toBeNull()
    expect(sketchBounds([line('marker', [10, 10, 0.5, 20, 30, 0.5], '#000000', 2)])).toEqual({ x: 7, y: 7, width: 16, height: 26 })
  })

  it('are found by the eraser near their line', () => {
    const s = line('pen', [0, 0, 0.5, 100, 0, 0.5], '#000000', 4)
    expect(strokeHit(s, 50, 3, 2)).toBe(true)
    expect(strokeHit(s, 50, 9, 2)).toBe(false)
    expect(strokeHit(line('pen', [5, 5, 0.5]), 6, 6, 2)).toBe(true)
  })
})

describe('data: URLs (sketches in the browser preview)', () => {
  it('give back their text', () => {
    expect(dataUrlText(`data:image/svg+xml;base64,${btoa('<svg/>')}`)).toBe('<svg/>')
    expect(dataUrlText('data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E')).toBe('<svg/>')
    expect(dataUrlText('../_attachments/x.svg')).toBeNull()
  })
})
