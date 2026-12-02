package io.github.dhairyavyas.notter

import java.io.File

/**
 * Checks for "Import a folder" (NotterPlugin.importFolderResult). The file and
 * folder names come from whichever app provides the picked folder, so a name
 * like "../../settings.json" must not reach outside the import folder.
 */
object FolderImport {
    /** Folders deeper than this are left out (a provider could nest folders forever). */
    const val MAX_DEPTH = 32

    /**
     * A single file or folder name: not empty, not "." or "..", no "/" or "\"
     * and no NUL. (Dots inside a name, as in "Ideas... v2.md", are fine.)
     */
    fun isPlainName(name: String): Boolean =
        name.isNotEmpty() && name != "." && name != ".." && name.none { it == '/' || it == '\\' || it == '\u0000' }

    /** `file` is inside `root`, after resolving "..", links and the like. */
    fun isInside(root: File, file: File): Boolean = try {
        val r = root.canonicalPath
        val f = file.canonicalPath
        f.startsWith(r + File.separator)
    } catch (e: Exception) {
        false
    }
}
