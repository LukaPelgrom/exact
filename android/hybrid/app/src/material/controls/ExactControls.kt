package exact.android

import android.content.Context
import android.content.res.Configuration
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.LinearLayout

internal const val NATIVE_CONTROLS = true

// Marks on a tab list: platform tabs can replace it, and the page already leaves room for it.
// Elsewhere only fields use these bits.
internal const val FLAG_TAB_BAR = 1 shl 9
internal const val FLAG_TAB_SLOT = 1 shl 8

open class ControlNode : BackdropNode() {
    /** Whether a platform view stands in for this node on the canvas. */
    internal var nativeControl = false
}

open class ControlOwner : CanvasPanState() {
    internal var controls: ExactControls? = null
    internal var tabBar = 0
    internal val focus = FocusQueue()
}

/** Find the nodes that a platform view can replace without a scan of the scene. */
internal fun SceneState.indexControl(node: SceneNode) {
    if (node.role == ROLE_TABLIST && node.flags and FLAG_TAB_BAR != 0) tabBar = node.id
    else forgetControl(node.id)
}

internal fun SceneState.forgetControl(id: Int) {
    if (tabBar == id) tabBar = 0
}

internal fun SceneState.forgetControls() {
    tabBar = 0
}

internal interface NativeControl {
    fun sync()
    fun interrupt()
    fun clear()
}

/** Give a node to a platform view or back to the canvas, whose recordings and accessibility tree may hold it. */
internal fun SceneState.showNatively(node: SceneNode, native: Boolean) {
    if (node.nativeControl == native) return
    node.nativeControl = native
    markEnclosingRowDirty(node.id)
    axTopologyChanged = true
}

/** A test finds the platform view by the same id as the drawn node. */
internal fun AccessibilityNodeInfo.identify(context: Context, node: SceneNode) {
    if (node.testId.isNotEmpty()) viewIdResourceName = "${context.packageName}:id/${node.testId}"
}

internal fun View.identify(node: () -> SceneNode?) {
    accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            node()?.let { info.identify(context, it) }
        }
    }
}

internal fun mountControls(
    page: FrameLayout,
    scene: SceneState,
    canvas: ExactCanvasView,
    dispatch: (Long, Int, Int) -> Unit,
): ExactControls {
    val press = NativePress(scene, canvas, dispatch)
    return ExactControls(page, scene, press, canvas)
}

/** The page and its platform controls share a window and an input lifetime. */
internal class ExactControls(
    private val page: FrameLayout,
    private val scene: SceneState,
    private val press: NativePress,
    canvas: ExactCanvasView? = null,
) : LinearLayout(page.context), NativeControl {
    private val tabs = NativeTabs(this, scene, press)
    private var window: WindowInsets? = null
    private var delivered: WindowInsets? = null

    init {
        orientation = VERTICAL
        addView(page, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        // Install before the page resize callback. It must see matching bounds and insets.
        page.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> deliverInsets() }
    }

    override fun dispatchApplyWindowInsets(insets: WindowInsets): WindowInsets {
        window = insets
        delivered = null
        tabs.view?.dispatchApplyWindowInsets(insets)
        requestLayout()
        return insets
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        tabs.view?.let { bar ->
            // A row can be taller than the bar, which still ends at the window's edge. While the
            // keyboard is open, the bar's own padding covers it.
            measureChild(bar, widthMeasureSpec, heightMeasureSpec)
            (bar.layoutParams as LayoutParams).topMargin = -minOf(tabs.shared, bar.measuredHeight)
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }

    private fun deliverInsets() {
        // The IME overlaps the full native bar, including any shared row space.
        val local = window?.inset(0, 0, 0, tabs.view?.measuredHeight ?: 0) ?: return
        if (delivered != local) {
            delivered = local
            page.dispatchApplyWindowInsets(local)
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        deliverInsets()
    }

    override fun sync() {
        val before = tabs.view
        tabs.sync()
        if (before !== tabs.view) window?.let { tabs.view?.dispatchApplyWindowInsets(it) }
    }

    /** The scene need not change with the font scale or the night mode, but the bar's theme does. */
    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        sync()
    }

    override fun interrupt() {
        press.interrupt()
        tabs.interrupt()
    }

    override fun clear() {
        interrupt()
        tabs.clear()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        interrupt()
        super.onWindowFocusChanged(hasWindowFocus)
    }

    private val guarded = canvas != null

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (guarded) press.attach(this, scene.focus)
    }

    override fun onDetachedFromWindow() {
        press.detach()
        super.onDetachedFromWindow()
    }

    private var blocked = false

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) blocked = false
        if (blocked) return true
        if (tabs.consume(event)) {
            if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) interrupt()
            blocked = true
            val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
            try { super.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
            return true
        }
        return press.input(event.downTime) { super.dispatchTouchEvent(event) }
    }

    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_BUTTON_PRESS && event.actionButton != MotionEvent.BUTTON_PRIMARY) {
            interrupt()
        }
        return super.dispatchGenericMotionEvent(event)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean =
        tabs.consume(event) || press.input(event.downTime) { super.dispatchKeyEvent(event) }
}
