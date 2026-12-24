package exact.android

import kotlin.math.cos
import kotlin.math.sin

internal typealias ListLanding = () -> Pair<Float, Float>?

internal class CanvasHitResult(
    private val rootOverride: Int = 0,
    private val wheel: Boolean = false,
) : CanvasHitState() {
    var pressableId = 0
    var pressableGen = 0
    var pressableX = 0f
    var pressableY = 0f
    var pressableTouchX = 0f
    var pressableTouchY = 0f
    var pressableW = 0f
    var pressableH = 0f
    var scrollId = 0
    val scrollables = ArrayList<Int>(4)
    val gestures = ArrayList<Int>(4)
    var fieldId: Int = 0
    var nativeViewId: Int = 0
    var videoTap: VideoTouch? = null
    var hitAny: Boolean = false

    fun press(node: SceneNode, sx: Float, sy: Float, nx: Float, ny: Float, height: Float) {
        pressableId = node.id
        pressableGen = node.generation
        pressableX = sx
        pressableY = sy
        pressableTouchX = sx + nx
        pressableTouchY = sy + ny
        pressableW = node.shownWidth
        pressableH = height
    }

    private var axes = 3
    private class Candidate(node: SceneNode, var axes: Int) {
        val id = node.id
        private val generation = node.generation
        private val token = node.inputIdentity()
        private fun mounted(node: SceneNode) = node.generation == generation && node.inputToken === token
        fun live(node: SceneNode) = mounted(node) && node.isScrollable && !node.inert
        fun target(scene: SceneState, root: Int) = scene.nodes[id]?.takeIf {
            mounted(it) && it.width > 0f && it.height > 0f && isCanvasTargetLive(scene, id, generation, root)
        }
    }
    private val candidates = ArrayList<Candidate>(2)

    internal fun scrollerAt(index: Int, scene: SceneState, axis: Int): SceneNode? {
        val candidate = candidates[index]
        if (candidate.axes and axis == 0) return null
        return candidate.target(scene, rootOverride)?.takeIf { it.isScrollable }
    }

    // The hit unwinds from child to parent. An outer policy cannot revoke an inner pan.
    fun include(node: SceneNode) {
        val touch = if (CANVAS_SCROLL && wheel) 0 else node.motion?.touch ?: 0
        axes = axes and when (touch) {
            1 -> 0
            2 -> ExactCanvasView.SCROLL_AXIS_X
            3 -> ExactCanvasView.SCROLL_AXIS_Y
            else -> 3
        }
        if (node.hasGesture || node.isReorderHandle) gestures.add(node.id)
        includeScroll(node)
        if (LAYOUT_PANS) includePan(this, node, candidates.size)
    }

    private fun includeScroll(node: SceneNode) {
        if (!node.isScrollable || axes == 0) return
        if (axes == ExactCanvasView.SCROLL_AXIS_X && !node.canScrollX) return
        if (axes == ExactCanvasView.SCROLL_AXIS_Y && !node.canScrollY) return
        candidates.add(Candidate(node, axes))
        scrollables.add(node.id)
        if (scrollId == 0) scrollId = node.id
    }

    var landing: ListLanding? = null
    fun trackScroll(node: SceneNode, end: ListLanding) {
        landing = end
        candidates.add(Candidate(node, 3))
    }

    fun owns(node: SceneNode?) = node != null && candidates.any { it.id == node.id && it.live(node) }

    fun live(scene: SceneState, id: Int, root: Int, captured: Boolean = false): Boolean {
        val node = scene.nodes[id] ?: return false
        return root == rootOverride && owns(node) && scene.canReplayScroll(node, root, captured)
    }

    // Losing only scrollability keeps taps and pans eligible. Pan and refresh indices stay fixed.
    fun refreshScrollers(scene: SceneState): Boolean {
        for (index in candidates.indices) {
            val candidate = candidates[index]
            val node = candidate.target(scene, rootOverride) ?: return false
            if (!node.isScrollable) candidate.axes = 0
        }
        return true
    }

    fun canScrollAny(scene: SceneState): Boolean = candidates.any { c ->
        val n = scene.nodes[c.id]
        n != null && c.live(n) &&
            ((c.axes and ExactCanvasView.SCROLL_AXIS_X != 0 && n.canScrollX) ||
                (c.axes and ExactCanvasView.SCROLL_AXIS_Y != 0 && n.canScrollY))
    }

    fun choose(scene: SceneState, dx: Float, dy: Float): ExactCanvasView.ScrollAxisLock {
        val axis = if (horizontalDrag(dx, dy)) ExactCanvasView.SCROLL_AXIS_X else ExactCanvasView.SCROLL_AXIS_Y
        val valid = candidates.filterIndexed { i, _ -> scrollerAt(i, scene, axis) != null }
        if (valid.isEmpty()) return ExactCanvasView.ScrollAxisLock(0, ExactCanvasView.SCROLL_AXIS_NONE)
        val ids = IntArray(valid.size) { valid[it].id }
        return pickCanvasScrollAxisLock(scene, ids, ids[0], dx, dy)
    }

    fun gestureChain(): IntArray =
        if (gestures.isEmpty()) SceneNode.EMPTY_INTS else IntArray(gestures.size) { gestures[it] }

    fun scrollChain(): IntArray =
        if (scrollables.isEmpty()) SceneNode.EMPTY_INTS else IntArray(scrollables.size) { scrollables[it] }
}

internal fun hitTestScene(
    scene: SceneState,
    renderRootOverride: Int,
    transformFor: (Int) -> GestureController.TransformState?,
    xDp: Float,
    yDp: Float,
    nativeViewsEnabled: Boolean = EXACT_NATIVE_VIEWS_ENABLED && scene.trackNativeViews,
    hiddenReorderRowId: Int = 0,
    editorId: Int = 0,
    wheel: Boolean = false,
): CanvasHitResult {
    // Android already tested the editor and its viewport clip in pixels.
    // Rounding or a layout transition can put that point outside the scene boxes.
    val fieldPath = if (editorId == 0) null else hashSetOf(editorId).also { scene.markAncestors(editorId, it) }
    val result = CanvasHitResult(rootOverride = renderRootOverride, wheel = wheel)
    val hasActiveModal = scene.hasActiveModalEntry()
    if (renderRootOverride != 0) {
        val root = scene.nodes[renderRootOverride]
        if (root != null) {
            val colX = scene.columnOf(renderRootOverride)?.colX ?: 0f
            val offX = root.shownX + colX + scene.transforms.dx(root)
            val offY = root.shownY + scene.transforms.dy(root)
            hitTestNode(
                scene,
                transformFor,
                root,
                xDp + offX,
                yDp + offY,
                -offX,
                -offY,
                result,
                hasActiveModal = hasActiveModal,
                allowDialogRoot = true,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
                fieldPath = fieldPath,
            )
        }
        return result
    }
    for (i in scene.roots.size - 1 downTo 0) {
        val root = scene.nodes[scene.roots[i]] ?: continue
        if (hitTestNode(
                scene,
                transformFor,
                root,
                xDp,
                yDp,
                0f,
                0f,
                result,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
                fieldPath = fieldPath,
            )
        ) {
            break
        }
    }
    return result
}

private inline val SceneNode.hitPolicy: Int
    get() = if (LAYOUT_PANS && !isDisabled) motion?.policy ?: 0 else motion?.touch ?: 0

private fun hitTestNode(
    scene: SceneState,
    transformFor: (Int) -> GestureController.TransformState?,
    node: SceneNode,
    localX: Float,
    localY: Float,
    screenOffsetX: Float,
    screenOffsetY: Float,
    out: CanvasHitResult,
    hasActiveModal: Boolean,
    allowDialogRoot: Boolean = false,
    nativeViewsEnabled: Boolean = false,
    hiddenReorderRowId: Int = 0,
    fieldPath: Set<Int>? = null,
): Boolean {
    if ((NATIVE_CONTROLS && node.nativeControl) || node.isCovered || (node.isDialogRoot && !allowDialogRoot) || node.opacity <= 0f ||
        (EXACT_NATIVE_VIEWS_ENABLED && hiddenReorderRowId != 0 && node.id == hiddenReorderRowId)
    ) {
        return false
    }
    if (node.inert && !hasActiveModal) return false
    val gt = transformFor(node.id)
    if (EXACT_NATIVE_VIEWS_ENABLED && gt != null && gt.opacity <= 0f) return false
    val effH = gt.heightOr(node.shownHeight)
    val column = scene.columnOf(node.id)
    val colX = column?.colX ?: 0f
    val nx: Float
    val ny: Float
    val sx: Float
    val sy: Float
    val dxNode = node.shownX + scene.transforms.dx(node)
    val dyNode = node.shownY + scene.transforms.dy(node)
    if (gt != null && gt.hasNonIdentity()) {
        if (EXACT_NATIVE_VIEWS_ENABLED && gt.scale <= 0f) return false
        val cx = node.shownWidth * 0.5f
        val cy = effH * 0.5f
        val dx = localX - (dxNode + colX + gt.tx + cx)
        val dy = localY - (dyNode + gt.ty + cy)
        val rad = -gt.rotateDeg * (Math.PI / 180.0)
        val c = cos(rad).toFloat()
        val s = sin(rad).toFloat()
        val sc = if (EXACT_NATIVE_VIEWS_ENABLED) gt.scale else gt.scale.coerceAtLeast(0.05f)
        nx = (dx * c - dy * s) / sc + cx
        ny = (dx * s + dy * c) / sc + cy
        sx = screenOffsetX + dxNode + colX + gt.tx
        sy = screenOffsetY + dyNode + gt.ty
    } else {
        nx = localX - dxNode - colX
        ny = localY - dyNode
        sx = screenOffsetX + dxNode + colX
        sy = screenOffsetY + dyNode
    }
    val allowOverflow = !node.isScrollable && !node.clipEnabled && node.children.isNotEmpty() && scene.isOverflowAncestor(node.id)
    val inBounds = effH > 0f && nx >= 0f && ny >= 0f && nx <= node.shownWidth && ny <= effH
    val onFieldPath = fieldPath?.contains(node.id) == true
    val inside = inBounds || onFieldPath
    val outsideColumn = column != null &&
        (nx > column.colW || (EXACT_NATIVE_VIEWS_ENABLED && (nx < 0f || ny < 0f)))
    val outside = outsideColumn || !inBounds && !allowOverflow &&
        (effH <= 0f || node.isScrollable || node.clipEnabled || node.id !in scene.gestureAncestors)
    if (outside && !onFieldPath) return false
    if (INLINE_CONTROLS && inside && out.pressInline(scene, node, sx, sy, nx, ny)) return true
    val childX = if (node.isScrollable) nx + node.scrollX else nx
    val scrollY = if (node.isScrollable) scene.shownScrollY(node) else 0f
    val childY = ny + scrollY
    val childSx = if (node.isScrollable) sx - node.scrollX else sx
    val childSy = sy - scrollY
    val clipped = outside || ROUNDED_CLIPS && scene.outsideRoundedClip(node, nx, ny, effH) ||
        node.kind == KIND_SVG || !node.isScrollable && node.clipEnabled &&
        (nx < node.clipX || ny < node.clipY || nx > node.clipX + node.clipW || ny > node.clipY + node.clipH)
    for (i in node.children.size - 1 downTo 0) {
        if (clipped && !onFieldPath || INLINE_CONTROLS && node.kind == KIND_TEXT) break
        // Where this node clips its children, only the editor can claim the extra pixel.
        val childId = node.children[i]
        if (clipped && childId !in fieldPath!!) continue
        val child = scene.nodes[childId] ?: continue
        if (hitTestNode(
                scene,
                transformFor,
                child,
                childX,
                childY,
                childSx,
                childSy,
                out,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
                fieldPath = fieldPath,
            )
        ) {
            if (!node.inert) {
                out.include(node)
                if (inside && out.fieldId == 0 && out.pressableId == 0 &&
                    node.isPressable && !node.isDisabled && !node.isPointerNone
                ) {
                    out.press(node, sx, sy, nx, ny, effH)
                }
            }
            return true
        }
    }
    if (node.inert || !inside || node.isPointerNone) return false
    // An editor owns its content box even when its background is transparent.
    if (node.isEditable) {
        out.fieldId = node.id
        out.hitAny = true
        out.include(node)
        return true
    }
    if (EXACT_VIDEO_CONTROLS_ENABLED && node.kind == KIND_VIDEO && !node.isDisabled) {
        val controls = scene.videoControls?.invoke(node.id)
        if (controls != null && pointInsideRoundedNativeNode(node, nx, ny, effH)) {
            // Only the visible bar takes the native stream. Keep body drags on
            // the canvas even if scrolling retires the player before release.
            if (controls.hitsBar(effH - ny)) {
                out.nativeViewId = node.id
            } else {
                out.videoTap = controls
                out.press(node, sx, sy, nx, ny, effH)
            }
            out.hitAny = true
            out.include(node)
            return true
        }
    }
    if (EXACT_NATIVE_VIEWS_ENABLED && nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW && node.shownWidth > 0f && effH > 0f) {
        if (!pointInsideRoundedNativeNode(node, nx, ny, effH)) return false
        if (!node.isDisabled) out.nativeViewId = node.id
        out.hitAny = true
        out.include(node)
        return true
    }
    if (!node.hasGesture && !node.isReorderHandle && !node.isScrollable &&
        node.bgColor == 0 && (!EXACT_GRADIENTS_ENABLED || !scene.gradients.isPainted(node.id)) &&
        (!node.isPressable || node.isDisabled) && node.hitPolicy == 0) return false
    if (EXACT_NATIVE_VIEWS_ENABLED && nativeViewsEnabled &&
        !node.hasGesture && !node.isReorderHandle && !node.isScrollable &&
        (!node.isPressable || node.isDisabled) && node.hitPolicy == 0 &&
        node.shownWidth > 0f && effH > 0f && !pointInsideRoundedNativeNode(node, nx, ny, effH)
    ) return false
    if (EXACT_NATIVE_VIEWS_ENABLED) out.hitAny = true
    out.include(node)
    if (node.isPressable && !node.isDisabled && !node.isPointerNone && out.pressableId == 0) {
        out.press(node, sx, sy, nx, ny, effH)
        return true
    }
    return true
}
