package io.github.dhairyavyas.notter

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.widget.RemoteViews
import android.widget.RemoteViewsService
import androidx.appcompat.app.AppCompatActivity
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import org.json.JSONArray
import org.json.JSONObject
import java.util.Calendar
import java.util.Date
import java.util.Locale

/**
 * Home-screen widgets:
 *
 * - Notes list (NotesListWidget): the pinned notes, the recent ones or one
 *   folder's, chosen when the widget is added (WidgetConfigActivity) and
 *   changed by tapping its name. Tapping a note opens it; + makes a new note.
 * - Quick buttons (QuickWidget): New note, Today's note, Last note, Search.
 *
 * The app hands over what the lists show whenever the notes change
 * (src/lib/widgets.svelte.ts -> updateWidgets); it's kept in SharedPreferences,
 * so the widgets work while Notter is closed. A tap opens Notter with an
 * action and TapToken (MainActivity -> offer), which the app takes with
 * takeWidgetAction.
 */
object NotterWidgets {
    class Action(val what: String, val note: String?, val folder: String?)

    private const val PREFS = "notter_widgets"
    private const val KEY_DATA = "data"
    const val ACTION_DO = "io.github.dhairyavyas.notter.WIDGET"
    const val EXTRA_DO = "notterDo"
    const val EXTRA_NOTE = "notterNote"
    private const val EXTRA_FOLDER = "notterFolder"

    const val PINNED = "pinned"
    const val RECENT = "recent"
    const val FOLDER = "folder:"

    /** What a tap asked for, until the app takes it. */
    private var pending: Action? = null

    /** Set while Notter runs: a notes list widget now shows another folder (the app sends its notes). */
    @Volatile
    var onSourcesChanged: (() -> Unit)? = null

    // ---- taps ------------------------------------------------------------------------

    /**
     * Keeps the action of a widget tap. Ignores other intents, Android replaying
     * one, and the same action sent by another app (it doesn't know TapToken).
     */
    fun offer(context: Context, intent: Intent?) {
        if (intent == null || intent.action != ACTION_DO) return
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (!TapToken.matches(context, intent)) return
        val what = Intents.string(intent, EXTRA_DO) ?: return
        synchronized(this) {
            pending = Action(what, Intents.string(intent, EXTRA_NOTE), Intents.string(intent, EXTRA_FOLDER))
        }
    }

    fun hasPending(): Boolean = synchronized(this) { pending != null }

    fun take(): Action? = synchronized(this) {
        val p = pending
        pending = null
        p
    }

    /** Opens Notter to do `what` (new, today, last, search, open). */
    fun intentFor(context: Context, what: String, code: Int, folder: String? = null): PendingIntent {
        val i = Intent(context, MainActivity::class.java)
            .setAction(ACTION_DO)
            .putExtra(EXTRA_DO, what)
            .putExtra(TapToken.EXTRA, TapToken.get(context))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (folder != null) i.putExtra(EXTRA_FOLDER, folder)
        // Different data keeps each button's PendingIntent apart.
        i.data = Uri.parse("notter-widget://$what/$code")
        return PendingIntent.getActivity(context, code, i, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    // ---- what the lists show ------------------------------------------------------------

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** From the app: `{ folders: [...], pinned: [note], recent: [note], byFolder: { path: [note] } }`. */
    fun saveData(context: Context, json: String) {
        prefs(context).edit().putString(KEY_DATA, json).apply()
        refreshLists(context)
    }

    fun data(context: Context): JSONObject? =
        prefs(context).getString(KEY_DATA, null)?.let { runCatching { JSONObject(it) }.getOrNull() }

    fun source(context: Context, id: Int): String = prefs(context).getString("source_$id", PINNED) ?: PINNED

    fun setSource(context: Context, id: Int, source: String) {
        prefs(context).edit().putString("source_$id", source).apply()
    }

    fun forget(context: Context, ids: IntArray) {
        val e = prefs(context).edit()
        for (id in ids) e.remove("source_$id")
        e.apply()
    }

    fun listIds(context: Context): IntArray =
        AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, NotesListWidget::class.java))

    /** Whether a notes list widget is on the home screen, and the folders they show. */
    fun sources(context: Context): Pair<Boolean, List<String>> {
        val ids = listIds(context)
        val folders = ids.map { source(context, it) }
            .filter { it.startsWith(FOLDER) }
            .map { it.removePrefix(FOLDER) }
            .distinct()
        return Pair(ids.isNotEmpty(), folders)
    }

    /**
     * Draws every widget again (after an update of Notter, and when it starts),
     * so widgets placed by an older version get taps that carry TapToken.
     */
    fun refreshAll(context: Context) {
        val manager = AppWidgetManager.getInstance(context)
        val quick = manager.getAppWidgetIds(ComponentName(context, QuickWidget::class.java))
        if (quick.isNotEmpty()) QuickWidget.update(context, manager, quick)
        refreshLists(context)
    }

    fun refreshLists(context: Context) {
        val manager = AppWidgetManager.getInstance(context)
        val ids = listIds(context)
        if (ids.isEmpty()) return
        NotesListWidget.update(context, manager, ids)
        @Suppress("DEPRECATION")
        manager.notifyAppWidgetViewDataChanged(ids, R.id.widget_list)
    }

    /** "Pinned", "Recent" or the folder's name ("Work › Meetings"). */
    fun sourceName(context: Context, source: String): String = when {
        source == PINNED -> context.getString(R.string.widget_pinned)
        source == RECENT -> context.getString(R.string.widget_recent)
        source.startsWith(FOLDER) -> source.removePrefix(FOLDER).split('/').joinToString(" › ")
        else -> source
    }

    /** The notes a list shows, or null when the app hasn't sent that folder yet. */
    fun notesOf(context: Context, source: String): JSONArray? {
        val d = data(context) ?: return null
        return when {
            source == PINNED -> d.optJSONArray("pinned")
            source == RECENT -> d.optJSONArray("recent")
            source.startsWith(FOLDER) -> d.optJSONObject("byFolder")?.optJSONArray(source.removePrefix(FOLDER))
            else -> null
        }
    }

    fun folders(context: Context): List<String> {
        val a = data(context)?.optJSONArray("folders") ?: return emptyList()
        return (0 until a.length()).map { a.optString(it) }.filter { it.isNotEmpty() }
    }

    /** "4:51 PM" today, "Yesterday", "Mon" this week, else "21 Nov". */
    fun shortDate(context: Context, ms: Long): String {
        if (ms <= 0) return ""
        if (DateUtils.isToday(ms)) return DateFormat.getTimeFormat(context).format(Date(ms))
        if (DateUtils.isToday(ms + DateUtils.DAY_IN_MILLIS)) return context.getString(R.string.widget_yesterday)
        val then = Calendar.getInstance().apply { timeInMillis = ms }
        val days = (System.currentTimeMillis() - ms) / DateUtils.DAY_IN_MILLIS
        val locale = Locale.getDefault()
        val pattern = when {
            days < 6 -> "EEE"
            then.get(Calendar.YEAR) == Calendar.getInstance().get(Calendar.YEAR) -> DateFormat.getBestDateTimePattern(locale, "dMMM")
            else -> DateFormat.getBestDateTimePattern(locale, "dMMMyy")
        }
        return android.text.format.DateFormat.format(pattern, then).toString()
    }
}

/** The notes list widget. */
class NotesListWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        update(context, manager, ids)
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        NotterWidgets.forget(context, ids)
    }

    companion object {
        fun update(context: Context, manager: AppWidgetManager, ids: IntArray) {
            for (id in ids) manager.updateAppWidget(id, views(context, id))
        }

        private fun views(context: Context, id: Int): RemoteViews {
            val source = NotterWidgets.source(context, id)
            val views = RemoteViews(context.packageName, R.layout.widget_list)
            views.setTextViewText(R.id.widget_title, NotterWidgets.sourceName(context, source) + "  ▾")

            // The list itself, filled by NotesListService.
            val adapter = Intent(context, NotesListService::class.java)
                .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
            adapter.data = Uri.parse(adapter.toUri(Intent.URI_INTENT_SCHEME))
            @Suppress("DEPRECATION")
            views.setRemoteAdapter(R.id.widget_list, adapter)
            views.setEmptyView(R.id.widget_list, R.id.widget_empty)
            val empty = when {
                NotterWidgets.data(context) == null -> R.string.widget_open_app
                source == NotterWidgets.PINNED -> R.string.widget_no_pinned
                source.startsWith(NotterWidgets.FOLDER) && NotterWidgets.notesOf(context, source) == null -> R.string.widget_open_app
                else -> R.string.widget_no_notes
            }
            views.setTextViewText(R.id.widget_empty, context.getString(empty))
            views.setOnClickPendingIntent(R.id.widget_empty, NotterWidgets.intentFor(context, "last", 900000 + id))

            // Tapping a note: the same intent for every row, each row adds its note.
            val template = Intent(context, MainActivity::class.java)
                .setAction(NotterWidgets.ACTION_DO)
                .putExtra(NotterWidgets.EXTRA_DO, "open")
                .putExtra(TapToken.EXTRA, TapToken.get(context))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            template.data = Uri.parse("notter-widget://open/$id")
            val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            views.setPendingIntentTemplate(
                R.id.widget_list,
                PendingIntent.getActivity(context, 800000 + id, template, PendingIntent.FLAG_UPDATE_CURRENT or mutable),
            )

            // The name: choose what to show. +: a new note (in the folder shown).
            val choose = Intent(context, WidgetConfigActivity::class.java)
                .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            choose.data = Uri.parse("notter-widget://choose/$id")
            views.setOnClickPendingIntent(
                R.id.widget_header,
                PendingIntent.getActivity(context, 700000 + id, choose, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE),
            )
            val folder = if (source.startsWith(NotterWidgets.FOLDER)) source.removePrefix(NotterWidgets.FOLDER) else null
            views.setOnClickPendingIntent(R.id.widget_add, NotterWidgets.intentFor(context, "new", 600000 + id, folder))
            return views
        }
    }
}

/** Rows of a notes list widget. */
class NotesListService : RemoteViewsService() {
    override fun onGetViewFactory(intent: Intent): RemoteViewsFactory =
        NotesListFactory(applicationContext, intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID))
}

class NotesListFactory(private val context: Context, private val id: Int) : RemoteViewsService.RemoteViewsFactory {
    private class Row(val id: String, val title: String, val preview: String, val updated: Long, val pinned: Boolean)

    private var rows: List<Row> = emptyList()

    override fun onCreate() {}

    override fun onDataSetChanged() {
        val source = NotterWidgets.source(context, id)
        val notes = NotterWidgets.notesOf(context, source) ?: JSONArray()
        rows = (0 until notes.length()).mapNotNull { i ->
            val n = notes.optJSONObject(i) ?: return@mapNotNull null
            Row(
                n.optString("id"),
                n.optString("title").ifBlank { context.getString(R.string.widget_new_note) },
                if (n.optBoolean("locked")) context.getString(R.string.widget_locked) else n.optString("preview"),
                n.optLong("updated"),
                // Every row of the Pinned list is pinned: no pin needed there.
                n.optBoolean("pinned") && source != NotterWidgets.PINNED,
            )
        }
    }

    override fun onDestroy() {}

    override fun getCount(): Int = rows.size

    override fun getViewAt(position: Int): RemoteViews {
        val views = RemoteViews(context.packageName, R.layout.widget_list_item)
        val row = rows.getOrNull(position) ?: return views
        views.setTextViewText(R.id.widget_item_title, if (row.pinned) "📌 ${row.title}" else row.title)
        views.setTextViewText(R.id.widget_item_date, NotterWidgets.shortDate(context, row.updated))
        views.setTextViewText(R.id.widget_item_preview, row.preview.ifBlank { context.getString(R.string.widget_no_text) })
        views.setOnClickFillInIntent(R.id.widget_item, Intent().putExtra(NotterWidgets.EXTRA_NOTE, row.id))
        return views
    }

    override fun getLoadingView(): RemoteViews? = null

    override fun getViewTypeCount(): Int = 1

    override fun getItemId(position: Int): Long = position.toLong()

    override fun hasStableIds(): Boolean = false
}

/** The quick buttons widget. */
class QuickWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        update(context, manager, ids)
    }

    companion object {
        fun update(context: Context, manager: AppWidgetManager, ids: IntArray) {
            for (id in ids) {
                val views = RemoteViews(context.packageName, R.layout.widget_quick)
                views.setOnClickPendingIntent(R.id.widget_quick_new, NotterWidgets.intentFor(context, "new", 1))
                views.setOnClickPendingIntent(R.id.widget_quick_today, NotterWidgets.intentFor(context, "today", 2))
                views.setOnClickPendingIntent(R.id.widget_quick_last, NotterWidgets.intentFor(context, "last", 3))
                views.setOnClickPendingIntent(R.id.widget_quick_search, NotterWidgets.intentFor(context, "search", 4))
                manager.updateAppWidget(id, views)
            }
        }
    }
}

/**
 * Asks what a notes list widget shows: Pinned, Recent or a folder. Shown when
 * the widget is added, and when its name is tapped.
 */
class WidgetConfigActivity : AppCompatActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // (Exported for the launcher: a broken intent from another app reads as no widget.)
        val id = try {
            intent?.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        } catch (e: Exception) {
            null
        } ?: AppWidgetManager.INVALID_APPWIDGET_ID
        // Backing out of the first choice doesn't add the widget.
        setResult(RESULT_CANCELED, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id))
        if (id == AppWidgetManager.INVALID_APPWIDGET_ID) {
            finish()
            return
        }
        val sources = listOf(NotterWidgets.PINNED, NotterWidgets.RECENT) +
            NotterWidgets.folders(this).map { NotterWidgets.FOLDER + it }
        val labels = sources.map {
            if (it.startsWith(NotterWidgets.FOLDER)) "📁  " + NotterWidgets.sourceName(this, it)
            else NotterWidgets.sourceName(this, it)
        }.toTypedArray()
        val current = sources.indexOf(NotterWidgets.source(this, id))
        MaterialAlertDialogBuilder(this)
            .setTitle(R.string.widget_choose)
            .setSingleChoiceItems(labels, current) { dialog, which ->
                NotterWidgets.setSource(this, id, sources[which])
                val manager = AppWidgetManager.getInstance(this)
                NotesListWidget.update(this, manager, intArrayOf(id))
                @Suppress("DEPRECATION")
                manager.notifyAppWidgetViewDataChanged(intArrayOf(id), R.id.widget_list)
                // Notter is running: it sends that folder's notes now.
                NotterWidgets.onSourcesChanged?.invoke()
                setResult(RESULT_OK, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id))
                dialog.dismiss()
            }
            .setOnDismissListener { finish() }
            .show()
    }
}
