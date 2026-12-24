package exact.android

import android.graphics.Canvas
import android.graphics.Paint

internal const val PROGRESS = true

open class ProgressOwner : ControlOwner() {
    internal val rings = HashSet<SceneNode>()
}

internal fun SceneState.trackRing(node: SceneNode, mounted: Boolean) {
    if (mounted && node.kind == KIND_PROGRESS && !node.isAxValued) rings.add(node) else rings.remove(node)
}

// Recheck the viewport before replaying cached rows, including when animations resume.
internal fun SceneState.prepareRings(width: Float, height: Float, root: Int, enabled: Boolean): Boolean {
    if (!enabled || rings.isEmpty()) return false
    var active = false
    for (node in rings) {
        if (ringVisible(node, width, height, root)) {
            markEnclosingRowDirty(node.id)
            active = true
        }
    }
    return active
}

internal fun Canvas.drawProgress(
    node: SceneNode, w: Float, h: Float, density: Float, paint: Paint, timeMs: Long,
) {
    val ink = node.textColor
    if (node.isAxValued) {
        val radius = minOf(h / 2f, 2f * density)
        val top = h / 2f - radius
        val bottom = h / 2f + radius
        val length = w * (node.axValue.toFloat() / AX_VALUE_MAX)
        val rtl = node.flags and FLAG_LAYOUT_RTL != 0
        val end = if (rtl) w - length else length
        paint.color = (ink and 0xffffff) or (((ink ushr 24) / 5) shl 24)
        if (length < w) drawRoundRect(0f, top, w, bottom, radius, radius, paint)
        paint.color = ink
        if (length > 0f) drawRoundRect(if (rtl) end else 0f, top, if (rtl) w else end, bottom, radius, radius, paint)
    } else {
        val diameter = minOf(w, h, 40f * density)
        val stroke = diameter / 10f
        val r = (diameter - stroke) / 2f
        paint.color = ink
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = stroke
        paint.strokeCap = Paint.Cap.ROUND
        drawArc(w / 2f - r, h / 2f - r, w / 2f + r, h / 2f + r, (timeMs % 1200) * 0.3f - 90f, 280f, false, paint)
        paint.strokeCap = Paint.Cap.BUTT
        paint.style = Paint.Style.FILL
    }
}

// Recording a cached row loses the viewport clip. Only a visible ring needs another frame.
internal fun SceneState.ringVisible(node: SceneNode, width: Float, height: Float, root: Int): Boolean {
    val diameter = minOf(node.shownWidth, node.shownHeight, 40f)
    if (diameter <= 0f) return false
    var l = (node.shownWidth - diameter) / 2f
    var t = (node.shownHeight - diameter) / 2f
    var r = l + diameter
    var b = t + diameter
    var child = node
    repeat(MAX_SCENE_DEPTH) {
        if (child.isCovered || child.opacity <= 0f) return false
        // A modal canvas translates its root back to the origin.
        if (child.id == root) return l < width && r > 0f && t < height && b > 0f
        if (child.isDialogRoot) return false
        val parent = nodeById(child.parentId)
        val dx = child.shownX + transforms.dx(child) + (columnOf(child.id)?.colX ?: 0f) - (parent?.scrollX ?: 0f)
        val dy = child.shownY + transforms.dy(child) - (if (parent == null) 0f else shownScrollY(parent))
        l += dx
        r += dx
        t += dy
        b += dy
        if (parent == null) return root == 0 && l < width && r > 0f && t < height && b > 0f
        if (parent.isScrollable || parent.clipEnabled) {
            l = maxOf(l, if (parent.clipEnabled) parent.clipX else 0f)
            r = minOf(r, if (parent.clipEnabled) parent.clipX + parent.clipW else parent.shownWidth)
            t = maxOf(t, if (parent.clipEnabled) parent.clipY else 0f)
            b = minOf(b, if (parent.clipEnabled) parent.clipY + parent.clipH else parent.shownHeight)
            if (l >= r || t >= b) return false
        }
        child = parent
    }
    return false
}
