package exact.android

import android.content.pm.ApplicationInfo
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.view.ContextThemeWrapper
import android.view.MotionEvent
import android.view.View
import com.google.android.material.materialswitch.MaterialSwitch
import kotlin.math.abs
import com.google.android.material.R as Material

/**
 * Draws a platform switch in place of the track and thumb at the end of a switch row, in their
 * colours. The scene says whether it is on. The row keeps its label, touches, focus and
 * accessibility node.
 */
internal class NativeSwitches(private val canvas: ExactCanvasView, private val scene: SceneState) {
    // By the track's id.
    private val switches = mutableMapOf<Int, Switch>()
    private val density = canvas.resources.displayMetrics.density
    private val frames = ControlFrame(scene, density)
    private val themed by lazy {
        ContextThemeWrapper(canvas.context, Material.style.Theme_Material3Expressive_DayNight_NoActionBar)
    }

    /** A switch has one size, which says whether a track has room for one. */
    private val model by lazy { Switch(0, 0, 0, 0) }
    private var syncing = false

    fun sync(shown: Set<Int>) {
        syncing = true
        for ((id, switch) in switches.toMap()) {
            val row = scene.nodes[switch.row]
            // An inert page can stay in sight, and a back gesture shows a covered one.
            val track = row?.takeIf { it.id in shown || it.inert || isPageCovered(it) }?.let(::track)
            if (track?.id == id && switch.shows(row, track)) {
                switch.bind(row, track)
            } else {
                switches.remove(id)
                scene.markEnclosingRowDirty(id)
                canvas.removeViewInLayout(switch)
            }
        }
        for (id in shown) {
            val row = scene.nodes[id] ?: continue
            val track = track(row) ?: continue
            if (track.id in switches) continue
            val switch = Switch(row.id, track.id, row.generation, track.generation)
            switches[track.id] = switch
            scene.markEnclosingRowDirty(track.id)
            canvas.hold(switch)
            switch.bind(row, track)
            // Only a later change of the state slides.
            switch.jumpDrawablesToCurrentState()
        }
        syncing = false
    }

    private fun isPageCovered(node: SceneNode) = generateSequence(node) { scene.nodes[it.parentId] }.any { it.isCovered }

    /** Draw the switch that replaces this node, or return false. */
    fun draw(canvas: Canvas, node: SceneNode, x: Float, y: Float): Boolean {
        val switch = switches[node.id] ?: return false
        val save = canvas.save()
        canvas.translate(
            x + (node.shownWidth * density - switch.width) / 2,
            y + (node.shownHeight * density - switch.height) / 2,
        )
        switch.draw(canvas)
        canvas.restoreToCount(save)
        return true
    }

    /**
     * The last part of a switch row, or of the one box that holds the row's content, if it is a drawn
     * switch that a platform one can show: a round track that holds nothing but a round thumb, hidden
     * from the screen reader because the row speaks for it.
     */
    private fun track(row: SceneNode): SceneNode? {
        if (row.role != ROLE_SWITCH || !row.isPressable || row.isScrollable) return null
        return trackIn(row, row) ?: box(row.children.singleOrNull())?.let { trackIn(it, row) }
    }

    private fun trackIn(line: SceneNode, row: SceneNode): SceneNode? {
        val track = round(line.readingChildren.lastOrNull()) ?: return null
        val thumb = round(track.children.singleOrNull(), slides = true) ?: return null
        val side = abs(offset(track, thumb))
        return track.takeIf {
            it.isAxHidden && thumb.children.isEmpty() && minOf(thumb.width, thumb.height) > 0f && abs(thumb.width - thumb.height) <= 1f &&
                fits(it.width, model.measuredWidth) && fits(it.height, model.measuredHeight) &&
                side >= 1f && side <= (it.width - thumb.width) / 2 &&
                // In the middle of the track, and inside it.
                abs(thumb.y * 2 + thumb.height - it.height) <= 2f && minOf(thumb.y, it.height - thumb.y - thumb.height) > -0.5f &&
                // A transform can follow the size, which says little about the place until it has settled.
                (thumb.shownWidth == thumb.width || frames.shift(thumb) == 0f) &&
                (!isMirrored(row, it, thumb) || supportsMirror)
        }
    }

    private fun box(id: Int?, slides: Boolean = false) = id?.let { scene.nodes[it] }?.takeIf {
        it.kind == KIND_BOX && !it.isPressable && !it.isScrollable && !it.isCovered && frames.plain(it, slides) &&
            it.motion?.timing == null
    }

    /** A box with round ends and one colour. */
    private fun round(id: Int?, slides: Boolean = false) = box(id, slides)?.takeIf {
        it.bgColor ushr 24 != 0 && !(EXACT_GRADIENTS_ENABLED && scene.gradients.isPainted(it.id)) &&
            !(BOX_SHADOWS && scene.castsShadow(it)) &&
            maxOf(it.borderLeft, it.borderTop, it.borderRight, it.borderBottom) == 0f &&
            minOf(it.radiusTL, it.radiusTR, it.radiusBR, it.radiusBL) >= it.height / 2 - 0.5f
    }

    /** Whether the switch takes the track's place. A common track is 51 by 31, and the switch 52 by 32 in whole pixels. */
    private fun fits(size: Float, needed: Int) = size + 1.5f >= needed / density && size <= needed * 1.5f / density

    /** How far the thumb is to the right of the track's centre. */
    private fun offset(track: SceneNode, thumb: SceneNode) = thumb.x + frames.shift(thumb) + (thumb.width - track.width) / 2

    /** The scene marks a direction only on text. The drawn thumb shows on which side "on" is. */
    private fun isMirrored(row: SceneNode, track: SceneNode, thumb: SceneNode) =
        (offset(track, thumb) > 0f) != row.isAxChecked

    /** Android ignores the direction in an app that does not declare this. */
    private val supportsMirror get() = canvas.context.applicationInfo.flags and ApplicationInfo.FLAG_SUPPORTS_RTL != 0

    private inner class Switch(val row: Int, private val track: Int, private vararg val generations: Int) :
        MaterialSwitch(themed), SceneView {
        init {
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
            isFocusable = false
            isClickable = false
            showText = false
            background = null
            minHeight = 0
            minimumHeight = 0
            setPadding(0, 0, 0, 0)
            for (set in listOf(::setTrackDecorationTintList, ::setTrackTintList, ::setThumbTintList)) set(ColorStateList.valueOf(0))
            measure(MeasureSpec.UNSPECIFIED, MeasureSpec.UNSPECIFIED)
        }

        /** The thumb slides only in a view that has its place in a window. */
        override fun onAttachedToWindow() {
            super.onAttachedToWindow()
            layout(0, 0, measuredWidth, measuredHeight)
        }

        /**
         * The thumb takes its new size at once and then slides. Android runs the change of size on the
         * render thread, and only for a view in a recording of its own.
         */
        override fun drawableStateChanged() {
            super.drawableStateChanged()
            thumbDrawable?.jumpToCurrentState()
        }

        override fun dispatchTouchEvent(event: MotionEvent) = false
        override fun dispatchHoverEvent(event: MotionEvent) = false

        /** The canvas has recorded each frame of the thumb's move with the row. */
        override fun repaint() {
            scene.markEnclosingRowDirty(track)
            if (!syncing) canvas.invalidate()
        }

        /** The scene can use an id again for another node. */
        fun shows(row: SceneNode, track: SceneNode) = generations.contentEquals(intArrayOf(row.generation, track.generation))

        fun bind(row: SceneNode, track: SceneNode) {
            val thumb = scene.nodes.getValue(track.children.single())
            layoutDirection = if (isMirrored(row, track, thumb)) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
            if (trackTintList?.defaultColor != track.bgColor) trackTintList = ColorStateList.valueOf(track.bgColor)
            if (thumbTintList?.defaultColor != thumb.bgColor) thumbTintList = ColorStateList.valueOf(thumb.bgColor)
            isEnabled = !row.isDisabled
            if (isChecked != row.isAxChecked) isChecked = row.isAxChecked
        }
    }
}
