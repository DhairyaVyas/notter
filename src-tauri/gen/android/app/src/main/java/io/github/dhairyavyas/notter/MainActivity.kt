package io.github.dhairyavyas.notter

import android.content.Intent
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Opened with "Share -> Notter". Not when Android re-creates the activity
    // (after the app was in the background): that share was saved already.
    if (savedInstanceState == null) {
      ShareInbox.offer(intent)
      // Opened by tapping a reminder notification.
      ReminderAlarms.offer(intent)
      // Opened from a home-screen widget.
      NotterWidgets.offer(intent)
    }
  }

  override fun onNewIntent(intent: Intent) {
    // Shared while Notter was already running. Kept before the plugins hear
    // about the intent, so NotterPlugin can tell the app right away.
    setIntent(intent)
    ShareInbox.offer(intent)
    ReminderAlarms.offer(intent)
    NotterWidgets.offer(intent)
    super.onNewIntent(intent)
  }
}
