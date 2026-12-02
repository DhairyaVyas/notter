// Android: Notter draws behind the status bar, the navigation bar (gesture
// handle or Back/Home/Recents buttons) and the camera cut-out. Their sizes come
// from Android (gen/android/.../SystemBars.kt) and are set as CSS variables on
// the page: --notter-inset-top, -right, -bottom and -left. The CSS uses
// max(env(safe-area-inset-X), var(--notter-inset-X, 0px)), since older Android
// web views report only the cut-out in env(). While the keyboard is open,
// Android makes the page shorter instead and the bottom one is 0.
//
// Elsewhere nothing is set (the variables fall back to 0px).

import { api, listen, SYSTEM_INSETS_EVENT, type SystemInsets } from './api'

const SIDES = ['top', 'right', 'bottom', 'left'] as const

/** The app looks dark: its theme setting says so, or it follows a phone set to dark. */
export function isDarkTheme(theme: string | undefined, systemDark: boolean): boolean {
  return theme === 'dark' || (theme !== 'light' && systemDark)
}

/** Sets the CSS variables (null: removes them). */
export function applyInsets(i: SystemInsets | null, root: HTMLElement = document.documentElement): void {
  for (const side of SIDES) {
    const v = i?.[side]
    if (typeof v === 'number' && Number.isFinite(v)) {
      root.style.setProperty(`--notter-inset-${side}`, `${Math.round(Math.max(0, v) * 100) / 100}px`)
    } else {
      root.style.removeProperty(`--notter-inset-${side}`)
    }
  }
}

/** Keeps the variables up to date (Android). Returns a function that stops it. */
export function watchSystemBars(): () => void {
  let stopped = false
  const refresh = () =>
    void api
      .systemInsets()
      .then((i) => {
        if (!stopped && i) applyInsets(i)
      })
      .catch(() => {})
  refresh()
  let unlisten: (() => void) | undefined
  void listen<SystemInsets>(SYSTEM_INSETS_EVENT, (i) => applyInsets(i)).then((u) => (stopped ? u() : (unlisten = u)))
  // Back from the background (e.g. turned round meanwhile): ask again.
  const onVisible = () => {
    if (document.visibilityState === 'visible') refresh()
  }
  document.addEventListener('visibilitychange', onVisible)
  return () => {
    stopped = true
    document.removeEventListener('visibilitychange', onVisible)
    unlisten?.()
  }
}
