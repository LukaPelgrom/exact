package exact.android

import android.graphics.Matrix
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Region
import kotlin.math.roundToInt

internal const val ROUNDED_CLIPS = true

// Keep one scratch buffer with the scene's nodes. Square clips use a plain HashMap.
internal class SceneNodes<K, V>(capacity: Int) : HashMap<K, V>(capacity) {
    val clipRadii = FloatArray(8)
}

// A paragraph paints its runs as part of its own label, before the child clip.
private val SceneNode.hasPaintedChildren: Boolean
    get() = kind != KIND_TEXT && children.isNotEmpty()

private val SceneNode.roundedClip: Boolean
    get() = clipEnabled && (radiusTL > 0f || radiusTR > 0f || radiusBR > 0f || radiusBL > 0f)

private fun FloatArray.outerRadii(n: SceneNode) {
    fill(n.radiusTL, 0, 2)
    fill(n.radiusTR, 2, 4)
    fill(n.radiusBR, 4, 6)
    fill(n.radiusBL, 6, 8)
}

// Visit the padding edge and, when Android shrinks an inset corner, the outer edge too.
// The visitor consumes the scene's scratch radii before the next edge overwrites them.
private inline fun SceneState.clipEdges(
    n: SceneNode, h: Float, visit: (Float, Float, Float, Float, FloatArray) -> Unit,
) {
    val r = (nodes as SceneNodes).clipRadii
    r.outerRadii(n)
    val inset = n.borderLeft > 0f || n.borderTop > 0f || n.borderRight > 0f || n.borderBottom > 0f
    if (inset) insetRadii(r, n.shownWidth, h, n.borderTop, n.borderRight, n.borderBottom, n.borderLeft)
    val outer = inset && !radiiFit(r, n.clipW, n.clipH)
    visit(n.clipX, n.clipY, n.clipW, n.clipH, r)
    if (outer) {
        r.outerRadii(n)
        visit(0f, 0f, n.shownWidth, h, r)
    }
}

internal fun SceneState.outsideRoundedClip(n: SceneNode, x: Float, y: Float, h: Float): Boolean {
    if (!n.roundedClip || !n.hasPaintedChildren) return false
    clipEdges(n, h) { left, top, w, height, r ->
        val u = x - left
        val v = y - top
        if (w <= 0f || height <= 0f || u < 0f || u > w || v < 0f || v > height) return true
        // addRoundRect squares a corner with either radius zero, then fits the remaining arcs.
        for (i in 0..6 step 2) {
            if (r[i] == 0f || r[i + 1] == 0f) {
                r[i] = 0f
                r[i + 1] = 0f
            }
        }
        insetRadii(r, w, height, 0f, 0f, 0f, 0f)
        for (i in 0..6 step 2) {
            val dx = if (i == 0 || i == 6) u else w - u
            val dy = if (i < 4) v else height - v
            if (dx < r[i] && dy < r[i + 1]) {
                val a = 1f - dx / r[i]
                val b = 1f - dy / r[i + 1]
                if (a * a + b * b > 1f) return true
            }
        }
    }
    return false
}

// The transform follows the content. Its clip stays in screen pixels when the content scrolls.
internal class ClipMatrix(parent: Matrix) : Matrix(parent) {
    private var clip: Region? = (parent as? ClipMatrix)?.clip

    private inline fun Region.intersectPath(density: Float, draw: Path.() -> Unit): Region {
        val path = Path().apply(draw)
        path.transform(Matrix(this@ClipMatrix).apply { postScale(density, density) })
        return Region().apply { setPath(path, this@intersectPath) }
    }

    fun clipChildren(
        scene: SceneState, n: SceneNode, h: Float, density: Float,
        left: Int, top: Int, right: Int, bottom: Int,
    ) {
        if (!n.hasPaintedChildren || !n.isScrollable && !n.clipEnabled) return
        if (!n.roundedClip) {
            val parent = clip ?: return
            clip = parent.intersectPath(density) {
                if (n.isScrollable) addRect(0f, 0f, n.shownWidth, h, Path.Direction.CW)
                else addRect(n.clipX, n.clipY, n.clipX + n.clipW, n.clipY + n.clipH, Path.Direction.CW)
            }
            return
        }
        var visible = clip ?: Region(left, top, right, bottom)
        scene.clipEdges(n, h) { x, y, w, height, radii ->
            visible = visible.intersectPath(density) {
                addRoundRect(x, y, x + w, y + height, radii, Path.Direction.CW)
            }
        }
        clip = visible
    }

    fun mapVisible(box: RectF, density: Float) {
        val parent = clip
        if (parent == null) {
            mapRect(box)
            return
        }
        val bounds = if (rectStaysRect()) {
            mapRect(box)
            val l = (box.left * density).roundToInt()
            val t = (box.top * density).roundToInt()
            val r = (box.right * density).roundToInt()
            val b = (box.bottom * density).roundToInt()
            if (parent.quickContains(l, t, r, b)) return
            Region(l, t, r, b).apply { op(parent, Region.Op.INTERSECT) }.bounds
        } else {
            parent.intersectPath(density) { addRect(box, Path.Direction.CW) }.bounds
        }
        box.set(bounds.left / density, bounds.top / density, bounds.right / density, bounds.bottom / density)
    }
}

internal fun Matrix.mapInlineFragment(box: RectF, density: Float) =
    (this as ClipMatrix).mapVisible(box, density)
