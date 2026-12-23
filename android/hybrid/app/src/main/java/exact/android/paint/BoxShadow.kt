package exact.android

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.roundToInt

internal const val BOX_SHADOWS = true

open class ShadowHost : StatusHost() {
    private data class Shadow(val dx: Float, val dy: Float, val blur: Float, val spread: Float, val color: Int)
    private val shadows = HashMap<SceneNode, Shadow>()
    private val branches = HashSet<SceneNode>()
    internal var shadowOutset = 0f
    private var changed = false
    private var brush: Paint? = null

    internal fun castsShadow(node: SceneNode) = node in shadows
    internal fun shadowBranch(node: SceneNode) = node in branches

    internal fun removeShadow(node: SceneNode) {
        if (shadows.remove(node) != null) changed = true
    }

    internal fun SceneState.readShadow(node: SceneNode, buf: ByteBuffer) {
        val next = if (buf.get(buf.position()) == 0x80.toByte()) {
            buf.get()
            Shadow(buf.float, buf.float, buf.float, buf.float, buf.int)
        } else null
        if (next == shadows[node]) return
        if (next == null) shadows.remove(node) else shadows[node] = next
        changed = true
        markEnclosingRowDirty(node.id)
    }

    // A bounded RenderNode or alpha layer would cut off ink outside the face.
    internal fun SceneState.indexShadows(moved: Boolean) {
        if (!changed && !moved) return
        changed = false
        branches.clear()
        shadowOutset = 0f
        for ((box, s) in shadows) {
            // Keep scroll culling conservative even for a shadow offset past its caster.
            val offset = maxOf(abs(s.dx), abs(s.dy))
            shadowOutset = maxOf(shadowOutset, offset + s.spread.coerceAtLeast(0f) + 2 * s.blur)

            var n = box
            while (branches.add(n)) {
                n = nodeById(n.parentId) ?: break
                if (n.isScrollable) break
            }
        }
    }

    // TextureView and native overlays apply both alpha samples outside the canvas, so they pass [overlay].
    internal fun drawShadow(
        canvas: Canvas, p: CanvasPrimitives, n: SceneNode, w: Float, h: Float, overlay: GestureController?,
    ) {
        val s = shadows[n] ?: return
        val opacity = if (overlay == null) 1f else n.opacity * (overlay.transformFor(n.id)?.opacity ?: 1f)
        val spread = s.spread * p.density
        if (w <= 0 || h <= 0 || w + 2 * spread <= 0 || h + 2 * spread <= 0) return
        val alpha = ((s.color ushr 24) * opacity).roundToInt()
        if (alpha == 0) return
        val color = (alpha shl 24) or (s.color and 0xffffff)
        val save = canvas.save()
        val path = p.roundPath(n, w, h)
        canvas.clipOutPath(path)
        if (spread != 0f) {
            val radii = p.outerRadii(n)
            insetRadii(radii, w, h, 0f, 0f, 0f, 0f)
            for (i in radii.indices) {
                // CSS Backgrounds 3 §6.1.1 tapers spread at small corners after fitting.
                val r = radii[i]
                val t = if (r < spread) 1f - r / spread else 0f
                radii[i] = (r + spread * (1f - t * t * t)).coerceAtLeast(0f)
            }
            path.rewind()
            path.addRoundRect(-spread, -spread, w + spread, h + spread, radii, Path.Direction.CW)
        }
        val paint = brush ?: Paint(Paint.ANTI_ALIAS_FLAG).also { brush = it }
        val x = s.dx * p.density
        val y = s.dy * p.density
        if (s.blur > 0f) {
            // Match CSS sigma (half the blur length) to Android's radius / sqrt(3) + 0.5.
            paint.color = Color.TRANSPARENT
            paint.setShadowLayer(((s.blur * p.density - 1f) * 0.8660254f).coerceAtLeast(0.01f), x, y, color)
        } else {
            paint.clearShadowLayer()
            paint.color = color
            path.offset(x, y)
        }
        canvas.drawPath(path, paint)
        canvas.restoreToCount(save)
    }
}
