package io.github.dhairyavyas.notter

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.IntentCompat
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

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
        // (A broken extra reads as missing instead of crashing Notter.)
        val text = Intents.text(intent, Intent.EXTRA_TEXT) ?: ""
        val subject = Intents.text(intent, Intent.EXTRA_SUBJECT)
        // A shared .txt file instead of text: read later, off the UI thread.
        val file = if (text.isBlank()) {
            try {
                IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            } catch (e: Exception) {
                null
            }
        } else {
            null
        }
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

    /** The text of a shared file, or null if it can't be read, isn't text, is over 1 MB or takes too long. */
    fun readText(context: Context, uri: Uri): String? {
        // Only files another app hands over (content://). A file:// address would be
        // read with Notter's own access, so another app could make Notter copy its
        // private files (settings, the password check) into a note that syncs.
        if (uri.scheme != "content" || uri.authority == context.packageName + ".fileprovider") return null
        val type = try { context.contentResolver.getType(uri) } catch (e: Exception) { null }
        if (type != null && !type.startsWith("text/")) return null
        val limit = 1024 * 1024
        val stream = AtomicReference<InputStream?>(null)
        val executor = Executors.newSingleThreadExecutor()
        val task = executor.submit<String?> {
            context.contentResolver.openInputStream(uri)?.use { input ->
                stream.set(input)
                val out = ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                    if (out.size() > limit) return@submit null
                }
                out.toString("UTF-8")
            }
        }
        return try {
            // A sender that never finishes must not hold up later shares.
            task.get(15, TimeUnit.SECONDS)
        } catch (e: Exception) {
            task.cancel(true)
            try { stream.get()?.close() } catch (ignored: Exception) {}
            null
        } finally {
            executor.shutdownNow()
        }
    }
}
