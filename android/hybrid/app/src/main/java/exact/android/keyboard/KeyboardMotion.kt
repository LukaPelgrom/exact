package exact.android

import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsAnimation

open class KeyboardOwner : ScrollSnapHost() {
    internal val keyboardMotion = KeyboardMotion(this as SceneState)
}

/**
 * Follows the software keyboard frame by frame (LLP 1172.012 E10).
 *
 * The session lays out once, for the inset at the end of the animation. Each frame draws the boxes
 * that layout moved between their places in the two layouts, by the inset on screen. A scroll offset
 * stays the final layout's, which gestures and reports use. Only where it is shown moves.
 */
internal class KeyboardMotion(private val scene: SceneState) {
    private class Rect(val x: Float, val y: Float, val width: Float, val height: Float) {
        operator fun minus(o: Rect) = Rect(x - o.x, y - o.y, width - o.width, height - o.height)
        val isZero get() = x == 0f && y == 0f && sizeIsZero
        val sizeIsZero get() = width == 0f && height == 0f
    }

    private class Box(val bounds: Rect, val clip: Rect) {
        constructor(node: SceneNode) : this(
            Rect(node.x, node.y, node.width, node.height),
            Rect(node.clipX, node.clipY, node.clipW, node.clipH),
        )

        operator fun minus(o: Box) = Box(bounds - o.bounds, clip - o.clip)

        fun place(node: SceneNode, by: Box, at: Float) {
            node.x = bounds.x + by.bounds.x * at
            node.y = bounds.y + by.bounds.y * at
            node.width = bounds.width + by.bounds.width * at
            node.height = bounds.height + by.bounds.height * at
            node.clipX = clip.x + by.clip.x * at
            node.clipY = clip.y + by.clip.y * at
            node.clipW = clip.width + by.clip.width * at
            node.clipH = clip.height + by.clip.height * at
        }
    }

    /** A node in the layout the keyboard leaves, and the scroll offset it showed. */
    private class Left(node: SceneNode, val scrollY: Float) {
        val generation = node.generation
        val box = Box(node)
        val contentHeight = node.contentHeight
    }

    private class Shift(left: Left, node: SceneNode, var start: Float) {
        val generation = node.generation
        val leftContent = left.contentHeight
        var to = Box(node)
        var contentHeight = node.contentHeight
        val by = left.box - to
        val offset = node.scrollY
        val scrollBy = left.scrollY - offset
        var scroll = 0f
        var range = 0f

        fun committed(node: SceneNode) {
            to = Box(node)
            contentHeight = node.contentHeight
        }

        // Content that fits is reported as tall as its viewport, so only the smaller viewport bounds it.
        fun scrollable(height: Float): Float {
            val content = if (contentHeight > to.bounds.height) contentHeight else minOf(contentHeight, leftContent)
            return (content - height).coerceAtLeast(0f)
        }
    }

    private val shifts = HashMap<Int, Shift>()
    private var leaving: Map<Int, Left>? = null
    private var laidOut: WindowSample? = null
    private var animation: Any? = null
    private var onFrame: () -> Unit = {}
    private var onStill: (() -> Unit)? = null
    private var keyboard = 0f
    private var from = 0f

    // A page inside the safe area rests on the system bar. A covering page rests behind it.
    private var inSafeArea = false

    // What remains of the travel, from 1 to 0.
    private var remaining = 0f
    private var held = 0f

    fun attach(root: View, onFrame: () -> Unit) {
        if (Build.VERSION.SDK_INT < 30) return
        this.onFrame = onFrame
        val density = root.resources.displayMetrics.density
        root.setWindowInsetsAnimationCallback(
            object : WindowInsetsAnimation.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onPrepare(animation: WindowInsetsAnimation) {
                    if (animation.typeMask and WindowInsets.Type.ime() != 0) begin(animation)
                }

                override fun onProgress(insets: WindowInsets, running: MutableList<WindowInsetsAnimation>): WindowInsets {
                    move(insets.getInsets(WindowInsets.Type.ime()).bottom / density)
                    return insets
                }

                override fun onEnd(animation: WindowInsetsAnimation) {
                    // Reversing the keyboard ends one animation and prepares the next in the same call.
                    if (end(animation)) root.post(::settle)
                }
            },
        )
    }

    /** End the canvas at the keyboard once it is still. Until then the canvas continues behind it. */
    fun pad(window: WindowSample, bottom: Float, pad: (WindowSample) -> Unit) {
        inSafeArea = true
        val still = { pad(window.copy(bottom = bottom)) }
        if (animation == null || bottom <= window.bottom) {
            onStill = null
            still()
        } else {
            pad(window)
            onStill = still
        }
    }

    /** The page covers the safe area from now on. */
    fun unpad() {
        inSafeArea = false
        onStill = null
    }

    /** Put every box at its committed place while a delta laid out for [window] is applied. */
    fun hold(window: WindowSample) {
        val previous = laidOut
        val shown = HashMap<Int, Float>()
        if (remaining != 0f && previous != window) {
            for (id in shifts.keys) scene.nodes[id]?.let { shown[id] = shownScrollY(it, it.scrollY) }
        }
        laidOut = window
        held = remaining
        present(0f)
        if (previous == null || previous == window) return
        if (animation != null && previous == window.copy(keyboard = previous.keyboard)) {
            from = previous.keyboard
            leaving = scene.nodes.mapValues { (id, node) -> Left(node, shown[id] ?: node.scrollY) }
        } else {
            // Distances measured in another window, such as before a rotation, do not apply.
            shifts.clear()
        }
    }

    /** Return the boxes to where the keyboard is. */
    fun release() {
        val left = leaving
        leaving = null
        if (animation == null) keyboard = laidOut!!.keyboard
        if (left == null) {
            shifts.entries.removeAll { (id, shift) ->
                val node = scene.nodes[id]
                node?.generation != shift.generation || node.animatingLayout
            }
            for ((id, shift) in shifts) shift.committed(scene.nodes.getValue(id))
        } else {
            shifts.clear()
            for ((id, was) in left) {
                val node = scene.nodes[id] ?: continue
                // An authored layout transition owns its box, and a sheet places its own card.
                if (node.generation != was.generation || node.animatingLayout) continue
                val shift = Shift(was, node, if (held == 0f) 1f else 0f)
                if (!(shift.by.bounds.isZero && shift.by.clip.isZero && shift.scrollBy == 0f) && !inDialog(node)) shifts[id] = shift
            }
        }
        if (shifts.isEmpty()) return
        if (left == null) present(held) else follow()
        onFrame()
    }

    val isMoving get() = remaining != 0f

    /** Run [block] on committed geometry between frames. */
    fun <T> settled(block: () -> T): T {
        val at = remaining
        if (at == 0f) return block()
        present(0f)
        try {
            return block()
        } finally {
            present(at)
        }
    }

    /** Where a scroller at [y] in the final layout is shown now. */
    fun shownScrollY(node: SceneNode, y: Float): Float {
        val shift = (if (remaining == 0f) null else shifts[node.id]) ?: return y
        return (y + shift.scroll).coerceIn(0f, shift.range)
    }

    /** The size to decode a displaced image at. */
    fun imageWidth(node: SceneNode): Float? = committed(node)?.width

    fun imageHeight(node: SceneNode): Float? = committed(node)?.height

    private fun committed(node: SceneNode) = if (remaining == 0f) null else shifts[node.id]?.to?.bounds

    fun begin(animation: Any) {
        this.animation = animation
    }

    fun move(keyboard: Float) {
        if (animation == null) return
        this.keyboard = keyboard
        if (shifts.isEmpty()) return
        follow()
        onFrame()
    }

    fun end(animation: Any): Boolean {
        if (this.animation !== animation) return false
        this.animation = null
        return true
    }

    fun settle() {
        if (animation != null) return
        keyboard = laidOut?.keyboard ?: 0f
        onStill?.invoke()
        onStill = null
        if (shifts.isEmpty()) return
        present(0f)
        shifts.clear()
        onFrame()
    }

    // The keyboard covers the system bar, so it displaces a page above the bar only once it is taller.
    private fun inset(keyboard: Float) = if (inSafeArea) maxOf(laidOut!!.bottom, keyboard) else keyboard

    // Every box shares the fraction, so boxes that meet in both layouts also meet between them.
    private fun follow() {
        val start = inset(from)
        val end = inset(laidOut!!.keyboard)
        present(if (start == end) 0f else ((end - inset(keyboard)) / (end - start)).coerceIn(0f, 1f))
    }

    private fun present(next: Float) {
        if (next == remaining) return
        remaining = next
        for ((id, shift) in shifts) {
            val node = scene.nodes[id] ?: continue
            val by = shift.by
            shift.to.place(node, by, next)
            // The largest scroll offset stays the final layout's.
            if (node.isScrollable) node.contentHeight = shift.contentHeight + by.bounds.height * next
            shift.range = shift.scrollable(node.height)
            // A keyboard that turns back starts at the offset shown then, and Android may first return it
            // to the bottom.
            shift.start = maxOf(shift.start, next)
            val scrollBy = if (next == 0f) 0f else shift.scrollBy * next / shift.start
            shift.scroll = (shift.offset + scrollBy).coerceIn(0f, shift.range) - shift.offset
            val moved = by.bounds.sizeIsZero && by.clip.isZero
            scene.markEnclosingRowDirty(if (moved) node.parentId else id)
        }
    }

    private fun inDialog(node: SceneNode): Boolean {
        var cur: SceneNode? = node
        for (depth in 0 until MAX_SCENE_DEPTH) {
            if (cur == null) return false
            if (cur.isDialogRoot) return true
            cur = scene.nodes[cur.parentId]
        }
        return false
    }
}
