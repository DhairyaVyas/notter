package io.github.dhairyavyas.notter

import android.app.Activity
import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintManager
import android.webkit.WebView

/**
 * "Print or Save as PDF…": Android's print dialog for the app's own web view,
 * which shows only the note (or the folder's notes) while printing. The
 * dialog offers the printers and "Save as PDF".
 */
object Printing {
    /** The longest print job name taken (it becomes the PDF's suggested file name). */
    private const val MAX_NAME = 80

    /** `title` on one line, without control characters, at most [MAX_NAME] characters. */
    fun jobName(title: String?): String {
        val clean = (title ?: "")
            .map { if (Character.isISOControl(it)) ' ' else it }
            .joinToString("")
            .split(Regex("\\s+"))
            .filter { it.isNotEmpty() }
            .joinToString(" ")
            .take(MAX_NAME)
            .trim()
        return clean.ifEmpty { "Notter" }
    }

    /**
     * Opens the print dialog (call on the UI thread). [done] runs once, when
     * Android is finished with the page: printed, saved, or cancelled. The web
     * view lays the page out and writes it only after the dialog opened (and
     * again when the paper size or the printer changes), so the app keeps
     * showing the print version until then.
     */
    fun print(activity: Activity, webView: WebView, title: String, done: () -> Unit) {
        val manager = activity.getSystemService(Context.PRINT_SERVICE) as PrintManager
        val adapter = WhenFinished(webView.createPrintDocumentAdapter(title), done)
        manager.print(title, adapter, PrintAttributes.Builder().build())
    }

    /** The web view's own adapter, plus a call to `done` when Android is finished with it. */
    private class WhenFinished(
        private val inner: PrintDocumentAdapter,
        private val done: () -> Unit,
    ) : PrintDocumentAdapter() {
        private var finished = false

        override fun onStart() = inner.onStart()

        override fun onLayout(
            oldAttributes: PrintAttributes?,
            newAttributes: PrintAttributes,
            cancellationSignal: CancellationSignal?,
            callback: LayoutResultCallback,
            extras: Bundle?,
        ) = inner.onLayout(oldAttributes, newAttributes, cancellationSignal, callback, extras)

        override fun onWrite(
            pages: Array<out PageRange>,
            destination: ParcelFileDescriptor,
            cancellationSignal: CancellationSignal?,
            callback: WriteResultCallback,
        ) = inner.onWrite(pages, destination, cancellationSignal, callback)

        override fun onFinish() {
            try {
                inner.onFinish()
            } finally {
                if (!finished) {
                    finished = true
                    done()
                }
            }
        }
    }
}
