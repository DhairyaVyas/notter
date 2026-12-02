package io.github.dhairyavyas.notter

import android.app.Activity
import android.graphics.Color
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.tauri.plugin.JSObject

/**
 * Notter draws edge to edge (Android 15+ always does): behind the status bar,
 * the navigation bar (gesture handle or Back/Home/Recents buttons) and the
 * camera cut-out. This keeps the app clear of them and of the keyboard:
 *
 * - Keyboard open: Android doesn't make an edge-to-edge app shorter, so the web
 *   view gets a bottom padding of the keyboard's height. The toolbar and the
 *   line being typed then stay above the keyboard.
 * - The bars and the cut-out: their sizes (CSS pixels) go to the page as CSS
 *   variables, --notter-inset-top/right/bottom/left (src/lib/systemBars.ts).
 *   Older Android WebViews put only the cut-out in env(safe-area-inset-*).
 *   While the keyboard is open the bottom one is 0 (the padding covers it).
 */
object SystemBars {
    /** CSS pixels. */
    data class Insets(val top: Float, val right: Float, val bottom: Float, val left: Float) {
        fun toJson(): JSObject {
            val o = JSObject()
            o.put("top", top.toDouble())
            o.put("right", right.toDouble())
            o.put("bottom", bottom.toDouble())
            o.put("left", left.toDouble())
            return o
        }
    }

    /** The latest sizes (null until Android has said). */
    @Volatile
    var current: Insets? = null
        private set

    /** Set while Notter runs: the sizes changed (NotterPlugin tells the app). */
    @Volatile
    var onChange: (() -> Unit)? = null

    /**
     * The bottom padding that keeps the web view above the keyboard: the
     * keyboard's height while it's open, else none (the page leaves room for
     * the navigation bar itself).
     */
    fun keyboardPadding(imeBottom: Int, barsBottom: Int): Int = if (imeBottom > barsBottom) imeBottom else 0

    /** The sizes for the page, in CSS pixels (the bottom is 0 while the keyboard pads the view). */
    fun cssInsets(top: Int, right: Int, bottom: Int, left: Int, keyboardPad: Int, density: Float): Insets {
        val d = if (density > 0f) density else 1f
        return Insets(top / d, right / d, if (keyboardPad > 0) 0f else bottom / d, left / d)
    }

    /** Dark icons on a light app, light icons on a dark one (null until the app has said). */
    @Volatile
    var dark: Boolean? = null
        private set

    /**
     * The app's theme (its own setting, or the phone's when it follows the
     * phone): the clock, battery and navigation icons are drawn to match, so
     * they stay readable when the theme changes while Notter runs.
     */
    fun setDark(activity: Activity, isDark: Boolean) {
        dark = isDark
        activity.runOnUiThread { applyTheme(activity) }
    }

    /** Applies the theme the app last asked for (also to a re-created screen). */
    fun applyTheme(activity: Activity) {
        val isDark = dark ?: return
        val a = activity as? ComponentActivity ?: return
        // The same transparent status bar and see-through navigation bar
        // backing as enableEdgeToEdge's default, for that theme.
        val status = if (isDark) {
            SystemBarStyle.dark(Color.TRANSPARENT)
        } else {
            SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
        }
        val navigation = if (isDark) SystemBarStyle.dark(DARK_SCRIM) else SystemBarStyle.light(LIGHT_SCRIM, DARK_SCRIM)
        a.enableEdgeToEdge(status, navigation)
        val controller = WindowInsetsControllerCompat(a.window, a.window.decorView)
        controller.isAppearanceLightStatusBars = !isDark
        controller.isAppearanceLightNavigationBars = !isDark
    }

    // androidx.activity's default navigation bar backings (3-button navigation).
    private const val LIGHT_SCRIM = 0xE6FFFFFF.toInt()
    private const val DARK_SCRIM = 0x801B1B1B.toInt()

    fun watch(activity: Activity) {
        val content = activity.findViewById<View>(android.R.id.content) ?: return
        ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            val pad = keyboardPadding(ime.bottom, bars.bottom)
            if (view.paddingLeft != 0 || view.paddingTop != 0 || view.paddingRight != 0 || view.paddingBottom != pad) {
                view.setPadding(0, 0, 0, pad)
            }
            val next = cssInsets(bars.top, bars.right, bars.bottom, bars.left, pad, view.resources.displayMetrics.density)
            if (next != current) {
                current = next
                onChange?.invoke()
            }
            // The web view inside gets what's left: nothing at the bottom while the keyboard pads it.
            if (pad > 0) insets.inset(0, 0, 0, pad) else insets
        }
        ViewCompat.requestApplyInsets(content)
    }
}
