package io.github.dhairyavyas.notter

import android.annotation.SuppressLint
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.text.format.DateFormat
import android.text.format.DateUtils
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.Calendar
import java.util.Date

/**
 * Reminder notifications (the "⏰ 2026-12-01 09:00" lines in notes).
 *
 * The app (src-tauri/src/reminders.rs) hands over the reminders coming up
 * whenever it starts and whenever they change (edits, sync). They're kept in
 * SharedPreferences and armed as exact alarms (AlarmManager), so Android shows
 * them on time also when Notter is closed or the phone sleeps. After a phone
 * restart (or an app update) they're armed again, and the ones that came due
 * while the phone was off are shown then (if at most a day old). Reminders the
 * phone got by sync only after their time are shown as soon as they arrive. Tapping a
 * notification opens Notter at its note (MainActivity -> offer -> takeTapped).
 * Its buttons snooze it (10 min, 1 hour, tomorrow at 9:00): kept apart from
 * the alarms the app hands over (which replace each other), until it pops up
 * again.
 *
 * Exact alarms: Android 13+ grants USE_EXACT_ALARM when the app is installed
 * (a reminder app is what it's for); Android 12 grants SCHEDULE_EXACT_ALARM.
 * Without either, alarms fall back to "about then" (Android may delay them).
 */
object ReminderAlarms {
    class Alarm(val id: Int, val at: Long, val title: String, val body: String, val note: String)

    private const val PREFS = "notter_reminders"
    private const val KEY = "alarms"
    private const val SNOOZED = "snoozed"
    private const val CHANNEL = "reminders"
    const val ACTION_FIRE = "io.github.dhairyavyas.notter.REMINDER_DUE"
    const val ACTION_SNOOZE = "io.github.dhairyavyas.notter.SNOOZE_REMINDER"
    private const val ACTION_OPEN = "io.github.dhairyavyas.notter.OPEN_REMINDER"
    const val EXTRA_AT = "at"
    private const val EXTRA_NOTE = "notterNote"
    private const val EXTRA_ID = "notterId"
    private const val EXTRA_TITLE = "notterTitle"
    private const val EXTRA_BODY = "notterBody"
    const val EXTRA_CHOICE = "notterChoice"
    private const val MISSED_MS = 24L * 60 * 60 * 1000

    /** The notification's buttons: (choice, label), as on computers (notter_core::reminders::SNOOZE_CHOICES). */
    private val SNOOZE_CHOICES = listOf("snooze-10" to "10 min", "snooze-60" to "1 hour", "snooze-tomorrow" to "Tomorrow")

    /** The note of a tapped notification, until the app takes it. */
    private var tapped: String? = null

    /**
     * The reminders coming up, replacing the ones handed over before. Ones
     * with a time already past are those the phone got only afterwards (sync):
     * shown right away (each is handed over once).
     */
    @Synchronized
    fun replace(context: Context, alarms: List<Alarm>) {
        val now = System.currentTimeMillis()
        val (past, future) = alarms.partition { it.at <= now }
        val keep = future.map { it.at }.toSet() + load(context, SNOOZED).map { it.at }
        for (old in load(context)) {
            if (old.at !in keep) cancel(context, old.at)
        }
        save(context, future)
        for (at in keep) arm(context, at)
        for (a in past) if (now - a.at <= MISSED_MS) show(context, a)
    }

    /** An alarm went off: shows the reminders (and snoozed ones) due at `at`. */
    @Synchronized
    fun fire(context: Context, at: Long) {
        for (key in listOf(KEY, SNOOZED)) {
            val (due, rest) = load(context, key).partition { it.at == at }
            save(context, rest, key)
            for (a in due) show(context, a)
        }
        // A countdown may have ended, a reminder gone: the widgets show what's next.
        try {
            NotterWidgets.refreshAgenda(context)
        } catch (e: Exception) {
            // No widgets service on this device.
        }
    }

    /** After a restart: arms the alarms again and shows the ones missed meanwhile. */
    @Synchronized
    fun restore(context: Context) {
        val now = System.currentTimeMillis()
        for (key in listOf(KEY, SNOOZED)) {
            val (past, future) = load(context, key).partition { it.at <= now }
            save(context, future, key)
            for (a in past) if (now - a.at <= MISSED_MS) show(context, a)
            for (at in future.map { it.at }.toSet()) arm(context, at)
        }
    }

    /** Reminder notifications were turned off: snoozed ones don't come back. */
    @Synchronized
    fun forgetSnoozed(context: Context) {
        val keep = load(context).map { it.at }.toSet()
        for (a in load(context, SNOOZED)) if (a.at !in keep) cancel(context, a.at)
        save(context, emptyList(), SNOOZED)
    }

    /** A snooze button: hides the notification and shows it again later. */
    @Synchronized
    fun snooze(context: Context, intent: Intent) {
        val id = intent.getIntExtra(EXTRA_ID, 0)
        val title = Intents.string(intent, EXTRA_TITLE) ?: return
        val body = Intents.string(intent, EXTRA_BODY) ?: return
        val note = Intents.string(intent, EXTRA_NOTE) ?: return
        val at = snoozeUntil(Intents.string(intent, EXTRA_CHOICE) ?: return, System.currentTimeMillis()) ?: return
        NotificationManagerCompat.from(context).cancel(id)
        val snoozed = load(context, SNOOZED).filterNot { it.id == id } + Alarm(id, at, title, body, note)
        save(context, snoozed, SNOOZED)
        arm(context, at)
    }

    /** When a notification snoozed at `now` comes back: in 10 minutes, an hour, or tomorrow at 9:00. */
    fun snoozeUntil(choice: String, now: Long): Long? {
        val minute = now - now % 60_000L
        return when (choice) {
            "snooze-10" -> minute + 10 * 60_000L
            "snooze-60" -> minute + 60 * 60_000L
            "snooze-tomorrow" -> Calendar.getInstance().apply {
                timeInMillis = now
                add(Calendar.DAY_OF_YEAR, 1)
                set(Calendar.HOUR_OF_DAY, 9)
                set(Calendar.MINUTE, 0)
                set(Calendar.SECOND, 0)
                set(Calendar.MILLISECOND, 0)
            }.timeInMillis
            else -> null
        }
    }

    /**
     * Keeps the note of a tapped notification. Ignores other intents, Android
     * replaying one, and the same action sent by another app (it doesn't know TapToken).
     */
    fun offer(context: Context, intent: Intent?) {
        if (intent == null || intent.action != ACTION_OPEN) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (!TapToken.matches(context, intent)) return
        val note = Intents.string(intent, EXTRA_NOTE) ?: return
        synchronized(this) { tapped = note }
    }

    fun hasTapped(): Boolean = synchronized(this) { tapped != null }

    fun takeTapped(): String? = synchronized(this) {
        val note = tapped
        tapped = null
        note
    }

    // ---- storage ----

    private fun load(context: Context, key: String = KEY): List<Alarm> {
        val text = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(key, null) ?: return emptyList()
        return try {
            val list = JSONArray(text)
            (0 until list.length()).map { i ->
                val o = list.getJSONObject(i)
                Alarm(o.getInt("id"), o.getLong("at"), o.optString("title"), o.optString("body"), o.optString("note"))
            }
        } catch (e: Exception) {
            emptyList()
        }
    }

    private fun save(context: Context, alarms: List<Alarm>, key: String = KEY) {
        val list = JSONArray()
        for (a in alarms) {
            list.put(
                JSONObject()
                    .put("id", a.id)
                    .put("at", a.at)
                    .put("title", a.title)
                    .put("body", a.body)
                    .put("note", a.note),
            )
        }
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(key, list.toString()).apply()
    }

    // ---- alarms ----

    /** One alarm per minute (reminders are per minute); extras don't tell PendingIntents apart. */
    private fun alarmIntent(context: Context, at: Long, flag: Int): PendingIntent? {
        val intent = Intent(context, ReminderReceiver::class.java).setAction(ACTION_FIRE).putExtra(EXTRA_AT, at)
        return PendingIntent.getBroadcast(context, (at / 60_000L).toInt(), intent, flag or PendingIntent.FLAG_IMMUTABLE)
    }

    private fun arm(context: Context, at: Long) {
        val am = context.getSystemService(AlarmManager::class.java) ?: return
        val pi = alarmIntent(context, at, PendingIntent.FLAG_UPDATE_CURRENT) ?: return
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && !am.canScheduleExactAlarms()) {
                am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
            } else {
                am.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
            }
        } catch (e: SecurityException) {
            am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, pi)
        }
    }

    private fun cancel(context: Context, at: Long) {
        val pi = alarmIntent(context, at, PendingIntent.FLAG_NO_CREATE) ?: return
        context.getSystemService(AlarmManager::class.java)?.cancel(pi)
        pi.cancel()
    }

    // ---- notifications ----

    private fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        if (nm.getNotificationChannel(CHANNEL) != null) return
        val channel = NotificationChannel(CHANNEL, "Reminders", NotificationManager.IMPORTANCE_HIGH)
        channel.description = "Reminders you set in your notes (⏰)"
        nm.createNotificationChannel(channel)
    }

    @SuppressLint("MissingPermission") // checked: areNotificationsEnabled
    private fun show(context: Context, a: Alarm) {
        val nm = NotificationManagerCompat.from(context)
        if (!nm.areNotificationsEnabled()) return
        ensureChannel(context)
        val open = Intent(context, MainActivity::class.java).apply {
            action = ACTION_OPEN
            putExtra(EXTRA_NOTE, a.note)
            putExtra(TapToken.EXTRA, TapToken.get(context))
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val tap = PendingIntent.getActivity(
            context,
            a.id,
            open,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        // What a locked phone shows when Android hides notification contents
        // there: "Reminder" and the time, not the note's title or lines.
        val onLockScreen = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_reminder)
            .setContentTitle(context.getString(R.string.reminder_public_title))
            .setContentText(publicTime(context, a.at))
            .setWhen(a.at)
            .setShowWhen(true)
            .setCategory(NotificationCompat.CATEGORY_REMINDER)
            .build()
        val builder = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_reminder)
            .setContentTitle(a.title)
            .setContentText(a.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(a.body))
            .setWhen(a.at)
            .setShowWhen(true)
            .setCategory(NotificationCompat.CATEGORY_REMINDER)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(onLockScreen)
            .setAutoCancel(true)
            .setContentIntent(tap)
        for ((choice, label) in SNOOZE_CHOICES) {
            // One PendingIntent per notification and button (told apart by the data).
            val snooze = Intent(context, ReminderReceiver::class.java).apply {
                action = ACTION_SNOOZE
                data = Uri.parse("notter-snooze://${a.id}/$choice")
                putExtra(EXTRA_ID, a.id)
                putExtra(EXTRA_TITLE, a.title)
                putExtra(EXTRA_BODY, a.body)
                putExtra(EXTRA_NOTE, a.note)
                putExtra(EXTRA_CHOICE, choice)
            }
            val pi = PendingIntent.getBroadcast(context, 0, snooze, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
            builder.addAction(0, label, pi)
        }
        val notification = builder.build()
        try {
            nm.notify(a.id, notification)
        } catch (e: SecurityException) {
            // Notifications were just turned off.
        }
    }

    /** "9:00 AM" today, else with the day ("Dec 1, 9:00 AM"), in the phone's format. */
    private fun publicTime(context: Context, at: Long): String =
        if (DateUtils.isToday(at)) {
            DateFormat.getTimeFormat(context).format(Date(at))
        } else {
            DateUtils.formatDateTime(context, at, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_MONTH)
        }
}

/**
 * Alarms going off, and re-arming them after a restart or an app update.
 * After an update the home-screen widgets are drawn again too (NotterWidgets.refreshAll).
 */
class ReminderReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        when (intent.action) {
            ReminderAlarms.ACTION_FIRE -> {
                val at = try { intent.getLongExtra(ReminderAlarms.EXTRA_AT, 0L) } catch (e: Exception) { 0L }
                ReminderAlarms.fire(app, at)
            }
            ReminderAlarms.ACTION_SNOOZE -> ReminderAlarms.snooze(app, intent)
            Intent.ACTION_MY_PACKAGE_REPLACED -> {
                ReminderAlarms.restore(app)
                try {
                    NotterWidgets.refreshAll(app)
                } catch (e: Exception) {
                    // No widgets service on this device.
                }
            }
            Intent.ACTION_BOOT_COMPLETED,
            "android.intent.action.QUICKBOOT_POWERON",
            "android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED" -> ReminderAlarms.restore(app)
        }
    }
}
