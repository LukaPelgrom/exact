package exact.android

import android.content.Context
import android.graphics.Canvas
import android.util.SparseArray
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.EditText
import android.widget.FrameLayout
import exact.android.ExactFieldHost.ExactEditText
import kotlin.math.abs
import kotlin.math.roundToInt

// Walk from the editor toward the surface. Each viewport clips in editor
// coordinates, before its own position is added to the running origin.
internal class FieldPlacement {
    var x = 0f
    var y = 0f
    var port = 0
    var portX = 0f
    var portY = 0f
    var left = 0f
    var top = 0f
    var right = 0f
    var bottom = 0f

    fun resolve(scene: SceneState, field: SceneNode, root: Int, density: Float): Boolean {
        x = 0f
        y = 0f
        port = 0
        left = 0f
        top = 0f
        right = field.width
        bottom = field.height
        var node = field
        for (depth in 0 until scene.nodes.size) {
            if (node.id == root) return true
            if (node.isDialogRoot) return false
            x += node.x + scene.transforms.dx(node) + (scene.columnOf(node.id)?.colX ?: 0f)
            y += node.y + scene.transforms.dy(node)
            if (node.parentId == 0) return root == 0
            node = scene.nodes[node.parentId] ?: return false
            if (node.isCovered || node.opacity <= 0f) return false
            if (node.isScrollable) {
                if (port == 0) {
                    port = node.id
                    portX = x
                    portY = y
                }
                x -= (node.scrollX * density).roundToInt() / density
                y -= (scene.shownScrollY(node) * density).roundToInt() / density
                intersect(0f, 0f, node.width, node.height)
            } else if (node.clipEnabled) {
                intersect(node.clipX, node.clipY, node.clipW, node.clipH)
            }
        }
        return false
    }

    private fun intersect(l: Float, t: Float, w: Float, h: Float) {
        left = maxOf(left, l - x)
        top = maxOf(top, t - y)
        right = minOf(right, l + w - x)
        bottom = minOf(bottom, t + h - y)
    }
}

// Remember each viewport for this focus only. A scroll report or edit with the
// same geometry must leave the user's offset alone.
internal class FieldFocus(private val id: Int, private val generation: Int) {
    private var revision = -1L
    private var marginTop = 0f
    private var marginBottom = 0f
    private val heights = HashMap<Int, Pair<Int, Float>>(2)

    inline fun reveal(scene: SceneState, root: Int, scroll: (SceneNode, Float) -> Unit): Boolean {
        if (revision == scene.revision) return false
        revision = scene.revision
        val field = scene.nodes[id] ?: return false
        if (!field.isEditable || field.isDisabled || field.width <= 0f || field.height <= 0f ||
            !isCanvasTargetLive(scene, id, generation, root)
        ) return false
        val above = (field.fieldHints?.scrollMarginTop ?: 0f).coerceAtLeast(0f)
        val below = (field.fieldHints?.scrollMarginBottom ?: 0f).coerceAtLeast(0f)
        if (above != marginTop || below != marginBottom) {
            heights.clear()
            marginTop = above
            marginBottom = below
        }
        var node = field
        var top = 0f
        var moved = false
        while (node.id != root) {
            top += node.y + scene.transforms.dy(node)
            node = scene.nodes[node.parentId] ?: break
            if (!node.isScrollable) continue
            val seen = heights[node.id]
            if (seen?.first != node.generation || seen.second != node.height) {
                heights[node.id] = node.generation to node.height
                if (node.canScrollY && node.height > 0f && !node.inert) {
                    // Fit the editor first, then the message below it, then the top margin.
                    val space = (node.height - field.height - below).coerceAtLeast(0f)
                    val y = node.scrollY.coerceIn(top - space, top - minOf(above, space))
                        .coerceIn(0f, node.maxScrollY)
                    if (y != node.scrollY) {
                        scroll(node, y)
                        moved = true
                    }
                }
            }
            top -= scene.shownScrollY(node)
        }
        return moved
    }
}

// Keep the stream on the common parent once the canvas takes it. Scrolling can
// move the original editor under a footer and remove it before the finger lifts.
internal open class FieldScrollLayout(context: Context) : FrameLayout(context) {
    private var fields: SparseArray<ArrayList<ExactEditText>>? = null

    fun assignPort(edit: ExactEditText, port: Int) {
        if (edit.port == port) return
        val groups = fields ?: SparseArray<ArrayList<ExactEditText>>().also { fields = it }
        groups[edit.port]?.let {
            it.remove(edit)
            if (it.isEmpty()) groups.remove(edit.port)
        }
        edit.port = port
        if (port != 0) {
            val group = groups[port] ?: ArrayList<ExactEditText>().also { groups.put(port, it) }
            group.add(edit)
        }
        invalidate()
    }

    override fun onViewRemoved(child: View) {
        if (child is ExactEditText) assignPort(child, 0)
        super.onViewRemoved(child)
    }

    // The editor stays attached for focus, IME and accessibility. Record its
    // display list once, inside the same viewport as the rows and EdgeEffect.
    override fun drawChild(canvas: Canvas, child: View, drawingTime: Long): Boolean {
        if (child is ExactEditText && child.drawInPort) return false
        return super.drawChild(canvas, child, drawingTime)
    }

    fun drawFields(canvas: Canvas, port: Int) {
        val group = fields?.get(port) ?: return
        for (i in group.indices) {
            val edit = group[i]
            if (!edit.drawInPort || edit.visibility != VISIBLE || edit.viewportClip?.isEmpty == true) continue
            val save = canvas.save()
            canvas.translate(edit.portX - edit.left, edit.portY - edit.top)
            super.drawChild(canvas, edit, drawingTime)
            canvas.restoreToCount(save)
        }
    }

    private class Contact(
        val edit: EditText,
        val scene: SceneState,
        val canvas: ExactCanvasView,
        val id: Int,
        val generation: Int,
        val hit: CanvasHitResult,
        val x: Float,
        val y: Float,
    ) {
        var scrolling = false

        fun canHandOff(dx: Float, dy: Float, deltaX: Float): Boolean {
            if (!isCanvasTargetLive(scene, id, generation, canvas.renderRootOverride)) return false
            val lock = hit.choose(scene, dx, abs(dy))
            return when (lock.axis) {
                ExactCanvasView.SCROLL_AXIS_Y ->
                    dx < abs(dy) && !edit.canScrollVertically(if (dy < 0) 1 else -1) &&
                        scene.nodes[lock.nodeId]?.canScrollY == true
                ExactCanvasView.SCROLL_AXIS_X ->
                    dx >= abs(dy) && !edit.canScrollHorizontally(if (deltaX < 0) 1 else -1) &&
                        scene.nodes[lock.nodeId]?.canScrollX == true
                else -> false
            }
        }
    }

    private var contact: Contact? = null

    fun watch(edit: EditText, id: Int, scene: SceneState, canvas: ExactCanvasView) {
        edit.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN && event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN) &&
                scene.scrollableIds.isNotEmpty()
            ) {
                val field = scene.nodes[id] ?: return@setOnTouchListener false
                val hit = CanvasHitResult()
                var node = field
                for (depth in 0 until scene.nodes.size) {
                    hit.include(node)
                    if (node.id == canvas.renderRootOverride) break
                    node = scene.nodes[node.parentId] ?: break
                }
                if (hit.scrollId != 0) {
                    contact = Contact(edit, scene, canvas, id, field.generation, hit, event.x + edit.left, event.y + edit.top)
                }
            }
            false
        }
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) contact = null
        val c = contact ?: return super.dispatchTouchEvent(event)
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) contact = null
        val canvas = c.canvas
        if (!c.scrolling) {
            if (action != MotionEvent.ACTION_MOVE || event.pointerCount != 1 || c.edit.parent !== this ||
                event.eventTime - event.downTime >= ViewConfiguration.getLongPressTimeout()
            ) {
                contact = null
                return super.dispatchTouchEvent(event)
            }
            val deltaX = event.x - c.x
            val dx = abs(deltaX)
            val dy = event.y - c.y
            if (maxOf(dx, abs(dy)) <= canvas.touchSlop) return super.dispatchTouchEvent(event)
            if (!c.canHandOff(dx, dy, deltaX)) {
                contact = null
                return super.dispatchTouchEvent(event)
            }
            val cancel = MotionEvent.obtain(event)
            try {
                cancel.action = MotionEvent.ACTION_CANCEL
                super.dispatchTouchEvent(cancel)
            } finally {
                cancel.recycle()
            }
            c.scrolling = true
            val down = MotionEvent.obtain(
                event.downTime, event.downTime, MotionEvent.ACTION_DOWN,
                c.x - canvas.left, c.y - canvas.top, event.metaState,
            )
            try {
                down.source = event.source
                canvas.handleTouch(down, c.hit)
            } finally {
                down.recycle()
            }
        }
        val mapped = MotionEvent.obtain(event)
        try {
            mapped.offsetLocation(-canvas.left.toFloat(), -canvas.top.toFloat())
            return canvas.onTouchEvent(mapped)
        } finally {
            mapped.recycle()
        }
    }
}
