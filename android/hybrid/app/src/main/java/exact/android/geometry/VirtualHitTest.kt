package exact.android

import android.view.accessibility.AccessibilityNodeProvider
import kotlin.math.cos
import kotlin.math.sin

internal const val TRANSFORM_HIT_TEST = true
private const val AX_PAINTED_OVERLAY_SENTINEL = Int.MIN_VALUE + 2

internal fun hitVirtualAtWithTransforms(
    scene: SceneState,
    xDp: Float,
    yDp: Float,
    viewW: Float,
    viewH: Float,
    transformFor: (Int) -> GestureController.TransformState?,
    hiddenReorderRowId: Int,
    renderRootOverride: Int,
    nativeViewsEnabled: Boolean,
    includeSentinels: Boolean,
): Int {
    val hostId = AccessibilityNodeProvider.HOST_VIEW_ID
    if (xDp < 0f || yDp < 0f || xDp > viewW || yDp > viewH) return hostId
    val hasActiveModal = scene.hasActiveModalEntry()
    if (renderRootOverride != 0) {
        if (scene.isEffectivelyAxHidden(renderRootOverride)) return hostId
        val root = scene.nodes[renderRootOverride] ?: return hostId
        val colX = scene.columnOf(renderRootOverride)?.colX ?: 0f
        val hit = hitVirtualNode(
            scene = scene,
            node = root,
            localX = xDp + root.shownX + colX + scene.transforms.dx(root),
            localY = yDp + root.shownY + scene.transforms.dy(root),
            parentAlpha = 1f,
            clipBottomDp = viewH + root.shownY + scene.transforms.dy(root),
            transformFor = transformFor,
            hiddenReorderRowId = hiddenReorderRowId,
            hasActiveModal = hasActiveModal,
            allowDialogRoot = true,
            nativeViewsEnabled = nativeViewsEnabled,
        )
        if (hit == AX_PAINTED_OVERLAY_SENTINEL) return hostId
        val isSentinel = hit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL ||
            hit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
        return if (!includeSentinels && isSentinel) hostId else hit
    }
    var paintedOverlaySeen = false
    for (i in scene.roots.size - 1 downTo 0) {
        val root = scene.nodes[scene.roots[i]] ?: continue
        val hit = hitVirtualNode(
            scene = scene,
            node = root,
            localX = xDp,
            localY = yDp,
            parentAlpha = 1f,
            clipBottomDp = viewH,
            transformFor = transformFor,
            hiddenReorderRowId = hiddenReorderRowId,
            hasActiveModal = hasActiveModal,
            nativeViewsEnabled = nativeViewsEnabled,
        )
        if (hit == AX_PAINTED_OVERLAY_SENTINEL) {
            paintedOverlaySeen = true
            continue
        }
        if (hit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL) {
            val resolved = if (paintedOverlaySeen) {
                CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
            } else {
                CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
            }
            return if (includeSentinels) resolved else hostId
        }
        if (hit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL) {
            return if (includeSentinels) hit else hostId
        }
        if (hit != hostId) return hit
    }
    return hostId
}

private fun hitVirtualNode(
    scene: SceneState,
    node: SceneNode,
    localX: Float,
    localY: Float,
    parentAlpha: Float,
    clipBottomDp: Float,
    transformFor: (Int) -> GestureController.TransformState?,
    hiddenReorderRowId: Int,
    hasActiveModal: Boolean,
    allowDialogRoot: Boolean = false,
    nativeViewsEnabled: Boolean = false,
): Int {
    val hostId = AccessibilityNodeProvider.HOST_VIEW_ID
    if ((NATIVE_CONTROLS && node.nativeControl) || node.isCovered || (node.isDialogRoot && !allowDialogRoot) || node.isAxHidden || node.id == hiddenReorderRowId) {
        return hostId
    }
    if (node.inert && !hasActiveModal) return hostId
    val gt = transformFor(node.id)
    val effAlpha = parentAlpha * node.opacity * (gt?.opacity ?: 1f)
    if (effAlpha <= 0f) return hostId
    val column = scene.columnOf(node.id)
    val colX = column?.colX ?: 0f
    val h = gt.heightOr(node.shownHeight)
    if (h <= 0f && (node.isScrollable || node.clipEnabled || node.children.isEmpty())) return hostId
    val dxNode = node.shownX + scene.transforms.dx(node)
    val dyNode = node.shownY + scene.transforms.dy(node)
    val nx: Float
    val ny: Float
    if (gt != null && gt.hasNonIdentity()) {
        if (gt.scale <= 0f) return hostId
        val cx = node.shownWidth * 0.5f
        val cy = h * 0.5f
        val dx = localX - (dxNode + colX + gt.tx + cx)
        val dy = localY - (dyNode + gt.ty + cy)
        val rad = -gt.rotateDeg * (Math.PI / 180.0)
        val c = cos(rad).toFloat()
        val s = sin(rad).toFloat()
        val sc = gt.scale
        nx = (dx * c - dy * s) / sc + cx
        ny = (dx * s + dy * c) / sc + cy
    } else {
        nx = localX - dxNode - colX
        ny = localY - dyNode
    }
    val inOwnBounds = node.shownWidth > 0f && h > 0f && nx >= 0f && ny >= 0f && nx <= node.shownWidth && ny <= h &&
        (column == null || (column.colW > 0f && nx <= column.colW))
    val allowOverflow = !node.isScrollable && !node.clipEnabled && node.children.isNotEmpty() &&
        (node.id in scene.gestureAncestors || scene.isOverflowAncestor(node.id))
    if (!inOwnBounds && !allowOverflow) return hostId
    val localClipBottom = clipBottomDp - dyNode - (gt?.ty ?: 0f)
    if (column != null && (nx < 0f || ny < 0f || nx > column.colW || ny > maxOf(h, localClipBottom))) {
        return hostId
    }
    val clipped = ROUNDED_CLIPS && scene.outsideRoundedClip(node, nx, ny, h) || !node.isScrollable && node.clipEnabled &&
        (nx < node.clipX || ny < node.clipY || nx > node.clipX + node.clipW || ny > node.clipY + node.clipH)
    val childX = if (node.isScrollable) nx + node.scrollX else nx
    val scrollY = if (node.isScrollable) scene.shownScrollY(node) else 0f
    val childY = ny + scrollY
    val nextClipBottom = when {
        node.isScrollable -> minOf(localClipBottom, h) + scrollY
        node.clipEnabled -> minOf(localClipBottom, node.clipY + node.clipH)
        column != null -> maxOf(h, localClipBottom)
        else -> localClipBottom
    }
    var paintedOverlaySeen = false
    if (!clipped) {
        if (INLINE_CONTROLS && inOwnBounds && node.kind == KIND_TEXT && node.children.isNotEmpty() &&
            !node.inert && !node.isPointerNone
        ) scene.inlineHit(node, nx, ny, accessible = true)?.let { return it.first.id }
        for (i in node.children.size - 1 downTo 0) {
            if (INLINE_CONTROLS && node.kind == KIND_TEXT) break
            val child = scene.nodes[node.children[i]] ?: continue
            val childHit = hitVirtualNode(
                scene = scene,
                node = child,
                localX = childX,
                localY = childY,
                parentAlpha = effAlpha,
                clipBottomDp = nextClipBottom,
                transformFor = transformFor,
                hiddenReorderRowId = hiddenReorderRowId,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
            )
            if (childHit == AX_PAINTED_OVERLAY_SENTINEL) {
                paintedOverlaySeen = true
                continue
            }
            if (childHit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL) {
                return if (paintedOverlaySeen) {
                    if (inOwnBounds && !node.inert && !node.isPointerNone && CanvasAccessibility.isExposableNode(node)) {
                        node.id
                    } else {
                        CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
                    }
                } else {
                    CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
                }
            }
            if (childHit != hostId) {
                return if (childHit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL &&
                    inOwnBounds && !node.inert && !node.isPointerNone && CanvasAccessibility.isExposableNode(node)
                ) {
                    node.id
                } else {
                    childHit
                }
            }
        }
    }
    if (paintedOverlaySeen && (node.inert || !inOwnBounds || node.isPointerNone)) {
        return AX_PAINTED_OVERLAY_SENTINEL
    }
    if (node.inert || !inOwnBounds || node.isPointerNone) return hostId
    if (nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW) {
        if (!pointInsideRoundedNativeNode(node, nx, ny, h)) {
            return if (paintedOverlaySeen) AX_PAINTED_OVERLAY_SENTINEL else hostId
        }
        return if (paintedOverlaySeen) {
            CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
        } else {
            CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
        }
    }
    if (CanvasAccessibility.isExposableNode(node)) return node.id
    val insideRounded = !nativeViewsEnabled || pointInsideRoundedNativeNode(node, nx, ny, h)
    val opaqueBarrier = scene.hasOpaqueBackground(node, OPAQUE_ALPHA_THRESHOLD) &&
        effAlpha >= OPAQUE_OPACITY_THRESHOLD && insideRounded
    if (opaqueBarrier) return CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
    if (nativeViewsEnabled) {
        val painted = (node.bgColor ushr 24) != 0 || (EXACT_GRADIENTS_ENABLED && scene.gradients.isPainted(node.id))
        if (paintedOverlaySeen || (painted && effAlpha > 0f && insideRounded)) return AX_PAINTED_OVERLAY_SENTINEL
    }
    return hostId
}
