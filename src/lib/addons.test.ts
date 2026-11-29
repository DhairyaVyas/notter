import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { AddonStatus } from './api'
import { createVisualHost, diagramError, formulaError, svgForImage } from './addons'

const status = (katex: boolean, mermaid: boolean): AddonStatus[] => [
  { id: 'katex', name: 'Formulas', version: '0.19.1', license: 'MIT', size: 557_666, installed: katex, busy: false, done: 0, error: null },
  { id: 'mermaid', name: 'Diagrams', version: '11.17.2', license: 'MIT', size: 3_572_661, installed: mermaid, busy: false, done: 0, error: null },
]

describe('diagram pictures', () => {
  it('get a fixed size from their viewBox and only XML entities', () => {
    const svg =
      '<svg id="d1" width="100%" xmlns="http://www.w3.org/2000/svg" style="max-width: 434.5px;" viewBox="-8 -8 434.5 212"><g><text>A&nbsp;B</text><br></g></svg>'
    const out = svgForImage(svg)
    expect(out.width).toBe(435)
    expect(out.height).toBe(212)
    expect(out.svg).toBe('<svg width="435" height="212" id="d1" xmlns="http://www.w3.org/2000/svg" viewBox="-8 -8 434.5 212"><g><text>A&#160;B</text><br/></g></svg>')
    expect(new DOMParser().parseFromString(out.svg, 'image/svg+xml').querySelector('parsererror')).toBeNull()
  })

  it('without a viewBox stay as they are', () => {
    expect(svgForImage('<svg width="10"></svg>')).toEqual({ svg: '<svg width="10"></svg>', width: 0, height: 0 })
  })
})

describe('mistakes in plain words', () => {
  it('for diagrams', () => {
    expect(diagramError(new Error('No diagram type detected matching given configuration for text: hello'))).toContain('first line says which kind')
    expect(diagramError(new Error("Parse error on line 3:\n...A --> B{Is it?\n----------------------^\nExpecting 'SQE', got 'PE'"))).toBe(
      'There’s a mistake on line 3 of this diagram, near “A --> B{Is it?”.',
    )
    expect(diagramError(new Error('Maximum text size in diagram exceeded'))).toBe('This diagram is too big to draw.')
    expect(diagramError('boom')).toBe('Couldn’t draw this diagram: boom')
  })

  it('for formulas', () => {
    expect(formulaError(new Error("KaTeX parse error: Expected '}', got 'EOF' at end of input: \\frac{1}{2"))).toBe(
      "Expected '}', got 'EOF' at end of input: \\frac{1}{2",
    )
  })
})

describe('the add-on hint', () => {
  beforeEach(() => localStorage.clear())

  it('shows during one session only, and never once installed or dismissed', async () => {
    let list: AddonStatus[] | null = null
    const openAddons = vi.fn()
    const host = createVisualHost({ status: () => list, openAddons })
    // Status not known yet: no hint, nothing drawn.
    expect(host.hint!('formulas')).toBe(false)
    expect(host.formulas()).toBeNull()
    list = status(false, false)
    expect(host.hint!('formulas')).toBe(true)
    expect(host.hint!('formulas')).toBe(true) // still this session
    // Other notes in the same session show it too.
    expect(createVisualHost({ status: () => list, openAddons }).hint!('formulas')).toBe(true)
    // The next time Notter starts (same device): already seen.
    vi.resetModules()
    const next = await import('./addons')
    expect(next.createVisualHost({ status: () => list, openAddons }).hint!('formulas')).toBe(false)
    expect(host.hint!('diagrams')).toBe(true)
    host.dismissHint!('diagrams')
    expect(host.hint!('diagrams')).toBe(false)
    host.openAddons!('formulas')
    expect(openAddons).toHaveBeenCalled()
    expect(host.hint!('formulas')).toBe(false)
  })

  it('is not shown when the add-on is installed', () => {
    const host = createVisualHost({ status: () => status(true, true), openAddons: () => {} })
    expect(host.hint!('formulas')).toBe(false)
    expect(host.hint!('diagrams')).toBe(false)
  })
})
