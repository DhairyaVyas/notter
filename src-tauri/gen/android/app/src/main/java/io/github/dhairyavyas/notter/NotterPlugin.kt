package io.github.dhairyavyas.notter

import android.app.Activity
import android.content.Intent
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import androidx.documentfile.provider.DocumentFile
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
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
class ImportFolderArgs {
    lateinit var dest: String
}

/** Android-only helpers: the share sheet (for exports) and picking a folder to import. */
@TauriPlugin
class NotterPlugin(private val activity: Activity) : Plugin(activity) {
    private var importDest: String? = null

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
            }
            activity.startActivity(chooser)
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message ?: "Couldn't open the share sheet")
        }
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
                fun copyDir(dir: DocumentFile, target: File) {
                    for (child in dir.listFiles()) {
                        val name = child.name ?: continue
                        if (name.startsWith(".")) continue
                        if (child.isDirectory) {
                            copyDir(child, File(target, name))
                            continue
                        }
                        val lower = name.lowercase()
                        val isNote = lower.endsWith(".md") || lower.endsWith(".markdown")
                        if (!isNote && images.none { lower.endsWith(it) }) continue
                        target.mkdirs()
                        var out = File(target, name)
                        var n = 2
                        while (out.exists()) {
                            out = File(target, name.substringBeforeLast('.') + " $n." + name.substringAfterLast('.'))
                            n++
                        }
                        activity.contentResolver.openInputStream(child.uri)?.use { input ->
                            out.outputStream().use { input.copyTo(it) }
                        }
                        if (isNote) count++
                    }
                }
                DocumentFile.fromTreeUri(activity, tree)?.let { copyDir(it, File(dest)) }
                val ret = JSObject()
                ret.put("count", count)
                invoke.resolve(ret)
            } catch (e: Exception) {
                invoke.reject(e.message ?: "Import failed")
            }
        }.start()
    }
}
