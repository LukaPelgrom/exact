package exact.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Path
import android.graphics.Rect
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import kotlin.math.roundToInt

/** A platform view that the canvas records with the scene. */
internal interface SceneView {
    /** The view's look changed after it was recorded. */
    fun repaint()
}

/** A canvas that draws its platform views in the scene's order, not above the scene. */
abstract class ControlCanvas(context: Context) : ViewGroup(context) {
    internal var buttons: NativeButtons? = null

    init {
        // The canvas has a window's first focus. The platform would highlight the whole page.
        defaultFocusHighlightEnabled = false
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        buttons?.attach()
    }

    override fun onDetachedFromWindow() {
        buttons?.press?.detach()
        super.onDetachedFromWindow()
    }

    override fun draw(canvas: Canvas) {
        buttons?.sync()
        super.draw(canvas)
    }

    override fun drawChild(canvas: Canvas, child: View, time: Long) =
        child !is SceneView && super.drawChild(canvas, child, time)

    override fun onDescendantInvalidated(child: View, target: View) {
        if (child is SceneView) child.repaint() else super.onDescendantInvalidated(child, target)
    }

    /** The keyboard does not return to the canvas, which shows no focus. */
    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        super.addFocusables(views, direction, mode)
        views.remove(this)
    }

    /** From the first focus, an arrow key goes to the action nearest the canvas's top left corner. */
    override fun getFocusedRect(rect: Rect) = rect.setEmpty()

    /** Add a view during a draw, without a layout pass of the window. */
    internal fun hold(child: View) =
        addViewInLayout(child, -1, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT), true)
}

/** Holds the canvas and the fields above it. */
internal abstract class ControlLayout(context: Context) : FrameLayout(context) {
    /** Tab goes through the fields and the canvas's actions in the scene's order. */
    override fun addFocusables(views: ArrayList<View>, direction: Int, mode: Int) {
        val start = views.size
        super.addFocusables(views, direction, mode)
        val canvas = (0 until childCount).firstNotNullOfOrNull { getChildAt(it) as? ControlCanvas }
        val order = canvas?.buttons?.readingOrder() ?: return
        views.subList(start, views.size).sortBy { order[it.tag] ?: order.size }
    }
}

/** The view takes the node's place in the order of the keyboard focus. */
internal fun View.standFor(id: Int) {
    tag = id
}

internal fun ExactCanvasView.mountButtons(scene: SceneState) {
    buttons = NativeButtons(this, scene)
}

/**
 * Gives each action in sight a platform view for the keyboard, unless it is part of a paragraph. The
 * view takes the focus, shows the platform's focus highlight and presses the action for the platform's
 * activation keys. The canvas keeps the look, the touches and the accessibility node.
 */
internal class NativeButtons(private val canvas: ExactCanvasView, private val scene: SceneState) {
    private val faces = mutableMapOf<Int, Face>()
    private val density = canvas.resources.displayMetrics.density
    private val switches = NativeSwitches(canvas, scene)
    private val screen = IntArray(2)
    private var placing = false

    /** Sends the press of a key. The canvas makes the same checks as for a screen reader. */
    val press = NativePress(scene, canvas) { _, id, _ ->
        canvas.accessibilityNodeProvider.performAction(id, AccessibilityNodeInfo.ACTION_CLICK, null)
    }

    fun attach() = press.attach(canvas, scene.focus)

    /** Match the views to the scene. The canvas calls this before it draws. */
    fun sync() {
        val active = canvas.isAnnouncementSurfaceActive()
        val shown = canvas.exposedAccessibilityIds()
        for ((id, face) in faces.toMap()) {
            val node = face.node()
            // Inert content can still be in sight, under a modal that the page draws.
            if (node != null && takesKeys(node) && (id in shown || node.inert)) {
                // Under a sheet, which has a window of its own, the focus waits for the sheet to close.
                face.isFocusable = !node.inert || !active
            } else {
                faces.remove(id)
                scene.markEnclosingRowDirty(id)
                canvas.removeViewInLayout(face)
            }
        }
        placing = true
        canvas.getLocationOnScreen(screen)
        for (id in shown) {
            val node = scene.nodes[id] ?: continue
            if (takesKeys(node)) faces.getOrPut(id) { Face(id, node.generation).also(canvas::hold) }.place()
        }
        placing = false
        switches.sync(shown)
    }

    /** The canvas never draws an empty box, and it draws a link in a paragraph as part of the text. */
    private fun takesKeys(node: SceneNode) = node.isPressable && !node.isDisabled && !node.isPointerNone &&
        !node.isFieldReadonly && scene.nodes[node.parentId]?.kind != KIND_TEXT &&
        !canvas.primitives.isInvisibleLeaf(node, scene)

    /** The place of each node in the order a screen reader follows. */
    fun readingOrder(): Map<Any?, Int> {
        val order = mutableMapOf<Any?, Int>()
        fun visit(id: Int) {
            order[id] = order.size
            scene.nodes[id]?.readingChildren?.forEach(::visit)
        }
        scene.roots.forEach(::visit)
        return order
    }

    /** Draw the switch that replaces this node, or return false. */
    fun drawSwitch(canvas: Canvas, node: SceneNode, x: Float, y: Float) = switches.draw(canvas, node, x, y)

    /** Draw the focus highlight above the node's content, within its corners. */
    fun draw(canvas: Canvas, node: SceneNode, width: Float, height: Float) {
        val face = faces[node.id]?.takeIf { it.isFocused } ?: return
        val radii = floatArrayOf(node.radiusTL, node.radiusTR, node.radiusBR, node.radiusBL)
        val corners = FloatArray(8) { minOf(radii[it / 2] * density, Float.MAX_VALUE) }
        val save = canvas.save()
        canvas.clipPath(Path().apply { addRoundRect(0f, 0f, width, height, corners, Path.Direction.CW) })
        face.draw(canvas)
        canvas.restoreToCount(save)
    }

    inner class Face(private val nodeId: Int, private val generation: Int) : View(canvas.context), SceneView {
        private var release: (() -> Unit)? = null
        private val seen = Rect()

        init {
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            isFocusable = true
            standFor(nodeId)
            setOnClickListener {
                release?.invoke()
                release = null
            }
        }

        /** The scene can use an id again for another node, and a new scene has new objects. */
        fun node() = scene.nodes[nodeId]?.takeIf { it.generation == generation }

        /** What tells this action from another one. Without words, it is what the action shows. */
        private fun name(): List<String> {
            val info = canvas.accessibilityNodeProvider.createAccessibilityNodeInfo(nodeId)
            val words = listOf(info?.contentDescription, info?.text).map { it?.toString().orEmpty() }
            return if (words.any { it.isNotEmpty() }) words else pictures(nodeId)
        }

        private fun pictures(id: Int): List<String> =
            scene.nodes[id]?.let { node -> listOf(node.imageUrl) + node.children.flatMap(::pictures) }.orEmpty()

        /** A key that went down on one action must not press another that took its place. */
        override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
            val node = node()
            if (node != null && event.activates && event.repeatCount == 0 && !isPressed) press.input(event.downTime) {
                val name = name()
                release = press.begin(node) { name() == name }
                true
            }
            return super.onKeyDown(code, event)
        }

        override fun dispatchTouchEvent(event: MotionEvent) = false
        override fun dispatchHoverEvent(event: MotionEvent) = false

        /** The canvas has recorded the view's old look with the row that holds it. */
        override fun repaint() {
            if (placing) return
            scene.markEnclosingRowDirty(nodeId)
            canvas.invalidate()
        }

        /**
         * The scene decides where the view is drawn, so the highlight has the node's own size. Only the
         * arrow keys go by the view's place.
         */
        fun place() {
            val node = scene.nodes.getValue(nodeId)
            val bounds = (canvas.accessibilityNodeProvider as CanvasAccessibility).absRects.getValue(nodeId).bounds
            seen.set(0, 0, bounds.width(), bounds.height())
            val left = bounds.left - screen[0]
            val top = bounds.top - screen[1]
            layout(left, top, left + (node.shownWidth * density).roundToInt(), top + (node.shownHeight * density).roundToInt())
        }

        /** What the screen shows of the node, which can be scaled or cut off there. */
        override fun getDrawingRect(rect: Rect) = rect.set(seen)
    }
}
