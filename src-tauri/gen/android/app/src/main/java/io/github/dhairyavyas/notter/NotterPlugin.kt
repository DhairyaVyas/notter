package io.github.dhairyavyas.notter

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import androidx.documentfile.provider.DocumentFile
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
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

/**
 * Android-only helpers: the share sheet (for exports), picking a folder to
 * import, and text shared to Notter from other apps (see ShareInbox).
 */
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

    /** Something was shared while Notter is running: tell the app (it then calls takeShares). */
    override fun onNewIntent(intent: Intent) {
        if (ShareInbox.hasPending()) trigger("share", JSObject())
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
