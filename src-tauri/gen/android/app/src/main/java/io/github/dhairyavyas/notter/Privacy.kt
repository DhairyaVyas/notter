package io.github.dhairyavyas.notter

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.WindowManager
import java.security.MessageDigest
import java.security.SecureRandom

/**
 * Locked notes lock again once Notter has been in the background for a minute
 * (Home, another app, the screen turned off). The minute leaves time for what
 * Notter opens itself, such as the photo or file picker, the folder picker for
 * an import, the share sheet or a PDF viewer: coming back sooner keeps the note open.
 *
 * MainActivity reports going to the background and coming back. A timer locks
 * after the minute; if Android paused Notter meanwhile (it often does), coming
 * back after more than a minute locks right away. NotterPlugin passes the lock
 * on to the app (src-tauri/src/mobile.rs locks the session).
 */
object BackgroundLock {
    const val GRACE_MS = 60_000L

    private val handler by lazy { Handler(Looper.getMainLooper()) }

    /** When Notter went to the background (SystemClock.elapsedRealtime, counts sleep); 0 while on screen. */
    private var since = 0L

    /** Set while Notter runs: lock the locked notes now. */
    @Volatile
    var onLock: (() -> Unit)? = null

    private val lockNow = Runnable {
        since = 0L
        onLock?.invoke()
    }

    /** Whether coming back at `now` after going away at `since` (0: never left) must lock. */
    fun dueOnReturn(since: Long, now: Long): Boolean = since != 0L && now - since >= GRACE_MS

    fun background() {
        since = SystemClock.elapsedRealtime()
        handler.removeCallbacks(lockNow)
        handler.postDelayed(lockNow, GRACE_MS)
    }

    fun foreground() {
        handler.removeCallbacks(lockNow)
        val away = since
        since = 0L
        if (dueOnReturn(away, SystemClock.elapsedRealtime())) onLock?.invoke()
    }
}

/**
 * While a locked note is open (and readable), Android keeps the screen out of
 * screenshots, screen recordings and the recent-apps preview (FLAG_SECURE).
 * The app says when (NotterPlugin.setSecure); kept here so a re-created screen gets it too.
 */
/**
 * The Notter screen showing now. Android re-creates the screen when the display
 * size, font size or navigation style changes, but the plugin keeps the
 * activity it started with: window changes made through it (no screenshots,
 * the bar icons) would go to the old, closed screen.
 */
object Screen {
    @Volatile
    private var current: java.lang.ref.WeakReference<Activity>? = null

    fun showing(activity: Activity) {
        current = java.lang.ref.WeakReference(activity)
    }

    fun gone(activity: Activity) {
        if (current?.get() === activity) current = null
    }

    /** The screen showing now, else `fallback`. */
    fun now(fallback: Activity): Activity =
        current?.get()?.takeUnless { it.isFinishing || it.isDestroyed } ?: fallback
}

object SecureScreen {
    @Volatile
    var wanted = false
        private set

    fun set(activity: Activity, secure: Boolean) {
        wanted = secure
        activity.runOnUiThread { apply(activity) }
    }

    fun apply(activity: Activity) {
        if (wanted) {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }
}

/**
 * A random code made once per install and known only to Notter. Its home-screen
 * widgets and reminder notifications carry it, so other apps can't make Notter
 * open notes or make new ones by sending the same kind of intent.
 * (Kept out of backups: see res/xml/backup_rules.xml.)
 */
object TapToken {
    const val EXTRA = "notterToken"
    private const val PREFS = "notter_taps"
    private const val KEY = "token"

    @Volatile
    private var cached: String? = null

    @Synchronized
    fun get(context: Context): String {
        cached?.let { return it }
        val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val token = prefs.getString(KEY, null)?.takeIf { it.length >= 32 } ?: newToken().also {
            prefs.edit().putString(KEY, it).commit()
        }
        cached = token
        return token
    }

    fun newToken(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it) }
    }

    /** `given` is the token (compared in constant time). */
    fun same(given: String?, token: String): Boolean =
        given != null && token.isNotEmpty() && MessageDigest.isEqual(given.toByteArray(), token.toByteArray())

    /** The intent comes from one of Notter's own widgets or notifications. */
    fun matches(context: Context, intent: Intent): Boolean = same(Intents.string(intent, EXTRA), get(context))
}

/** Reading what other apps send without crashing on a broken intent. */
object Intents {
    /**
     * Extras Android can't unpack (another app can send such an intent on
     * purpose) would crash Notter when anything reads them: they're dropped.
     */
    fun dropBrokenExtras(intent: Intent?) {
        if (intent == null) return
        try {
            intent.extras?.isEmpty
        } catch (e: Exception) {
            intent.replaceExtras(null as Bundle?)
        }
    }

    fun string(intent: Intent, key: String): String? = try {
        intent.getStringExtra(key)
    } catch (e: Exception) {
        null
    }

    fun text(intent: Intent, key: String): String? = try {
        intent.getCharSequenceExtra(key)?.toString()
    } catch (e: Exception) {
        null
    }
}
