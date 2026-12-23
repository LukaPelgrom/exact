package exact.android

import android.graphics.Matrix
import android.graphics.RectF

/** Finds where a platform view can stand in for a node. The view covers all that the canvas shows there. */
internal class ControlFrame(private val scene: SceneState, private val density: Float) {
    private val placement = FieldPlacement()
    private val box = RectF()
    private val frame = RectF()

    // One matrix for each level below a later sibling, kept between calls.
    private val places = mutableListOf<Matrix>()

    /**
     * The node's frame in page dp, or null when the view could not look or stack like the node.
     * The caller must copy a frame it keeps.
     */
    fun of(node: SceneNode): RectF? {
        if (node.isCovered || node.width <= 0f || node.height <= 0f || !placement.resolve(scene, node, 0, density) ||
            placement.left > EDGE || placement.top > EDGE ||
            placement.right < node.width - EDGE || placement.bottom < node.height - EDGE) return null
        val path = generateSequence(node) { scene.nodes[it.parentId] }.toList()
        if (path.any { !plain(it) || it.canScrollX || it.canScrollY || it !== node && it.cutsCorners }) return null
        var x = placement.x
        var y = placement.y
        box.set(x, y, x + node.width, y + node.height)
        for ((i, child) in path.withIndex()) {
            x -= child.x + (scene.columnOf(child.id)?.colX ?: 0f)
            y -= child.y
            val siblings = path.getOrNull(i + 1)?.children ?: scene.roots
            for (at in siblings.indexOf(child.id) + 1 until siblings.size) {
                if (reaches(siblings[at], x, y, 0)) return null
            }
        }
        return box
    }

    /**
     * Whether the node has no opacity, transform, blur, gesture or live region of its own. One that
     * [slides] may be moved sideways.
     */
    fun plain(node: SceneNode, slides: Boolean = false) = node.opacity == 1f && node.backdrop == null && !node.hasGesture &&
        !node.isAxLivePolite && !node.isAxLiveAssertive &&
        (node.motion?.let { it.scale == 1f && it.ty == 0f } ?: true) &&
        scene.transforms.visual(node.id, null) == null &&
        (slides || shift(node) == 0f) && scene.transforms.dy(node) == 0f

    /** How far a transform moves the node to the right. */
    fun shift(node: SceneNode) = if (scene.transforms.hasTransform(node.id)) scene.transforms.dx(node) else node.motion?.tx ?: 0f

    private val SceneNode.cutsCorners get() =
        clipEnabled && (radiusTL > 0f || radiusTR > 0f || radiusBR > 0f || radiusBL > 0f)

    /** An animated node counts where it comes to rest, since only a new scene places the views again. */
    private fun reaches(id: Int, x: Float, y: Float, depth: Int): Boolean {
        val node = scene.nodes[id] ?: return false
        if (depth > MAX_SCENE_DEPTH || node.isCovered || node.isDialogRoot || node.opacity <= 0f) return false
        if (places.size == depth) places.add(Matrix())
        val place = places[depth]
        if (depth == 0) place.setTranslate(x, y) else place.set(places[depth - 1])
        place.preTranslate(
            node.x + scene.transforms.dx(node) + (scene.columnOf(id)?.colX ?: 0f),
            node.y + scene.transforms.dy(node),
        )
        scene.transforms.visual(id, null)?.let {
            place.preRotate(it.rotateDeg, node.width * 0.5f, node.height * 0.5f)
        }
        node.motion?.let {
            if (!scene.transforms.hasTransform(id)) place.preTranslate(it.tx, it.ty)
            place.preScale(it.scale, it.scale, node.width * 0.5f, node.height * 0.5f)
        }
        val inside = place.meets(0f, 0f, node.width, node.height)
        if (inside && node.shows()) return true
        if (!inside && node.isScrollable) return false
        if (node.clipEnabled && !place.meets(node.clipX, node.clipY, node.clipW, node.clipH)) return false
        if (node.isScrollable) place.preTranslate(-node.scrollX, -scene.shownScrollY(node))
        return node.children.any { reaches(it, x, y, depth + 1) }
    }

    private fun Matrix.meets(left: Float, top: Float, width: Float, height: Float): Boolean {
        frame.set(left, top, left + width, top + height)
        mapRect(frame)
        // Neighbours that share an edge do not overlap.
        frame.inset(EDGE, EDGE)
        return RectF.intersects(frame, box)
    }

    /** A box without paint or input leaves the view below it visible and usable. */
    private fun SceneNode.shows() = kind != KIND_BOX || isPressable || hasGesture || isReorderHandle ||
        isScrollable || (motion?.touch ?: 0) != 0 || bgColor != 0 ||
        (EXACT_GRADIENTS_ENABLED && scene.gradients.isPainted(id)) ||
        borderLeft > 0f || borderRight > 0f || borderTop > 0f || borderBottom > 0f

    private companion object {
        const val EDGE = 0.5f
    }
}
