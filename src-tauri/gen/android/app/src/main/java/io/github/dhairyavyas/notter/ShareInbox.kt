package io.github.dhairyavyas.notter

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.IntentCompat
import java.io.ByteArrayOutputStream

/**
 * Text shared to Notter from other apps ("Share -> Notter"), waiting for the
 * app to save it as a note. MainActivity puts shares in; NotterPlugin.takeShares
 * hands each one to the app exactly once (the Rust side makes the note).
 */
object ShareInbox {
    class Shared(val text: String, val subject: String?, val file: Uri?)

    private val pending = ArrayList<Shared>()

    /**
     * Keeps what a share intent carries. Ignores other intents, and a share
     * intent that Android replays when Notter is reopened from the recent-apps
     * screen (it was saved the first time).
     */
    fun offer(intent: Intent?) {
        if (intent == null || intent.action != Intent.ACTION_SEND) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString() ?: ""
        val subject = intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()
        // A shared .txt file instead of text: read later, off the UI thread.
        val file = if (text.isBlank()) IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java) else null
        if (text.isBlank() && subject.isNullOrBlank() && file == null) return
        synchronized(pending) { pending.add(Shared(text, subject, file)) }
    }

    fun hasPending(): Boolean = synchronized(pending) { pending.isNotEmpty() }

    /** Everything shared since the last call (and forgets it). */
    fun takeAll(): List<Shared> = synchronized(pending) {
        val all = ArrayList(pending)
        pending.clear()
        all
    }

    /** The text of a shared file, or null if it can't be read or is over 1 MB. */
    fun readText(context: Context, uri: Uri): String? {
        val limit = 1024 * 1024
        return try {
            context.contentResolver.openInputStream(uri)?.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    if (out.size() > limit) return null
                }
                out.toString("UTF-8")
            }
        } catch (e: Exception) {
            null
        }
    }
}
