// Android: two things the phone's screen needs to know from the app.
//
// - While a locked note is open and readable, the screen is kept out of
//   screenshots, screen recordings and the recent-apps preview (FLAG_SECURE,
//   gen/android/.../Privacy.kt). Locking again after a minute in the background
//   happens on the Android and Rust side (src-tauri/src/mobile.rs).
// - The app's theme (its own setting, or the phone's when it follows the phone),
//   so the clock, battery and navigation icons are drawn readable on it
//   (gen/android/.../SystemBars.kt).

import { api } from './api'
import { needsSecureScreen } from './privacy'
import { isDarkTheme } from './systemBars'
import { store } from './store.svelte'

/** Sends `value` whenever `get` (read in an effect) changes. Returns a function that stops it. */
function sync(get: () => boolean, send: (value: boolean) => Promise<void>): () => void {
  let sent: boolean | null = null
  return $effect.root(() => {
    $effect(() => {
      const value = get()
      if (value === sent) return
      sent = value
      void send(value).catch(() => (sent = null))
    })
  })
}

/** Android: keeps the private-screen setting in step with the open note. Returns a function that stops it. */
export function watchSecureScreen(): () => void {
  if (store.info?.platform !== 'android') return () => {}
  return sync(() => needsSecureScreen(store.lockStatus?.unlocked, store.selected?.locked), api.setSecureScreen)
}

/** Android: keeps the system bar icons readable on the app's theme. Returns a function that stops it. */
export function watchBarTheme(): () => void {
  if (store.info?.platform !== 'android') return () => {}
  const mq = window.matchMedia('(prefers-color-scheme: dark)')
  let systemDark = $state(mq.matches)
  const onChange = () => (systemDark = mq.matches)
  mq.addEventListener('change', onChange)
  const stop = sync(() => isDarkTheme(store.settings?.theme, systemDark), api.setSystemBarsDark)
  return () => {
    mq.removeEventListener('change', onChange)
    stop()
  }
}
