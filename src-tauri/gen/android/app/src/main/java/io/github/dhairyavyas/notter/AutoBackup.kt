package io.github.dhairyavyas.notter

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract
import androidx.documentfile.provider.DocumentFile
import java.io.File

/**
 * Automatic daily backups on the phone (src-tauri/src/autobackup.rs): the
 * folder picked with Android's folder picker (kept with a lasting permission),
 * and copying each day's zip there. Only files named like "Notter daily backup
 * 2026-12-09.zip" are ever replaced or deleted; the newest `keep` stay (a
 * "Notter backup …" made by hand is never touched).
 */
object AutoBackup {
    private const val PREFS = "notter_autobackup"
    private const val KEY_TREE = "tree"
    private val BACKUP = Regex("^Notter daily backup \\d{4}-\\d{2}-\\d{2}\\.zip$")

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

    /**
     * The folder's path on the phone's own storage ("/storage/emulated/0/
     * Documents/Backups"), or null for another place (an SD card, a cloud app).
     */
    fun path(uri: Uri): String? = try {
        val id = DocumentsContract.getTreeDocumentId(uri)
        if (id.startsWith("primary:")) {
            File(Environment.getExternalStorageDirectory(), id.removePrefix("primary:")).absolutePath
        } else {
            null
        }
    } catch (e: Exception) {
        null
    }

    /** Whether `dir` is the folder `notes` or inside it. */
    fun inside(dir: String, notes: String): Boolean {
        val d = File(dir).absolutePath.trimEnd('/') + "/"
        val n = File(notes).absolutePath.trimEnd('/') + "/"
        return d.startsWith(n)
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
        // Written under another name first: a copy that fails half-way never
        // looks like a backup (nor replaces today's).
        val partialName = "$name.partial"
        dir.findFile(partialName)?.delete()
        val partial = dir.createFile("application/octet-stream", partialName)
            ?: throw IllegalStateException("The backup couldn't be saved in the folder.")
        try {
            val out = context.contentResolver.openOutputStream(partial.uri)
                ?: throw IllegalStateException("The backup couldn't be saved in the folder.")
            out.use { o -> File(path).inputStream().use { it.copyTo(o) } }
            dir.findFile(name)?.delete()
            if (!partial.renameTo(name)) throw IllegalStateException("The backup couldn't be named in the folder.")
        } catch (e: Exception) {
            partial.delete()
            throw e
        }
        val backups = dir.listFiles()
            .mapNotNull { f -> f.name?.takeIf { BACKUP.matches(it) }?.let { f to it } }
            .sortedByDescending { it.second }
        for ((f, _) in backups.drop(keep)) f.delete()
    }
}
