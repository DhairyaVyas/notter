package io.github.dhairyavyas.notter

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.documentfile.provider.DocumentFile
import java.io.File

/**
 * Automatic daily backups on the phone (src-tauri/src/autobackup.rs): the
 * folder picked with Android's folder picker (kept with a lasting permission),
 * and copying each day's zip there. Only files named like "Notter backup
 * 2026-12-09.zip" are ever replaced or deleted; the newest `keep` stay.
 */
object AutoBackup {
    private const val PREFS = "notter_autobackup"
    private const val KEY_TREE = "tree"
    private val BACKUP = Regex("^Notter backup \\d{4}-\\d{2}-\\d{2}\\.zip$")

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** Keeps the folder picked (and lets go of the one before). */
    fun setTree(context: Context, uri: Uri) {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        context.contentResolver.takePersistableUriPermission(uri, flags)
        prefs(context).getString(KEY_TREE, null)?.let { old ->
            if (old != uri.toString()) {
                try {
                    context.contentResolver.releasePersistableUriPermission(Uri.parse(old), flags)
                } catch (e: Exception) {
                    // Already gone.
                }
            }
        }
        prefs(context).edit().putString(KEY_TREE, uri.toString()).apply()
    }

    /** The folder's name, as the app behind it calls it. */
    fun name(context: Context, uri: Uri): String = DocumentFile.fromTreeUri(context, uri)?.name ?: "Backups"

    /** Copies the zip at `path` into the folder as `name`, then deletes the oldest backups beyond `keep`. */
    fun save(context: Context, path: String, name: String, keep: Int) {
        val tree = prefs(context).getString(KEY_TREE, null) ?: throw IllegalStateException("Choose a folder for the backups first.")
        val dir = DocumentFile.fromTreeUri(context, Uri.parse(tree))
        if (dir == null || !dir.canWrite()) {
            throw IllegalStateException("Notter can't write to the backup folder any more. Choose it again in Settings.")
        }
        if (!BACKUP.matches(name)) throw IllegalArgumentException("Not a backup's name: $name")
        dir.findFile(name)?.delete()
        val file = dir.createFile("application/zip", name.removeSuffix(".zip"))
            ?: throw IllegalStateException("The backup couldn't be saved in the folder.")
        val out = context.contentResolver.openOutputStream(file.uri) ?: throw IllegalStateException("The backup couldn't be saved in the folder.")
        out.use { o -> File(path).inputStream().use { it.copyTo(o) } }
        val backups = dir.listFiles()
            .mapNotNull { f -> f.name?.takeIf { BACKUP.matches(it) }?.let { f to it } }
            .sortedByDescending { it.second }
        for ((f, _) in backups.drop(keep)) f.delete()
    }
}
