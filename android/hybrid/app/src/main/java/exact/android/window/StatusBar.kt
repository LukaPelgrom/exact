package exact.android

import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Path
import android.graphics.Region
import android.os.Build
import android.view.WindowInsets
import android.view.WindowInsetsController
import java.nio.ByteBuffer
import kotlin.math.roundToInt

internal const val STATUS_BAR_STYLE = true

open class StatusHost : PlacementOwner() {
    internal val icons = HashMap<SceneNode, Boolean>()
    internal var projection: StatusProjection? = null

    internal fun removeStatus(node: SceneNode) {
        icons.remove(node)
    }

    internal fun readStatus(node: SceneNode, buf: ByteBuffer) {
        when (buf.get(buf.position()).toInt()) {
            0x40, 0x41 -> icons[node] = buf.get().toInt() == 0x41
            else -> removeStatus(node)
        }
    }
}

internal fun SceneState.applyStatus(view: ExactCanvasView, paint: CanvasPrimitives) {
    if (Build.VERSION.SDK_INT < 30) return
    val controller = view.windowInsetsController ?: return
    val top = view.rootWindowInsets?.getInsets(WindowInsets.Type.statusBars())?.top ?: return
    val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
    val light = if (icons.isEmpty()) view.isDarkMode else {
        val probe = projection ?: StatusProjection().also { projection = it }
        probe.resolve(this, view, paint, (top - view.top).coerceAtLeast(1)) ?: view.isDarkMode
    }
    val flags = if (light) 0 else mask
    if (controller.systemBarsAppearance and mask != flags) controller.setSystemBarsAppearance(flags, mask)
}

// Carry only declaring shapes up to the window. Reuse the painter's exact padding and
// corner clips, including the second intersection when an inset radius exceeds the box.
internal class StatusProjection : Canvas() {
    private val shape = Path()
    private val rect = Path()
    private val matrix = Matrix()
    private val band = Region()
    private val visible = Region()
    private var chain = ArrayList<SceneNode>()
    private var winner = ArrayList<SceneNode>()

    override fun clipPath(path: Path): Boolean = shape.op(path, Path.Op.INTERSECT) && !shape.isEmpty

    override fun clipRect(left: Float, top: Float, right: Float, bottom: Float): Boolean {
        rect.rewind()
        if (right > left && bottom > top) rect.addRect(left, top, right, bottom, Path.Direction.CW)
        return clipPath(rect)
    }

    fun resolve(scene: SceneState, view: ExactCanvasView, paint: CanvasPrimitives, bottom: Int): Boolean? {
        band.set(0, 0, view.width, bottom)
        var light: Boolean? = null
        for ((node, request) in scene.icons) {
            chain.clear()
            if (intersects(node, scene, view, paint) && laterThanWinner(scene)) {
                light = request
                val previous = winner
                winner = chain
                chain = previous
            }
        }
        chain.clear()
        winner.clear()
        return light
    }

    // Compare at the first split in canvas order. Children paint over their parent.
    private fun laterThanWinner(scene: SceneState): Boolean {
        var a = chain.lastIndex
        var b = winner.lastIndex
        var order = scene.roots
        while (a >= 0 && b >= 0) {
            val next = chain[a--]
            val prior = winner[b--]
            if (next !== prior) return order.indexOf(next.id) > order.indexOf(prior.id)
            order = next.children
        }
        return b < 0
    }

    private fun intersects(start: SceneNode, scene: SceneState, view: ExactCanvasView, paint: CanvasPrimitives): Boolean {
        val d = paint.density
        var n = start
        while (true) {
            if (n.isCovered || n.isDialogRoot || n.id == view.hiddenReorderRowId() || n.opacity <= 0f) return false
            val sample = view.gestureTransform(n.id)
            val gt = sample?.takeIf { it.hasNonIdentity() }
            if (gt != null && (gt.opacity <= 0f || gt.scale <= 0f)) return false
            val w = n.shownWidth * d
            val h = sample.heightOr(n.shownHeight) * d
            chain.add(n)
            if (n === start) {
                if (w <= 0f || h <= 0f) return false
                shape.set(paint.roundPath(n, w, h))
            } else {
                if (n.isScrollable) {
                    shape.offset(-(n.scrollX * d).roundToInt().toFloat(), -(scene.shownScrollY(n) * d).roundToInt().toFloat())
                    if (!clipRect(0f, 0f, w, h)) return false
                }
                val rounded = n.radiusTL > 0f || n.radiusTR > 0f || n.radiusBL > 0f || n.radiusBR > 0f
                if (n.clipEnabled && (!n.isScrollable || rounded)) paint.clipChildren(this, n, w, h, rounded)
            }
            val col = scene.columnOf(n.id)
            if (col != null && col.colW > 0 && !clipRect(0f, 0f, col.colW * d, maxOf(h, view.height.toFloat()))) return false
            if (gt != null) {
                matrix.setScale(gt.scale, gt.scale, w / 2, h / 2)
                matrix.postRotate(gt.rotateDeg, w / 2, h / 2)
                shape.transform(matrix)
            }
            shape.offset(
                (n.shownX + scene.transforms.dx(n) + (col?.colX ?: 0f) + (gt?.tx ?: 0f)) * d,
                (n.shownY + scene.transforms.dy(n) + (gt?.ty ?: 0f)) * d,
            )
            if (n.parentId == 0) return n.id in scene.roots && visible.setPath(shape, band)
            n = scene.nodeById(n.parentId) ?: return false
        }
    }
}
