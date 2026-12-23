package exact.android

import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Matrix
import android.graphics.RenderEffect
import android.graphics.RenderNode
import android.graphics.Shader
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.view.View
import java.nio.ByteBuffer
import kotlin.math.ceil

internal const val EXACT_BACKDROP_BLUR_ENABLED: Boolean = true

private const val BACKDROP_TAIL_MAGIC = 0x45584242

// Bands of growing radius, each masked to its own stripe, approximate a blur that is strongest at
// the top of the box and clear at its bottom. Band k reaches full strength above 1 - (k + 1) / BANDS
// of the height and fades out by 1 - k / BANDS.
private const val BANDS = 4

/**
 * `backgroundMaterial="progressive-blur"`: the scene drawn before a box, blurred under the box.
 * RenderEffect needs API 31; below it the box draws only its own paint.
 */
internal class ExactBackdropBlur {
    private class Entry(val radiusDp: Float) {
        var backdrop = RenderNode("backdrop")
        val bands = Array(BANDS) { RenderNode("backdrop-band") }
        var w = 0
        var h = 0
        var density = 0f
        var recorded = false
    }

    private var entries = HashMap<Int, Entry>(4)

    // A box and its ancestors draw directly: a cached ancestor would keep the pass that stops
    // before the box.
    private val blocked = HashSet<Int>()

    // The boxes no pass has come to yet. Each pass stops at the first of them in paint order, so a
    // backdrop holds every blur beneath its box and nothing above.
    private val pending = HashSet<Int>()
    private var spare = RenderNode("backdrop")
    private var reached = 0
    private val place = Matrix()
    private var boxW = 0
    private var boxH = 0
    var recording = false
        private set

    /** Whether the pass being recorded has come to its box, so all that follows stays out. */
    val stopped: Boolean get() = reached != 0

    fun clear() {
        entries.clear()
        blocked.clear()
    }

    /** Replace the boxes with the list a delta carries. A whole delta without the tail has none. */
    fun applyTail(buf: ByteBuffer, whole: Boolean): Boolean {
        if (buf.remaining() < 4 || buf.getInt(buf.position()) != BACKDROP_TAIL_MAGIC) {
            if (!whole || entries.isEmpty()) return false
            clear()
            return true
        }
        buf.int
        check(buf.remaining() >= 4) { "truncated EXBB backdrop tail" }
        val count = buf.int
        check(count >= 0 && count <= buf.remaining() / 8) {
            "truncated EXBB entries: count=$count remaining=${buf.remaining()}"
        }
        val next = HashMap<Int, Entry>(count)
        repeat(count) {
            val id = buf.int
            val radius = buf.float
            check(radius.isFinite() && radius >= 0f) { "invalid EXBB radius $radius for node $id" }
            next[id] = entries[id]?.takeIf { it.radiusDp == radius } ?: Entry(radius)
        }
        entries = next
        return true
    }

    fun blocksCache(id: Int): Boolean = blocked.contains(id)

    /** The boxes one canvas draws: those in the dialog whose root is [surface], or on the page for 0. */
    fun boxes(scene: SceneState, surface: Int): List<SceneNode> = entries.keys.mapNotNull { id ->
        scene.nodes[id]?.takeIf { LiveRegionTracker.belongsToSurface(scene, it, surface) }
    }

    /**
     * Record the blur of each of the canvas's [boxes]. A predictive back preview (not [live]) moves
     * its pages, so a box keeps the blur it last showed. HWUI drops the recording of a covered page,
     * whose boxes record once more when the preview uncovers it. [surfaceColor] is the host's own.
     */
    fun prepare(
        scene: SceneState, surface: Int, view: View, density: Float, live: Boolean, surfaceColor: Int,
        drawBehind: (Canvas) -> Unit,
    ) {
        blocked.clear()
        for (entry in entries.values) entry.recorded = !live && entry.bands[0].hasDisplayList()
        if (Build.VERSION.SDK_INT < 31 || view.width < 1 || view.height < 1) return
        // The page may leave its ground to the window. A blur of ink alone would leave the sharp
        // ink visible through it.
        val ground = ground(view) ?: surfaceColor
        record(scene, surface, view.width, view.height, density) { behind ->
            behind.drawColor(ground)
            drawBehind(behind)
        }
    }

    /** Record what [drawBehind] draws before each box, and its blurred bands over the box's rect. */
    fun record(
        scene: SceneState, surface: Int, viewW: Int, viewH: Int, density: Float,
        drawBehind: (Canvas) -> Unit,
    ) {
        await(scene, surface)
        while (pending.isNotEmpty()) {
            val entry = entries[pass(viewW, viewH, drawBehind)] ?: break
            if (boxW > 0 && boxH > 0 && place.invert(place)) recordBands(entry, density)
        }
        pending.clear()
    }

    /** The window's colour, or that of a sheet's card. A shown activity has dropped its window's. */
    private fun ground(view: View): Int? = generateSequence(view) { it.parent as? View }
        .mapNotNull { shown ->
            when (val ground = shown.background) {
                is ColorDrawable -> ground.color
                is GradientDrawable -> ground.color?.defaultColor
                else -> null
            }
        }
        .firstOrNull { Color.alpha(it) == 255 }

    private fun await(scene: SceneState, surface: Int) {
        for (box in boxes(scene, surface)) {
            if (entries[box.id]?.recorded != true) pending.add(box.id)
            var node: SceneNode? = box
            while (node != null && blocked.add(node.id)) node = scene.nodes[node.parentId]
        }
    }

    /** Record in [spare] what [drawBehind] draws before the next box. Its id, or 0 when none is drawn. */
    private fun pass(viewW: Int, viewH: Int, drawBehind: (Canvas) -> Unit): Int {
        spare.setPosition(0, 0, viewW, viewH)
        val canvas = spare.beginRecording(viewW, viewH)
        recording = true
        try {
            drawBehind(canvas)
            return reached
        } finally {
            recording = false
            reached = 0
            spare.endRecording()
        }
    }

    /**
     * Whether [id] holds the box this pass stops at. The blur is drawn inside that group, which
     * fades it, so the recording leaves the group unfaded.
     */
    fun holds(scene: SceneState, id: Int): Boolean = recording && pending.any { box ->
        generateSequence(scene.nodes[box]) { scene.nodes[it.parentId] }.any { it.id == id }
    }

    /** Whether [id] is the box this pass stops at. [canvas] is in the box's own coordinates. */
    @Suppress("DEPRECATION")
    fun reaches(canvas: Canvas, id: Int, wPx: Float, hPx: Float): Boolean {
        if (!recording || !pending.remove(id)) return false
        reached = id
        canvas.getMatrix(place)
        boxW = ceil(wPx).toInt()
        boxH = ceil(hPx).toInt()
        return true
    }

    private fun recordBands(entry: Entry, density: Float) {
        entry.backdrop = spare.also { spare = entry.backdrop }
        val resized = entry.w != boxW || entry.h != boxH || entry.density != density
        for ((k, band) in entry.bands.withIndex()) {
            band.setPosition(0, 0, boxW, boxH)
            if (resized) band.setRenderEffect(bandEffect(k, entry.radiusDp * density, boxH))
            val canvas = band.beginRecording(boxW, boxH)
            canvas.concat(place)
            canvas.drawRenderNode(entry.backdrop)
            band.endRecording()
        }
        entry.w = boxW
        entry.h = boxH
        entry.density = density
        entry.recorded = true
    }

    /** Whether this frame draws a blur under [id], even when the box itself paints nothing. */
    fun drawn(id: Int): Boolean = id in pending || entries[id]?.recorded == true

    /** Draw the box's blurred backdrop at its origin, under its own paint. */
    fun draw(canvas: Canvas, id: Int) {
        val entry = entries[id] ?: return
        if (!canvas.isHardwareAccelerated) return
        for (band in entry.bands) canvas.drawRenderNode(band)
    }

    private fun bandEffect(k: Int, radiusPx: Float, h: Int): RenderEffect {
        val r = platformRadius(radiusPx * (k + 1) / BANDS)
        val blur = RenderEffect.createBlurEffect(r, r, Shader.TileMode.CLAMP)
        return RenderEffect.createBlendModeEffect(blur, RenderEffect.createShaderEffect(mask(k, h)), BlendMode.DST_IN)
    }

    /** How much of band [k] shows in each row: all of it at the first, none at the last. */
    fun mask(k: Int, h: Int): LinearGradient {
        fun y(part: Int) = 0.5f + (h - 1) * (1f - part.toFloat() / BANDS)
        return LinearGradient(0f, y(k + 1), 0f, y(k), Color.BLACK, Color.TRANSPARENT, Shader.TileMode.CLAMP)
    }

    /**
     * The authored radius is a standard deviation, as in CSS `blur()`. RenderEffect derives one from
     * its own radius as 0.57735 * r + 0.5.
     */
    fun platformRadius(deviation: Float): Float = ((deviation - 0.5f) / 0.57735f).coerceAtLeast(0.5f)
}
