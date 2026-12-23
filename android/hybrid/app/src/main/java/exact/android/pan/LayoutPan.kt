package exact.android

import android.view.MotionEvent
import android.view.VelocityTracker

internal const val LAYOUT_PANS = true

internal class PanTarget(node: SceneNode, val policy: Int, val scrollCount: Int) {
    val id = node.id
    val generation = node.generation
    private val mountedAt = node.mountedAt
    private val token = node.inputIdentity()

    fun mounted(scene: SceneState, root: Int): Boolean {
        val node = scene.nodes[id] ?: return false
        return node.inputToken === token && node.mountedAt == mountedAt &&
            isCanvasTargetLive(scene, id, generation, root, captured = true)
    }

    fun enabled(scene: SceneState): Boolean {
        val node = scene.nodes[id] ?: return false
        return node.motion?.policy == policy && !node.isDisabled && !node.isPointerNone
    }

    fun live(scene: SceneState, root: Int) =
        enabled(scene) && mounted(scene, root) && isCanvasTargetLive(scene, id, generation, root)
}

internal abstract class CanvasHitState {
    internal var pans: ArrayList<PanTarget>? = null
    val hasPan get() = !pans.isNullOrEmpty()

    var panDown: MotionEvent? = null
    fun rememberPanDown(event: MotionEvent) { panDown = MotionEvent.obtain(event) }

    fun discardPans() {
        panDown?.recycle()
        panDown = null
        pans = null
    }

    fun refreshPans(scene: SceneState, root: Int) {
        pans?.removeAll { !it.live(scene, root) }
        if (!hasPan) discardPans()
    }
}

internal fun includePan(hit: CanvasHitState, node: SceneNode, scrollCount: Int) {
    val policy = node.motion?.policy ?: 0
    if (policy and 4 != 0 && !node.isDisabled && !node.isPointerNone) {
        val targets = hit.pans ?: ArrayList<PanTarget>(1).also { hit.pans = it }
        targets.add(PanTarget(node, policy, scrollCount))
    }
}

internal fun CanvasHitResult.choosePan(scene: SceneState, root: Int, dx: Float, dy: Float): PanTarget? {
    if (!dx.isFinite() || !dy.isFinite() || (dx == 0f && dy == 0f)) return null
    val horizontal = horizontalDrag(dx, dy)
    val axis = if (horizontal) ExactCanvasView.SCROLL_AXIS_X else ExactCanvasView.SCROLL_AXIS_Y
    return pans?.firstOrNull { target ->
        if (!target.live(scene, root)) return@firstOrNull false
        val touch = target.policy and 3
        if (touch == 1) return@firstOrNull true
        if ((touch == 2 && horizontal) || (touch == 3 && !horizontal)) return@firstOrNull false
        // A policy on a pane cannot steal an axis already owned by a nested scroll view.
        (0 until target.scrollCount).none { index ->
            val node = scrollerAt(index, scene, axis) ?: return@none false
            when {
                touch != 0 && node.id == target.id -> false
                horizontal -> node.canScrollX
                else -> node.canScrollY && (touch != 0 || dy < 0f || node.scrollY > 0.5f)
            }
        }
    }
}

internal fun hasLayoutPan(scene: SceneState, nodeId: Int, root: Int, dx: Float, dy: Float): Boolean {
    val hit = CanvasHitResult(rootOverride = root)
    var id = nodeId
    for (depth in 0 until MAX_SCENE_DEPTH) {
        val node = scene.nodes[id] ?: return false
        hit.include(node)
        if (id == root || node.parentId == 0 || node.isDialogRoot) break
        id = node.parentId
    }
    return hit.choosePan(scene, root, dx, dy) != null
}

// NativeEvent tags from scene/tables/scene.json.
private const val PAN = 29
private const val PAN_RELEASE = 16
private const val PAN_CANCEL = 37

// A failed incremental update clears the pool. The owner can only settle a surviving
// drag after the replacement snapshot has been acknowledged.
abstract class CanvasPanState internal constructor() : PlacementOwner() {
    internal var activePan: LayoutPan? = null
    internal var interruptedPan: LayoutPan? = null

    internal fun interruptPan() {
        val active = activePan ?: return
        active.retire()
        interruptedPan = active
    }

    internal fun retireChangedPan(removed: IntArray, renewed: IntArray) {
        val pan = interruptedPan ?: activePan ?: return
        if (pan.id in removed || pan.id in renewed) {
            pan.retire()
            interruptedPan = null
        }
    }

    internal fun finishInterruptedPan() {
        val pan = interruptedPan ?: return
        interruptedPan = null
        pan.recover()
    }
}

internal class LayoutPan(
    private val target: PanTarget,
    private val scene: SceneState,
    private val root: Int,
    private val density: Float,
    private var lastX: Float,
    private var lastY: Float,
    private val send: (Int, Int, String) -> Unit,
) {
    private val document = scene.generation
    private var ended = false
    val id get() = target.id

    fun retire() {
        ended = true
        if (scene.activePan === this) scene.activePan = null
    }

    fun recover() {
        if (scene.generation == document &&
            isCanvasTargetLive(scene, id, target.generation, root, captured = true)
        ) sendEnd(true, 0f, 0f)
    }

    fun refresh(currentRoot: Int = root) {
        if (ended) return
        if (currentRoot != root || document != scene.generation || !target.mounted(scene, root)) {
            retire()
        } else if (!target.enabled(scene) || scene.isHiddenByCoverOrInert(target.id, root)) {
            finish(true, 0f, 0f)
        }
    }

    fun move(x: Float, y: Float) {
        refresh()
        if (ended || (x == lastX && y == lastY)) return
        val dx = (x - lastX) / density
        val dy = (y - lastY) / density
        if (!dx.isFinite() || !dy.isFinite()) return cancel()
        lastX = x
        lastY = y
        scene.activePan = this
        send(target.id, PAN, "$dx,$dy")
    }

    fun release(x: Float, y: Float, vx: Float, vy: Float) {
        move(x, y)
        finish(!vx.isFinite() || !vy.isFinite(), vx, vy)
    }

    fun cancel() {
        refresh()
        finish(true, 0f, 0f)
    }

    private fun finish(cancelled: Boolean, vx: Float, vy: Float) {
        if (ended) return
        retire()
        sendEnd(cancelled, vx, vy)
    }

    private fun sendEnd(cancelled: Boolean, vx: Float, vy: Float) {
        if (cancelled && (scene.nodes[target.id]?.motion?.policy ?: 0) and 16 != 0) {
            send(target.id, PAN_CANCEL, "")
        } else {
            // The owner must retire the contact even without a release listener.
            send(target.id, PAN_RELEASE, if (cancelled) "0,0" else "${vx / density},${vy / density}")
        }
    }
}

abstract class CanvasGestureState internal constructor() : CanvasTouchOrigin() {
    internal var layoutPan: LayoutPan? = null
    internal val hasActivePan get() = layoutPan != null
}

internal inline fun GestureController.beginLayoutPan(
    hit: CanvasHitResult?, event: MotionEvent, downX: Float, downY: Float, cancelPending: () -> Unit,
): Boolean {
    if (hit == null || !hit.hasPan || event.pointerCount != 1) return false
    val target = hit.choosePan(scene, canvasRoot, touchX(event) - downX, touchY(event) - downY) ?: return false
    cancelPending()
    val pan = LayoutPan(target, scene, canvasRoot, density, downX, downY, onCommit)
    layoutPan = pan
    pan.move(touchX(event), touchY(event))
    return true
}

// Restart from the actual down and deciding move. A child keeps the earlier moves below slop.
internal fun GestureController.startPanVelocity(tracker: VelocityTracker, event: MotionEvent, hit: CanvasHitResult?) {
    val down = hit?.panDown ?: return
    try {
        tracker.addMovement(down)
    } finally {
        hit.discardPans()
    }
    addTouchSample(tracker, event, touchX(event), touchY(event))
}

internal fun GestureController.refreshLayoutPans(hit: CanvasHitResult?) {
    hit?.refreshPans(scene, canvasRoot)
    layoutPan?.refresh(canvasRoot)
}

internal fun GestureController.cancelLayoutPan(hit: CanvasHitResult? = null, drain: Boolean = false) {
    hit?.discardPans()
    layoutPan?.cancel()
    // Surface loss can precede ACTION_CANCEL. Consume the remaining samples from that finger.
    if (!drain) layoutPan = null
}

internal fun GestureController.continueLayoutPan(event: MotionEvent, velocity: VelocityTracker?): Boolean {
    val pan = layoutPan ?: return false
    when (event.actionMasked) {
        MotionEvent.ACTION_MOVE -> pan.move(touchX(event), touchY(event))
        MotionEvent.ACTION_UP -> {
            layoutPan = null
            velocity?.computeCurrentVelocity(1000)
            pan.release(touchX(event), touchY(event), velocity?.xVelocity ?: 0f, velocity?.yVelocity ?: 0f)
        }
        // Keep consuming the contact until its last pointer lifts.
        MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> pan.cancel()
        else -> cancelLayoutPan()
    }
    return true
}
