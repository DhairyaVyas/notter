package io.github.dhairyavyas.notter

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.FileProvider
import androidx.documentfile.provider.DocumentFile
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class ShareFileArgs {
    lateinit var path: String
    var mime: String = "application/zip"
    var title: String = "Share"
}

@InvokeArg
class OpenFileArgs {
    lateinit var path: String
}

@InvokeArg
class ImportFolderArgs {
    lateinit var dest: String
}

@InvokeArg
class ReminderAlarmArg {
    var id: Int = 0
    var at: Long = 0
    var title: String = ""
    var body: String = ""
    var note: String = ""
}

@InvokeArg
class ScheduleRemindersArgs {
    var alarms: List<ReminderAlarmArg> = listOf()
    /** Reminder notifications are on (off: snoozed ones are forgotten too). */
    var enabled: Boolean = true
}

@InvokeArg
class ChooseBackupFolderArgs {
    var notes: String = ""
}

@InvokeArg
class SaveBackupArgs {
    var path: String = ""
    var name: String = ""
    var keep: Int = 10
}

@InvokeArg
class BiometricEnableArgs {
    var password: String = ""
}

@InvokeArg
class UpdateWidgetsArgs {
    var data: String = ""
}

@InvokeArg
class NotificationPermissionArgs {
    var request: Boolean = false
}

@InvokeArg
class SecureArgs {
    var secure: Boolean = false
}

@InvokeArg
class BarsThemeArgs {
    var dark: Boolean = false
}

@InvokeArg
class PrintArgs {
    var title: String = ""
}

@InvokeArg
class BackgroundSyncArgs {
    var on: Boolean = false
}

private const val NOTIFICATIONS = "notifications"

/**
 * Android-only helpers: the share sheet (for exports), picking a folder to
 * import, text shared to Notter from other apps (see ShareInbox), reminder
 * notifications (see ReminderAlarms), room for the system bars and keyboard
 * (see SystemBars), keeping locked notes private (see Privacy.kt), and
 * printing (see Printing.kt).
 */
@TauriPlugin(
    permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = NOTIFICATIONS)],
)
class NotterPlugin(private val activity: Activity) : Plugin(activity) {
    private var importDest: String? = null
    private var webView: android.webkit.WebView? = null

    @Command
    fun shareFile(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(ShareFileArgs::class.java)
            val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", File(args.path))
            val send = Intent(Intent.ACTION_SEND).apply {
                type = args.mime
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(send, args.title).apply {
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                // Notter takes shared text too; don't offer it in its own share sheet.
                putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(ComponentName(activity, MainActivity::class.java)))
            }
            activity.startActivity(chooser)
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: "Couldn't open the share sheet")
        }
    }

    /** Opens a file (a copy in the cache) in the app the phone uses for its type, e.g. a PDF viewer. */
    @Command
    fun openFile(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(OpenFileArgs::class.java)
            val file = File(args.path)
            val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
                ?: "application/octet-stream"
            val view = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(view)
            invoke.resolve()
        } catch (e: ActivityNotFoundException) {
            invoke.reject("No app on this phone can open this kind of file. Install one (for example a PDF viewer) and try again.")
        } catch (e: Exception) {
            invoke.reject(e.message ?: "Couldn't open the file")
        }
    }

    /** Text shared to Notter since the last call: `{ shares: [{ text, subject? }] }`, each share once. */
    @Command
    fun takeShares(invoke: Invoke) {
        val shares = ShareInbox.takeAll()
        Thread {
            val list = JSArray()
            for (s in shares) {
                val file = s.file
                val text = if (s.text.isBlank() && file != null) ShareInbox.readText(activity, file) ?: "" else s.text
                if (text.isBlank() && s.subject.isNullOrBlank()) continue
                val item = JSObject()
                item.put("text", text)
                item.put("subject", s.subject)
                list.put(item)
            }
            val ret = JSObject()
            ret.put("shares", list)
            invoke.resolve(ret)
        }.start()
    }

    /** Something was shared, or a reminder tapped, while Notter is running: tell the app (it then calls takeShares / takeReminderTap). */
    override fun onNewIntent(intent: Intent) {
        if (ShareInbox.hasPending()) trigger("share", JSObject())
        if (ReminderAlarms.hasTapped()) trigger("reminder", JSObject())
        if (NotterWidgets.hasPending()) trigger("widget", JSObject())
    }

    override fun load(webView: android.webkit.WebView) {
        this.webView = webView
        // A notes list widget was set to show another folder while Notter runs: ask for its notes.
        NotterWidgets.onSourcesChanged = { trigger("widgets", JSObject()) }
        // The status bar, navigation bar or keyboard changed: the page makes room (SystemBars.kt).
        SystemBars.onChange = { SystemBars.current?.let { trigger("insets", it.toJson()) } }
        // A minute in the background: lock the locked notes (BackgroundLock in Privacy.kt).
        BackgroundLock.onLock = { trigger("backgroundLock", JSObject()) }
        // Widgets placed by an older Notter get taps that carry TapToken.
        Thread {
            try {
                NotterWidgets.refreshAll(activity.applicationContext)
            } catch (e: Exception) {
                // No widgets service on this device.
            }
        }.start()
    }

    /** `{ top, right, bottom, left }` in CSS pixels: room the page leaves for the system bars (none known yet: `{}`). */
    @Command
    fun systemInsets(invoke: Invoke) {
        invoke.resolve(SystemBars.current?.toJson() ?: JSObject())
    }

    /** `{ secure }`: a locked note is open, keep the screen out of screenshots and the recent-apps preview. */
    @Command
    fun setSecure(invoke: Invoke) {
        val args = invoke.parseArgs(SecureArgs::class.java)
        SecureScreen.set(Screen.now(activity), args.secure)
        invoke.resolve()
    }

    /** `{ dark }`: the app's theme now, so the status and navigation bar icons stay readable. */
    @Command
    fun setSystemBarsDark(invoke: Invoke) {
        val args = invoke.parseArgs(BarsThemeArgs::class.java)
        SystemBars.setDark(Screen.now(activity), args.dark)
        invoke.resolve()
    }

    /**
     * `{ title }`: Android's print dialog (printers and "Save as PDF") for the
     * page as it shows now. Answers when Android is done with the page, so the
     * app shows the print version until then (see Printing.kt).
     */
    @Command
    fun printPage(invoke: Invoke) {
        val args = invoke.parseArgs(PrintArgs::class.java)
        val view = webView
        if (view == null) {
            invoke.reject("Printing isn't ready yet. Please try again.")
            return
        }
        val screen = Screen.now(activity)
        screen.runOnUiThread {
            try {
                Printing.print(screen, view, Printing.jobName(args.title)) { invoke.resolve() }
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Couldn't open printing")
            }
        }
    }

    /** What the notes list widgets show (JSON from the app, see Widgets.kt). */
    @Command
    fun updateWidgets(invoke: Invoke) {
        val args = invoke.parseArgs(UpdateWidgetsArgs::class.java)
        NotterWidgets.saveData(activity.applicationContext, args.data)
        invoke.resolve()
    }

    /** The countdown and Today widgets: what's coming up (reminders.rs agenda_json). */
    @Command
    fun updateAgenda(invoke: Invoke) {
        val args = invoke.parseArgs(UpdateWidgetsArgs::class.java)
        NotterWidgets.saveAgenda(activity.applicationContext, args.data)
        invoke.resolve()
    }

    /** `{ lists, folders }`: a notes list widget is on the home screen, and the folders they show. */
    @Command
    fun widgetSources(invoke: Invoke) {
        val (lists, folders) = NotterWidgets.sources(activity.applicationContext)
        val ret = JSObject()
        ret.put("lists", lists)
        ret.put("folders", JSArray(folders))
        invoke.resolve(ret)
    }

    /** The widget tap since the last call: `{ what, note?, folder? }` (none: no `what`). */
    @Command
    fun takeWidgetAction(invoke: Invoke) {
        val ret = JSObject()
        NotterWidgets.take()?.let {
            ret.put("what", it.what)
            it.note?.let { n -> ret.put("note", n) }
            it.folder?.let { f -> ret.put("folder", f) }
        }
        invoke.resolve(ret)
    }

    /** The reminders coming up (they replace the ones handed over before). */
    @Command
    fun scheduleReminders(invoke: Invoke) {
        val args = invoke.parseArgs(ScheduleRemindersArgs::class.java)
        val alarms = args.alarms.map { ReminderAlarms.Alarm(it.id, it.at, it.title, it.body, it.note) }
        ReminderAlarms.replace(activity.applicationContext, alarms)
        if (!args.enabled) ReminderAlarms.forgetSnoozed(activity.applicationContext)
        invoke.resolve()
    }

    /** The note of the reminder notification tapped since the last call: `{ note }` (none: no `note`). */
    @Command
    fun takeReminderTap(invoke: Invoke) {
        val ret = JSObject()
        ReminderAlarms.takeTapped()?.let { ret.put("note", it) }
        invoke.resolve(ret)
    }

    /**
     * `{ granted }`: notifications can be shown. With `request`, asks first
     * (Android 13+; Android asks at most twice, after that only the settings help).
     */
    @Command
    fun notificationPermission(invoke: Invoke) {
        val args = invoke.parseArgs(NotificationPermissionArgs::class.java)
        if (args.request &&
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            getPermissionState(NOTIFICATIONS) != PermissionState.GRANTED
        ) {
            requestPermissionForAlias(NOTIFICATIONS, invoke, "notificationPermissionResult")
        } else {
            resolvePermission(invoke)
        }
    }

    @PermissionCallback
    private fun notificationPermissionResult(invoke: Invoke) {
        resolvePermission(invoke)
    }

    private fun resolvePermission(invoke: Invoke) {
        val ret = JSObject()
        ret.put("granted", NotificationManagerCompat.from(activity).areNotificationsEnabled())
        invoke.resolve(ret)
    }

    /** `{ on }`: sync is set up, so it runs while Notter is closed too (see BackgroundSync), or isn't. */
    @Command
    fun setBackgroundSync(invoke: Invoke) {
        val args = invoke.parseArgs(BackgroundSyncArgs::class.java)
        try {
            BackgroundSync.schedule(activity.applicationContext, args.on)
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: "Couldn't schedule the background sync")
        }
    }

    /** Fingerprint unlock (Biometric.kt): `{ available, enabled }`. */
    @Command
    fun biometricStatus(invoke: Invoke) {
        val ret = JSObject()
        ret.put("available", BiometricUnlock.available(activity))
        ret.put("enabled", BiometricUnlock.enabled(activity))
        invoke.resolve(ret)
    }

    /** Turns fingerprint unlock on for `password` (already checked by the app), after a fingerprint check. */
    @Command
    fun biometricEnable(invoke: Invoke) {
        val args = invoke.parseArgs(BiometricEnableArgs::class.java)
        activity.runOnUiThread {
            BiometricUnlock.enable(activity, args.password) { error ->
                if (error == null) invoke.resolve() else invoke.reject(error)
            }
        }
    }

    /** `{ password }` after a fingerprint check; `{}` when the person chose to type it; rejects with what went wrong. */
    @Command
    fun biometricUnlock(invoke: Invoke) {
        activity.runOnUiThread {
            BiometricUnlock.unlock(activity) { password, error ->
                when {
                    password != null -> invoke.resolve(JSObject().apply { put("password", password) })
                    error != null -> invoke.reject(error)
                    else -> invoke.resolve(JSObject())
                }
            }
        }
    }

    @Command
    fun biometricDisable(invoke: Invoke) {
        BiometricUnlock.disable(activity)
        invoke.resolve()
    }

    /** `{ scheduled, lastRun, ran, message, unrestricted }` (see BackgroundSync.status). */
    @Command
    fun backgroundSyncStatus(invoke: Invoke) {
        invoke.resolve(JSObject(BackgroundSync.status(activity).toString()))
    }

    /**
     * Asks Android to let Notter sync in the background without holding it
     * back to save battery (its own "Allow" dialog; else the battery settings).
     * Answers with the status when the user comes back.
     */
    @Command
    fun allowBackgroundSync(invoke: Invoke) {
        val pkg = activity.packageName
        val intents = listOf(
            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$pkg")),
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$pkg")),
        )
        for (intent in intents) {
            try {
                startActivityForResult(invoke, intent, "allowBackgroundSyncResult")
                return
            } catch (e: ActivityNotFoundException) {
                // This phone has no such screen: try the next one.
            } catch (e: SecurityException) {
                // Not allowed here: try the next one.
            }
        }
        invoke.reject("Couldn't open Android's settings. Set Notter's battery use to Unrestricted in Settings > Apps > Notter.")
    }

    @ActivityCallback
    fun allowBackgroundSyncResult(invoke: Invoke, result: ActivityResult) {
        invoke.resolve(JSObject(BackgroundSync.status(activity).toString()))
    }

    /** `{ supported, granted, documents }`: a visible notes folder is possible, "All files access" is allowed, the Documents folder (see StorageAccess). */
    @Command
    fun storageAccess(invoke: Invoke) {
        invoke.resolve(StorageAccess.state())
    }

    /** Opens Android's "All files access" screen for Notter; answers `{ granted }` when the user comes back. */
    @Command
    fun requestStorageAccess(invoke: Invoke) {
        if (!StorageAccess.supported() || StorageAccess.granted()) {
            invoke.resolve(StorageAccess.state())
            return
        }
        for (intent in StorageAccess.settingsIntents(activity)) {
            try {
                startActivityForResult(invoke, intent, "storageAccessResult")
                return
            } catch (e: ActivityNotFoundException) {
                // This phone has no such screen: try the next one.
            }
        }
        invoke.reject("Couldn't open Android's settings. Allow \"All files access\" for Notter in Settings > Apps.")
    }

    @ActivityCallback
    fun storageAccessResult(invoke: Invoke, result: ActivityResult) {
        // The settings screen gives no result of its own: ask again.
        invoke.resolve(StorageAccess.state())
    }

    /** Back on the top screen: Notter goes to the background (not closed), like other apps. */
    @Command
    fun moveToBack(invoke: Invoke) {
        Screen.now(activity).moveTaskToBack(true)
        invoke.resolve()
    }

    /** Opens Android's notification settings for Notter. */
    @Command
    fun openNotificationSettings(invoke: Invoke) {
        try {
            val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
            } else {
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + activity.packageName))
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: "Couldn't open the settings")
        }
    }

    /**
     * Settings → Backup: Android's folder picker. `{ name }`, or `{}` if
     * cancelled; refused for a folder inside the notes folder (`notes`).
     */
    @Command
    fun chooseBackupFolder(invoke: Invoke) {
        backupNotes = invoke.parseArgs(ChooseBackupFolderArgs::class.java).notes
        startActivityForResult(invoke, Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), "chooseBackupFolderResult")
    }

    private var backupNotes: String = ""

    @ActivityCallback
    fun chooseBackupFolderResult(invoke: Invoke, result: ActivityResult) {
        val tree = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || tree == null) {
            invoke.resolve(JSObject())
            return
        }
        val picked = AutoBackup.path(tree)
        if (picked != null && backupNotes.isNotEmpty() && AutoBackup.inside(picked, backupNotes)) {
            invoke.reject("Choose a folder outside the notes folder for the backups.")
            return
        }
        try {
            AutoBackup.setTree(activity, tree)
            invoke.resolve(JSObject().apply { put("name", AutoBackup.name(activity, tree)) })
        } catch (e: Exception) {
            invoke.reject(e.message ?: "That folder can't be used.")
        }
    }

    /** Copies today's backup zip into the folder picked (AutoBackup.save). */
    @Command
    fun saveBackup(invoke: Invoke) {
        val args = invoke.parseArgs(SaveBackupArgs::class.java)
        Thread {
            try {
                AutoBackup.save(activity.applicationContext, args.path, args.name, args.keep)
                invoke.resolve()
            } catch (e: Exception) {
                invoke.reject(e.message ?: "The backup couldn't be saved.")
            }
        }.start()
    }

    @Command
    fun importFolder(invoke: Invoke) {
        val args = invoke.parseArgs(ImportFolderArgs::class.java)
        importDest = args.dest
        startActivityForResult(invoke, Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), "importFolderResult")
    }

    @ActivityCallback
    fun importFolderResult(invoke: Invoke, result: ActivityResult) {
        val tree = result.data?.data
        val dest = importDest
        if (result.resultCode != Activity.RESULT_OK || tree == null || dest == null) {
            invoke.reject("cancelled")
            return
        }
        Thread {
            try {
                var count = 0
                val images = listOf(".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg")
                val root = File(dest).canonicalFile
                // The names come from the app behind the picked folder: only plain
                // names, and only files that end up inside the import folder.
                fun copyDir(dir: DocumentFile, target: File, depth: Int) {
                    if (depth > FolderImport.MAX_DEPTH) return
                    for (child in dir.listFiles()) {
                        val name = child.name ?: continue
                        if (name.startsWith(".") || !FolderImport.isPlainName(name)) continue
                        if (child.isDirectory) {
                            val sub = File(target, name)
                            if (FolderImport.isInside(root, sub)) copyDir(child, sub, depth + 1)
                            continue
                        }
                        val lower = name.lowercase()
                        val isNote = lower.endsWith(".md") || lower.endsWith(".markdown")
                        if (!isNote && images.none { lower.endsWith(it) }) continue
                        var out = File(target, name)
                        var n = 2
                        while (out.exists()) {
                            out = File(target, name.substringBeforeLast('.') + " $n." + name.substringAfterLast('.'))
                            n++
                        }
                        if (!FolderImport.isInside(root, out)) continue
                        target.mkdirs()
                        activity.contentResolver.openInputStream(child.uri)?.use { input ->
                            out.outputStream().use { input.copyTo(it) }
                        }
                        if (isNote) count++
                    }
                }
                DocumentFile.fromTreeUri(activity, tree)?.let { copyDir(it, root, 0) }
                val ret = JSObject()
                ret.put("count", count)
                invoke.resolve(ret)
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Import failed")
            }
        }.start()
    }
}
