package exact.android

import android.widget.OverScroller
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.roundToInt

internal const val SCROLL_SNAP = true

open class ScrollSnapHost : ExactPickerHost() {
    private class Port(
        val axes: Int, val mandatory: Boolean, val top: Float, val right: Float, val bottom: Float, val left: Float,
    )

    private class Area(
        val xAlign: Int, val yAlign: Int, val stop: Boolean, val x: Float, val y: Float, val width: Float, val height: Float,
    )

    private val ports = HashMap<Int, Port>()
    // A node can change its nearest scroller without changing its id.
    private val owners = HashMap<Int, Int>()
    private val groups = HashMap<Int, MutableMap<Int, Area>>()
    private var dragOwner: Any? = null
    private var dragAcross = false
    private var settling = false
    private var dragFrom = Float.NaN
    private var pixel = 0f

    internal fun clearSnap() {
        ports.clear()
        owners.clear()
        groups.clear()
    }

    internal fun removeSnap(id: Int) {
        ports.remove(id)
        val owner = owners.remove(id) ?: return
        val group = groups.getValue(owner)
        group.remove(id)
        if (group.isEmpty()) groups.remove(owner)
    }

    internal fun readSnap(id: Int, geometry: Int, buf: ByteBuffer) {
        removeSnap(id)
        if (geometry and 32 != 0) {
            val axes = buf.get().toInt()
            val mandatory = buf.get().toInt()
            check(axes in 1..3 && mandatory in 0..1)
            val port = Port(axes, mandatory != 0, buf.float, buf.float, buf.float, buf.float)
            check(port.top.isFinite() && port.right.isFinite() && port.bottom.isFinite() && port.left.isFinite())
            ports[id] = port
        }
        if (geometry and 64 != 0) {
            val owner = buf.int
            val x = buf.get().toInt()
            val y = buf.get().toInt()
            val stop = buf.get().toInt()
            check(owner != 0 && x in 0..3 && y in 0..3 && x + y > 0 && stop in 0..1)
            val area = Area(x, y, stop != 0, buf.float, buf.float, buf.float, buf.float)
            check(area.x.isFinite() && area.y.isFinite() && area.width.isFinite() && area.height.isFinite())
            check(area.width >= 0f && area.height >= 0f)
            owners[id] = owner
            groups.getOrPut(owner) { HashMap() }[id] = area
        }
    }

    // A write can move away and back between touch-down and axis lock.
    internal fun cancelSnapSettle(node: SceneNode? = null, x: Boolean = true, y: Boolean = true) {
        if (node != null && node.inputToken !== dragOwner) return
        val written = if (dragAcross) x else y
        if (written) settling = false
    }

    internal fun beginSnap(node: SceneNode, across: Boolean, scroller: OverScroller, density: Float) {
        val owner = node.inputIdentity()
        val offset = if (across) node.scrollX else node.scrollY
        dragFrom = offset
        if (settling && owner === dragOwner && across == dragAcross) {
            val at = if (across) scroller.currX else scroller.currY
            val end = if (across) scroller.finalX else scroller.finalY
            if (at != end && at == (offset * density).roundToInt()) dragFrom = end / density
        }
        settling = false
        dragOwner = owner
        dragAcross = across
        pixel = 1f / density
    }

    internal fun snapTarget(node: SceneNode, across: Boolean, projected: Float): Float {
        val port = ports[node.id] ?: return projected
        val group = groups[node.id] ?: return projected
        val axis = if (across) 1 else 2
        if (port.axes and axis == 0) return projected
        val leading = if (across) port.left else port.top
        val length = if (across) node.shownWidth - leading - port.right else node.shownHeight - leading - port.bottom
        if (length <= 0f) return projected
        val maximum = if (across) node.maxScrollX else node.maxScrollY
        val sameDrag = dragOwner != null && dragOwner === node.inputToken && across == dragAcross
        var first = projected
        var nearest = projected
        var nearestAlways = false
        var distance = Float.POSITIVE_INFINITY
        for (area in group.values) {
            val align = if (across) area.xAlign else area.yAlign
            if (align == 0) continue
            val start = (if (across) area.x else area.y) - leading
            val excess = (if (across) area.width else area.height) - length
            val target = when {
                // An oversized card can fill the visible interval at more than one offset.
                excess > 0f -> projected.coerceIn(start, start + excess)
                align == 1 -> start
                align == 2 -> start + excess
                else -> start + excess / 2
            }.coerceIn(0f, maximum)
            if (area.stop && sameDrag) {
                // Enter an oversized card at its near edge. Allow one pixel for rounding at the starting stop.
                val stop = if (excess <= 0f) target else {
                    (if (projected > dragFrom) start else start + excess).coerceIn(0f, maximum)
                }
                if (projected > dragFrom) {
                    if (stop > dragFrom + pixel && stop < first) first = stop
                } else if (stop < dragFrom - pixel && stop > first) {
                    first = stop
                }
            }
            val delta = abs(target - projected)
            if (delta < distance || (delta == distance && target < nearest)) {
                nearest = target
                nearestAlways = area.stop
                distance = delta
            } else if (target == nearest && area.stop) {
                nearestAlways = true
            }
        }
        // Count an always stop once, even when the native fling lands on it exactly.
        val snap = port.mandatory || distance <= length / 3
        settling = first != projected || snap && nearestAlways
        if (first != projected) return first
        return if (snap) nearest else projected
    }
}
