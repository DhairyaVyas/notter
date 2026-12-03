// Android's Back button and back gesture.
//
// The page's own history can't be used for this: Chromium (and so Android's
// WebView) skips history entries added without a tap, so Back often closed
// Notter instead of going back to the list. Tauri hands Back to us instead:
//
// 1. something open (a menu, a popup, a dialog, the find bar) closes, like Esc;
// 2. otherwise go up one level: note → list → folders;
// 3. on the top level Notter goes to the background, like other apps (it keeps
//    running, so it comes back where it was).

import { api, isTauri } from './api'
import { store } from './store.svelte'

/** Things that close on Esc: menus, editor popups (slash, emoji, links), dialogs and panels. */
const CLOSES_ON_ESC = '.notter-popup, [role="menu"], [role="dialog"]'

export async function handleBack(): Promise<void> {
  if (store.menu) {
    store.menu = null
    return
  }
  const open = document.querySelector<HTMLElement>(CLOSES_ON_ESC)
  if (open) {
    // Sent where a real Esc would go: the focused element (an editor popup is
    // handled by the editor), or the open dialog itself.
    const active = document.activeElement
    const target = active instanceof HTMLElement && active !== document.body ? active : open
    target.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true }),
    )
    return
  }
  if (store.selecting) {
    store.clearMulti()
    return
  }
  if (store.findOpen) {
    store.findOpen = false
    return
  }
  if (store.narrow && store.pane === 'editor') {
    await store.backToList()
    return
  }
  if (store.narrow && store.pane === 'list') {
    store.pane = 'folders'
    return
  }
  await api.moveToBackground().catch(() => {})
}

/** Takes over Android's Back for as long as it's watched; the returned function gives it back. */
export function watchBackButton(): () => void {
  if (!isTauri) return () => {}
  let stopped = false
  let unregister: (() => void) | null = null
  void import('@tauri-apps/api/app')
    .then(async ({ onBackButtonPress }) => {
      const listener = await onBackButtonPress(() => void handleBack())
      if (stopped) void listener.unregister()
      else unregister = () => void listener.unregister()
    })
    .catch(() => {})
  return () => {
    stopped = true
    unregister?.()
  }
}
