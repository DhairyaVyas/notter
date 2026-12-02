import { afterEach, describe, expect, it } from 'vitest'
import { applyInsets, isDarkTheme, watchSystemBars } from './systemBars'
import { needsSecureScreen } from './privacy'

const root = document.documentElement
const v = (side: string) => root.style.getPropertyValue(`--notter-inset-${side}`)

afterEach(() => applyInsets(null))

describe('system bar insets (Android)', () => {
  it('sets one CSS variable per side, in pixels', () => {
    applyInsets({ top: 24, right: 0, bottom: 47.999, left: 16.5 })
    expect(v('top')).toBe('24px')
    expect(v('right')).toBe('0px')
    expect(v('bottom')).toBe('48px')
    expect(v('left')).toBe('16.5px')
  })

  it('removes them again, and ignores bad values', () => {
    applyInsets({ top: 24, right: 0, bottom: 48, left: 0 })
    applyInsets(null)
    expect(v('top')).toBe('')
    applyInsets({ top: Number.NaN, right: -3, bottom: 10, left: 0 } as never)
    expect(v('top')).toBe('')
    expect(v('right')).toBe('0px')
    expect(v('bottom')).toBe('10px')
  })

  it('sets nothing outside Android (the browser mock has no bars)', async () => {
    const stop = watchSystemBars()
    await new Promise((r) => setTimeout(r, 20))
    expect(v('top')).toBe('')
    expect(v('bottom')).toBe('')
    stop()
  })
})

describe('the CSS uses the Android sizes too', () => {
  it('pairs every env(safe-area-inset-X) with var(--notter-inset-X)', () => {
    const files = import.meta.glob<string>('/src/**/*.{svelte,css}', { query: '?raw', import: 'default', eager: true })
    expect(Object.keys(files).length).toBeGreaterThan(10)
    let uses = 0
    for (const [f, css] of Object.entries(files)) {
      for (const m of css.matchAll(/env\(safe-area-inset-(top|right|bottom|left)\)/g)) {
        uses++
        const paired = `max(env(safe-area-inset-${m[1]}), var(--notter-inset-${m[1]}, 0px))`
        expect(css.slice(m.index - 4, m.index - 4 + paired.length), `${f}: ${m[0]}`).toBe(paired)
      }
    }
    expect(uses).toBeGreaterThan(5)
  })
})

describe('system bar icons follow the app theme (Android)', () => {
  it("uses Notter's own setting, or the phone's when it follows the phone", () => {
    expect(isDarkTheme('dark', false)).toBe(true)
    expect(isDarkTheme('light', true)).toBe(false)
    expect(isDarkTheme('system', true)).toBe(true)
    expect(isDarkTheme('system', false)).toBe(false)
    // Before the settings are loaded: like the phone.
    expect(isDarkTheme(undefined, true)).toBe(true)
  })
})

describe('private screen while a locked note is open (Android)', () => {
  it('only when the session is unlocked and the open note is locked', () => {
    expect(needsSecureScreen(true, true)).toBe(true)
    expect(needsSecureScreen(false, true)).toBe(false)
    expect(needsSecureScreen(true, false)).toBe(false)
    expect(needsSecureScreen(undefined, undefined)).toBe(false)
  })
})
