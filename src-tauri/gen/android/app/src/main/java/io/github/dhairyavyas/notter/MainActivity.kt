package io.github.dhairyavyas.notter

import android.content.Intent
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Before anything reads it: an intent whose extras can't be unpacked would crash the start.
    Intents.dropBrokenExtras(intent)
    // From here on, the background sync leaves Rust's start-up and syncing to
    // the app (waits if it's setting up the secure store right now, see BackgroundSync.kt).
    synchronized(NativeGate) { NativeGate.appStarted = true }
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Plugin calls that change the window (no screenshots, bar icons) go to this screen.
    Screen.showing(this)
    // Clear of the status bar, the navigation bar and the keyboard (SystemBars.kt),
    // with their icons matching the app's theme once it has said which.
    SystemBars.watch(this)
    SystemBars.applyTheme(this)
    // A locked note was open when Android re-created the screen.
    SecureScreen.apply(this)
    // Opened with "Share -> Notter". Not when Android re-creates the activity
    // (after the app was in the background): that share was saved already.
    if (savedInstanceState == null) {
      ShareInbox.offer(intent)
      // Opened by tapping a reminder notification.
      ReminderAlarms.offer(this, intent)
      // Opened from a home-screen widget.
      NotterWidgets.offer(this, intent)
    }
  }

  override fun onStart() {
    super.onStart()
    BackgroundLock.foreground()
  }

  override fun onStop() {
    super.onStop()
    // Not when Android only rebuilds the screen (e.g. after changing the display size).
    if (!isChangingConfigurations) BackgroundLock.background()
  }

  override fun onDestroy() {
    Screen.gone(this)
    super.onDestroy()
  }

  override fun onNewIntent(intent: Intent) {
    Intents.dropBrokenExtras(intent)
    // Shared while Notter was already running. Kept before the plugins hear
    // about the intent, so NotterPlugin can tell the app right away.
    setIntent(intent)
    ShareInbox.offer(intent)
    ReminderAlarms.offer(this, intent)
    NotterWidgets.offer(this, intent)
    super.onNewIntent(intent)
  }
}
