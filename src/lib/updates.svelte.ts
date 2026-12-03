// A new version of Notter. Rust checks GitHub Releases a little after startup
// (and on "Check for Updates") and sends "update-available" with the version.
// Computers install it ("Update Now" downloads, installs and restarts); phones
// open the download page, since Android installs a new .apk by hand.

import { call, isTauri, listen, openExternal } from './api'
import { store } from './store.svelte'

/** Where each release's files are, the Android .apk among them. */
export const RELEASE_PAGE = 'https://github.com/DhairyaVyas/notter/releases/latest'
/** The version "Later" was chosen for: not offered again on startup. */
const LATER_KEY = 'notter.updateLater'

let manual = false

/** Shows the offer for updates Rust finds. Returns the function that stops it. */
export function watchUpdates(): () => void {
  if (!isTauri) return () => {}
  let stopped = false
  let off: (() => void) | undefined
  void listen<string>('update-available', (version) => offerUpdate(version)).then((u) => {
    if (stopped) u()
    else off = u
  })
  return () => {
    stopped = true
    off?.()
  }
}

/** Offers `version`, unless "Later" was chosen for it (asking by hand always shows it). */
export function offerUpdate(version: string): void {
  const asked = manual
  manual = false
  if (!asked && readLater() === version) return
  store.update = { version, busy: false }
}

/** Phones can't install by themselves: Notter opens the download page instead. */
export const installsItself = (): boolean => store.info?.platform !== 'android' && store.info?.platform !== 'ios'

/** "Check for Updates": computers install a new version at once; phones get the offer. */
export async function checkForUpdates(): Promise<string> {
  manual = true
  try {
    return await call<string>('check_for_update')
  } finally {
    // The offer (if any) has arrived by now; a later startup check is quiet again.
    setTimeout(() => (manual = false), 2000)
  }
}

export async function updateNow(): Promise<void> {
  const u = store.update
  if (!u) return
  if (!installsItself()) {
    store.update = null
    await openExternal(RELEASE_PAGE).catch((e) => store.showError(e))
    return
  }
  store.update = { ...u, busy: true }
  try {
    // Restarts Notter when it's done.
    store.notify(await call<string>('check_for_update'))
    store.update = null
  } catch (e) {
    store.update = { ...u, busy: false }
    store.showError(e)
  }
}

export function updateLater(): void {
  const u = store.update
  store.update = null
  if (!u) return
  try {
    localStorage.setItem(LATER_KEY, u.version)
  } catch {
    /* storage off: it's offered again next time */
  }
}

function readLater(): string | null {
  try {
    return localStorage.getItem(LATER_KEY)
  } catch {
    return null
  }
}
