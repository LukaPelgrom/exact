package exact.android

import android.app.Activity
import android.graphics.Color
import android.graphics.Insets
import android.os.Build
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController
import kotlin.math.abs
import kotlin.math.roundToInt

internal data class WindowSample(
    val width: Float, val height: Float, val font: WindowFont, val top: Float, val right: Float,
    val bottom: Float, val left: Float, val keyboard: Float,
)

internal fun keyboardHeight(imeBottom: Int, navigationBottom: Int, height: Float, top: Float, density: Float): Float {
    val available = ((height - top) * density).roundToInt()
    return if (imeBottom > navigationBottom && imeBottom < available) imeBottom / density else 0f
}

/** UI-thread window measurements. Only immutable samples cross to the session owner. */
internal class ExactWindowInsets(
    private val activity: Activity,
    val density: Float,
    private val onResize: (WindowSample) -> Unit,
) {
    private var top = 0f
    private var right = 0f
    private var bottom = 0f
    private var left = 0f
    private var imeBottom = 0
    private var navigationBottom = 0
    private val safeTypes: Int
        get() = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()

    var current: WindowSample = initialSample()
        private set
    var padded: WindowSample? = null
        private set

    private fun initialSample(): WindowSample {
        if (Build.VERSION.SDK_INT >= 30) {
            val metrics = activity.windowManager.currentWindowMetrics
            val bounds = metrics.bounds
            readSafeArea(metrics.windowInsets.getInsetsIgnoringVisibility(safeTypes))
            return sample(bounds.width() / density, bounds.height() / density)
        }
        val dm = activity.resources.displayMetrics
        return sample(dm.widthPixels / density, dm.heightPixels / density)
    }

    private fun readSafeArea(safe: Insets) {
        top = safe.top / density
        right = safe.right / density
        bottom = safe.bottom / density
        left = safe.left / density
    }

    @Suppress("DEPRECATION")
    private fun readLegacyInsets(insets: WindowInsets) {
        // API 29 combines system bars and the keyboard. Include any larger cutout on each edge.
        val cutout = insets.displayCutout
        top = maxOf(insets.systemWindowInsetTop, cutout?.safeInsetTop ?: 0) / density
        right = maxOf(insets.systemWindowInsetRight, cutout?.safeInsetRight ?: 0) / density
        bottom = maxOf(insets.systemWindowInsetBottom, cutout?.safeInsetBottom ?: 0) / density
        left = maxOf(insets.systemWindowInsetLeft, cutout?.safeInsetLeft ?: 0) / density
    }

    fun attach(root: View) {
        root.setOnApplyWindowInsetsListener { view, insets ->
            if (Build.VERSION.SDK_INT >= 30) {
                readSafeArea(insets.getInsets(safeTypes))
                val ime = WindowInsets.Type.ime()
                imeBottom = if (insets.isVisible(ime)) insets.getInsets(ime).bottom else 0
                navigationBottom = insets.getInsets(WindowInsets.Type.navigationBars()).bottom
            } else {
                readLegacyInsets(insets)
            }
            updateSize(view)
            insets
        }
        root.addOnLayoutChangeListener { view, _, _, _, _, _, _, _, _ -> updateSize(view) }
    }

    private fun updateSize(view: View) {
        if (view.width > 0 && view.height > 0) resample(view.width / density, view.height / density)
    }

    fun resample(width: Float = current.width, height: Float = current.height) {
        val next = sample(width, height, current)
        if (next == current) return
        current = next
        onResize(next)
    }

    private fun sample(width: Float, height: Float, previous: WindowSample? = null): WindowSample {
        val font = windowFont(activity.resources.displayMetrics, previous)
        val keyboard = keyboardHeight(imeBottom, navigationBottom, height, top, density)
        return WindowSample(width, height, font, top, right, bottom, left, keyboard)
    }

    fun pad(root: View, sample: WindowSample, background: Int) {
        val d = activity.resources.displayMetrics.density
        padded = sample
        root.setBackgroundColor(background)
        root.setPadding(
            (sample.left * d).roundToInt(),
            (sample.top * d).roundToInt(),
            (sample.right * d).roundToInt(),
            (sample.bottom * d).roundToInt(),
        )
    }

    fun unpad(root: View) {
        padded = null
        root.background = null
        root.setPadding(0, 0, 0, 0)
    }
}

@Suppress("DEPRECATION")
internal fun Window.applyEdgeToEdge(background: Int) {
    if (Build.VERSION.SDK_INT >= 30) setDecorFitsSystemWindows(false)
    if (Build.VERSION.SDK_INT < 35) {
        statusBarColor = Color.TRANSPARENT
        navigationBarColor = Color.TRANSPARENT
    }
    if (Build.VERSION.SDK_INT >= 29) isNavigationBarContrastEnforced = false
    decorView.setBackgroundColor(background)
}

internal fun View.reportVelocity(pxPerSec: Float) {
    if (Build.VERSION.SDK_INT >= 35) {
        try {
            frameContentVelocity = abs(pxPerSec)
        } catch (_: Throwable) {
        }
    }
}

/** Some phones keep a window at 60 Hz unless it asks for a faster rate. */
@Suppress("DEPRECATION")
internal fun Window.preferFastestRefresh(active: Boolean, displayChanged: Boolean = false) {
    val params = attributes
    if (!displayChanged && active == (params.preferredRefreshRate != 0f)) return
    var fastest = 0f
    if (active) {
        val display = windowManager.defaultDisplay
        val size = display.mode
        for (mode in display.supportedModes) {
            if (mode.physicalWidth == size.physicalWidth && mode.physicalHeight == size.physicalHeight &&
                mode.refreshRate > fastest
            ) fastest = mode.refreshRate
        }
    }
    if (params.preferredRefreshRate != fastest) {
        params.preferredRefreshRate = fastest
        attributes = params
    }
}

@Suppress("DEPRECATION")
internal fun Window.applySystemBarAppearance(dark: Boolean) {
    if (Build.VERSION.SDK_INT >= 30) {
        // Seed both bars at launch. Once attached, the canvas owns the status icons.
        val mask = if (STATUS_BAR_STYLE && decorView.isAttachedToWindow) {
            WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        } else {
            WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        }
        insetsController?.setSystemBarsAppearance(if (dark) 0 else mask, mask)
    } else {
        val decor = decorView
        val mask = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        val flags = decor.systemUiVisibility
        decor.systemUiVisibility = if (dark) flags and mask.inv() else flags or mask
    }
}
