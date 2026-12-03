package io.github.dhairyavyas.notter

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.Settings
import app.tauri.plugin.JSObject

/**
 * A visible notes folder (Documents/Notter, see notes_place.rs) needs
 * Android's "All files access" for Notter (Android 11 and newer): other apps
 * then see and edit the same files.
 */
object StorageAccess {
    fun supported(): Boolean = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R

    /** "All files access" is allowed. */
    fun granted(): Boolean = supported() && Environment.isExternalStorageManager()

    /** `{ supported, granted, documents }`: documents is the phone's Documents folder. */
    fun state(): JSObject {
        val ret = JSObject()
        ret.put("supported", supported())
        ret.put("granted", granted())
        @Suppress("DEPRECATION")
        ret.put("documents", Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS).absolutePath)
        return ret
    }

    /** Android's screen to allow "All files access" for Notter (or the list of all apps when that one is missing). */
    fun settingsIntents(context: Context): List<Intent> = listOf(
        Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + context.packageName)),
        Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION),
    )
}
