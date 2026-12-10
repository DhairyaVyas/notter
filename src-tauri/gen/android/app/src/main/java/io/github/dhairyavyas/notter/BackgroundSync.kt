package io.github.dhairyavyas.notter

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.os.PowerManager
import android.util.Log
import org.json.JSONArray
import org.json.JSONObject

/**
 * Sync while Notter is closed (src-tauri/src/background_sync.rs). Android runs
 * [SyncJob] about every 30 minutes when the phone is online and its battery
 * isn't low. The app turns it on when sync is set up and off when it isn't
 * (NotterPlugin.setBackgroundSync). Only the framework's JobScheduler.
 */
object BackgroundSync {
    const val JOB_ID = 7301
    private const val PERIOD_MS = 30L * 60 * 1000
    private const val FLEX_MS = 10L * 60 * 1000
    const val TAG = "NotterSync"
    private const val PREFS = "notter_background_sync"

    /** The periodic job on (sync is set up) or off. */
    fun schedule(context: Context, on: Boolean) {
        val jobs = context.getSystemService(JobScheduler::class.java) ?: return
        if (!on) {
            jobs.cancel(JOB_ID)
            return
        }
        // Already there: keep its timing.
        val pending = jobs.getPendingJob(JOB_ID)
        if (pending != null && pending.isPeriodic && pending.intervalMillis == PERIOD_MS && pending.isPersisted) return
        val job = JobInfo.Builder(JOB_ID, ComponentName(context, SyncJob::class.java))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
            .setPersisted(true)
            .setPeriodic(PERIOD_MS, FLEX_MS)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) job.setRequiresBatteryNotLow(true)
        jobs.schedule(job.build())
    }

    /**
     * One sync, made the way the app makes it, then the home-screen widgets
     * and the reminder alarms get what it changed. On a worker thread.
     */
    fun run(context: Context) {
        val app = context.applicationContext
        // Notter's screen starts Rust's side itself (MainActivity): before it
        // has, the secure store is set up here, never both at once.
        val appStarted = synchronized(NativeGate) {
            if (!NativeGate.appStarted) NotterNative.prepare(app)
            NativeGate.appStarted
        }
        val folders = JSONArray(NotterWidgets.sources(app).second).toString()
        val answer = NotterNative.backgroundSync(
            app.dataDir.absolutePath,
            identifier(app),
            StorageAccess.granted(),
            appStarted,
            folders,
        ) ?: return
        val out = JSONObject(answer)
        Log.i(TAG, "background sync: " + (if (out.optBoolean("ran")) "done, " else "not run, ") + out.optString("message"))
        remember(app, out.optBoolean("ran"), if (out.isNull("message")) "" else out.optString("message"))
        if (!out.optBoolean("ran")) return
        if (!out.isNull("widgets")) NotterWidgets.saveData(app, out.getString("widgets"))
        if (out.has("agenda") && !out.isNull("agenda")) NotterWidgets.saveAgenda(app, out.getString("agenda"))
        if (out.has("remindersOn") && !out.optBoolean("remindersOn", true) && out.optBoolean("ran")) ReminderAlarms.forgetSnoozed(app)
        out.optJSONArray("alarms")?.let { list ->
            val alarms = (0 until list.length()).map { i ->
                val a = list.getJSONObject(i)
                ReminderAlarms.Alarm(a.getInt("id"), a.getLong("at"), a.getString("title"), a.getString("body"), a.getString("note"))
            }
            ReminderAlarms.replace(app, alarms)
        }
    }

    /** What the last run did (Settings > Sync shows it). */
    fun remember(context: Context, ran: Boolean, message: String) {
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putLong("at", System.currentTimeMillis())
            .putBoolean("ran", ran)
            .putString("message", message.take(300))
            .apply()
    }

    /**
     * `{ scheduled, lastRun, ran, message, unrestricted }`: the job is set up,
     * when it last ran (0: not yet) and what it did, and whether Android lets
     * Notter run in the background without holding it back to save battery.
     */
    fun status(context: Context): JSONObject {
        val app = context.applicationContext
        val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val pending = app.getSystemService(JobScheduler::class.java)?.getPendingJob(JOB_ID)
        val power = app.getSystemService(PowerManager::class.java)
        return JSONObject()
            .put("scheduled", pending != null)
            .put("lastRun", prefs.getLong("at", 0L))
            .put("ran", prefs.getBoolean("ran", false))
            .put("message", prefs.getString("message", "") ?: "")
            .put("unrestricted", power?.isIgnoringBatteryOptimizations(app.packageName) ?: false)
    }

    /** The app id in Notter's own config (saved passwords are kept under it), as its start-up reads it. */
    private fun identifier(context: Context): String = try {
        val config = context.assets.open("tauri.conf.json").bufferedReader().use { it.readText() }
        JSONObject(config).optString("identifier", context.packageName)
    } catch (e: Exception) {
        context.packageName
    }
}

/** Android's periodic sync job (see BackgroundSync). */
class SyncJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        Thread({
            try {
                BackgroundSync.run(applicationContext)
            } catch (e: Throwable) {
                Log.w(BackgroundSync.TAG, "background sync failed", e)
                BackgroundSync.remember(applicationContext, false, "It stopped with an error: " + (e.message ?: e.javaClass.simpleName))
            }
            jobFinished(params, false)
        }, "notter-background-sync").start()
        return true
    }

    /** Stopped early (offline, battery low): the next period tries again. */
    override fun onStopJob(params: JobParameters): Boolean = false
}

/**
 * Whether Notter's screen has started in this process. Its start-up gives
 * Rust's side the Android context, which may happen only once at a time:
 * MainActivity sets this (under this lock) before that, and the job prepares
 * the context itself only while it isn't set.
 */
object NativeGate {
    @Volatile
    var appStarted = false
}

/** Notter's Rust side (libnotter_lib.so, see src-tauri/src/background_sync.rs). */
object NotterNative {
    init {
        System.loadLibrary("notter_lib")
    }

    /** Sets up the secure store (saved sync password and passphrase) without Notter's screen. */
    @JvmStatic
    external fun prepare(context: Context): Boolean

    /** One sync; the outcome as JSON: `{ ran, message, widgets, alarms }`. */
    @JvmStatic
    external fun backgroundSync(dataDir: String, identifier: String, access: Boolean, appStarted: Boolean, folders: String): String?
}
