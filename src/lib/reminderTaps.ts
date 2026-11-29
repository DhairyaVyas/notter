// Opening a note from its reminder notification.
//
// - Desktop: Rust brings the window to the front and sends `open-note` with
//   the note's id (while the notification is on screen; see reminders.rs).
// - Android: the tapped notification opens Notter (also when it was closed);
//   NotterPlugin keeps the note until `api.takeReminderTap` asks. Checked at
//   start-up, whenever the app comes back to the screen, and when Android says
//   a notification was tapped while Notter runs.

import { api, listen, OPEN_NOTE_EVENT, REMINDER_TAP_EVENT } from './api'
import { store } from './store.svelte'

let running: Promise<void> | null = null

async function checkTap(): Promise<void> {
  if (running) return running
  running = (async () => {
    const id = await api.takeReminderTap().catch(() => null)
    if (id) await store.openReminderNote(id)
  })().finally(() => (running = null))
  return running
}

/** Starts listening for clicked reminder notifications. Returns a function that stops it. */
export function watchReminderTaps(): () => void {
  let stopped = false
  const unlisten: (() => void)[] = []
  const keep = (u: () => void) => (stopped ? u() : unlisten.push(u))
  void listen<string>(OPEN_NOTE_EVENT, (id) => void store.openReminderNote(id)).then(keep)
  let onVisible: (() => void) | null = null
  if (store.info?.platform === 'android') {
    void checkTap()
    onVisible = () => {
      if (document.visibilityState === 'visible') void checkTap()
    }
    document.addEventListener('visibilitychange', onVisible)
    void listen(REMINDER_TAP_EVENT, () => void checkTap()).then(keep)
  }
  return () => {
    stopped = true
    if (onVisible) document.removeEventListener('visibilitychange', onVisible)
    unlisten.splice(0).forEach((u) => u())
  }
}
