package exact.android

import android.content.Context
import android.graphics.Canvas
import android.util.SparseArray
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.EditText
import exact.android.ExactFieldHost.ExactEditText
import kotlin.math.abs
import kotlin.math.roundToInt

// Walk from the editor toward the surface. Each viewport clips in editor
// coordinates, before its own position is added to the running origin.
internal class FieldPlacement {
    var x = 0f
    var y = 0f
    var scale = 1f
    var portScale = 1f
    var port = 0
    var portX = 0f
    var portY = 0f
    var left = 0f
    var top = 0f
    var right = 0f
    var bottom = 0f

    inline fun resolve(
        scene: SceneState, field: SceneNode, root: Int, density: Float,
        transformFor: (Int) -> GestureController.TransformState? = { null },
    ): Boolean {
        scale = 1f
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
            val sample = if (GESTURE_TRANSFORMS) transformFor(node.id) else null
            if (sample != null) {
                val factor = sample.scale
                if (factor <= 0f) return false
                x = x * factor + node.shownWidth * 0.5f * (1f - factor) + sample.tx
                y = y * factor + sample.heightOr(node.shownHeight) * 0.5f * (1f - factor) + sample.ty
                scale *= factor
            }
            x += node.shownX + scene.transforms.dx(node) + (scene.columnOf(node.id)?.colX ?: 0f)
            y += node.shownY + scene.transforms.dy(node)
            if (node.parentId == 0) return root == 0
            node = scene.nodes[node.parentId] ?: return false
            if (node.isCovered || node.opacity <= 0f) return false
            if (node.isScrollable) {
                if (port == 0) {
                    port = node.id
                    portX = x
                    portY = y
                    portScale = scale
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
        left = maxOf(left, (l - x) / scale)
        top = maxOf(top, (t - y) / scale)
        right = minOf(right, (l + w - x) / scale)
        bottom = minOf(bottom, (t + h - y) / scale)
    }
}

// Remember each viewport for this focus only. A scroll report or edit with the
// same geometry must leave the user's offset alone.
internal class FieldFocus(private val id: Int, private val generation: Int) {
    private var revision = -1L
    private var fieldHeight = 0f
    private var marginTop = 0f
    private var marginBottom = 0f
    private val heights = HashMap<Int, Pair<Int, Float>>(2)

    inline fun reveal(scene: SceneState, root: Int, crossinline scroll: (SceneNode, Float) -> Unit): Boolean {
        if (revision == scene.revision) return false
        revision = scene.revision
        return scene.keyboardMotion.settled { fit(scene, root) { node, y -> scroll(node, y) } }
    }

    private inline fun fit(scene: SceneState, root: Int, scroll: (SceneNode, Float) -> Unit): Boolean {
        val field = scene.nodes[id] ?: return false
        if (!field.isEditable || field.isDisabled || field.width <= 0f || field.height <= 0f ||
            !isCanvasTargetLive(scene, id, generation, root)
        ) return false
        val above = (field.fieldHints?.scrollMarginTop ?: 0f).coerceAtLeast(0f)
        val below = (field.fieldHints?.scrollMarginBottom ?: 0f).coerceAtLeast(0f)
        if (field.height != fieldHeight || above != marginTop || below != marginBottom) {
            heights.clear()
            fieldHeight = field.height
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

// A policy change on a wrapper can invalidate the original DOWN even
// when the wrapper is neither a scroller nor a pan target.
internal class HandoffTarget(node: SceneNode) {
    val id = node.id
    val generation = node.generation
    private val parent = node.parentId
    private val token = node.inputIdentity()
    private val mountedAt = node.mountedAt
    private val inert = node.inert
    private val gesture = node.gestureSpec
    private val policy = node.motion?.policy ?: 0
    private val disabled = node.isDisabled
    private val pointerNone = node.isPointerNone
    private val kind = node.motion?.kind ?: 0
    private val depth = node.motion?.depth ?: 0
    private val reorder = node.isReorderHandle
    private val handleDisabled = node.reorderHandleDisabled
    private val row = node.reorderRowNode
    private val list = node.reorderListNode

    fun matches(node: SceneNode?) = node != null && node.id == id && node.generation == generation &&
        node.inputToken === token && node.mountedAt == mountedAt && node.parentId == parent &&
        node.inert == inert && node.gestureSpec == gesture && (node.motion?.policy ?: 0) == policy &&
        node.isDisabled == disabled && node.isPointerNone == pointerNone &&
        (node.motion?.kind ?: 0) == kind && (node.motion?.depth ?: 0) == depth &&
        node.isReorderHandle == reorder && node.reorderHandleDisabled == handleDisabled &&
        node.reorderRowNode == row && node.reorderListNode == list
}

// Keep the stream on the common parent once the canvas takes it. Scrolling can
// move the original editor under a footer and remove it before the finger lifts.
internal open class FieldScrollLayout(context: Context) : ControlLayout(context) {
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
            // The canvas already includes the viewport's scale and that of its ancestors.
            if (GESTURE_TRANSFORMS && edit.portScale != edit.scaleX) {
                val correction = edit.portScale / edit.scaleX
                canvas.scale(correction, correction, edit.portX, edit.portY)
            }
            canvas.translate(edit.portX - edit.left, edit.portY - edit.top)
            super.drawChild(canvas, edit, drawingTime)
            canvas.restoreToCount(save)
        }
    }

    private class Contact(
        val edit: EditText,
        val scene: SceneState,
        val canvas: ExactCanvasView,
        private val path: List<HandoffTarget>,
        val hit: CanvasHitResult,
        event: MotionEvent,
    ) {
        val root = canvas.renderRootOverride
        private val document = scene.generation
        private val editor = path.first()
        // Capture the original pointer and screen sample before the sheet moves.
        val down = MotionEvent.obtain(event).apply {
            if (GESTURE_TRANSFORMS) setLocation(x * edit.scaleX, y * edit.scaleY)
            offsetLocation((edit.left - canvas.left).toFloat(), (edit.top - canvas.top).toFloat())
        }
        var scrolling = false

        fun current() = root == canvas.renderRootOverride && document == scene.generation &&
            path.all { it.matches(scene.nodes[it.id]) } &&
            isCanvasTargetLive(scene, editor.id, editor.generation, root)

        fun canHandOff(dx: Float, dy: Float, pan: Boolean): Boolean {
            if (edit.canScrollVertically(if (dy < 0) 1 else -1) || !current()) return false
            if (pan) return true
            val lock = hit.choose(scene, dx, abs(dy))
            return lock.axis == ExactCanvasView.SCROLL_AXIS_Y && scene.nodes[lock.nodeId]?.canScrollY == true
        }
    }

    private var contact: Contact? = null
        set(value) {
            field?.down?.recycle()
            field = value
        }

    // While the editor owns the stream, the canvas cannot refresh its saved DOWN.
    fun refreshPendingContact() {
        val c = contact ?: return
        if (c.scrolling) return
        if (c.edit.parent !== this || !c.current() || !c.hit.refreshScrollers(c.scene)) {
            contact = null
        } else if (LAYOUT_PANS) {
            c.hit.refreshPans(c.scene, c.root)
        }
    }

    fun captureDown(edit: EditText, scene: SceneState, canvas: ExactCanvasView, event: MotionEvent, hit: CanvasHitResult) {
        if (hit.scrollId == 0 && !(LAYOUT_PANS && hit.hasPan)) return
        if (!event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN)) return
        var node = scene.nodes[hit.fieldId] ?: return
        val path = ArrayList<HandoffTarget>(4)
        for (depth in 0 until scene.nodes.size) {
            path.add(HandoffTarget(node))
            if (node.id == canvas.renderRootOverride || node.isDialogRoot) break
            node = scene.nodes[node.parentId] ?: break
        }
        contact = Contact(edit, scene, canvas, path, hit, event)
    }

    override fun onDetachedFromWindow() {
        contact = null
        super.onDetachedFromWindow()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) contact = null
        val c = contact ?: return super.dispatchTouchEvent(event)
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) contact = null
        val canvas = c.canvas
        if (!c.scrolling) {
            if (action != MotionEvent.ACTION_MOVE || event.pointerCount != 1 || c.edit.parent !== this ||
                event.eventTime - c.down.eventTime >= ViewConfiguration.getLongPressTimeout()
            ) {
                contact = null
                return super.dispatchTouchEvent(event)
            }
            val dx = abs(event.rawX - c.down.rawX)
            val dy = event.rawY - c.down.rawY
            if (!ExactCanvasView.exceededTouchSlop(dx, dy, canvas.touchSlop.toFloat())) return super.dispatchTouchEvent(event)
            // A vertical pan can claim a diagonal before a list crosses axis slop.
            val horizontal = horizontalDrag(dx, dy)
            val pan = LAYOUT_PANS && !horizontal && c.hit.choosePan(c.scene, c.root, dx, dy) != null
            if (!pan && maxOf(dx, abs(dy)) <= canvas.touchSlop) return super.dispatchTouchEvent(event)
            if (horizontal || !c.canHandOff(dx, dy, pan)) {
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
            if (contact !== c) return true
            c.scrolling = true
            canvas.handleTouch(c.down, c.hit)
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
