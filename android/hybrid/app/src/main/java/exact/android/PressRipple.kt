package exact.android

import android.animation.ValueAnimator
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.os.SystemClock
import android.view.View
import android.view.ViewConfiguration
import android.view.animation.PathInterpolator
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * A press as Material 3 draws it: a bounded ripple in the pressed node's content colour at the
 * pressed state layer's 10% (developer.android.com/develop/ui/compose/touch-input/user-interactions/migrate-indication-ripple,
 * m3.material.io/foundations/interaction/states/state-layers).
 *
 * The wave starts at the touch at 30% of the node's longer side, spreads in 225 ms (fast out,
 * slow in) to cover the node and 10 dp past its corners while its centre moves to the node's
 * middle, and fades in over the first 75 ms. Once the finger lifts and the spread is done it
 * fades out in 150 ms. It is clipped to the node's rounded corners. Inside a scroller it waits
 * the platform's tap timeout, so a touch that becomes a scroll shows none; a tap released
 * sooner shows it at once. When system animators are disabled (reduced motion), the pressed
 * state layer appears at full opacity immediately and clears on release without animating.
 */
internal interface RippleHost {
    val left: Int
    val top: Int
    fun layout(l: Int, t: Int, r: Int, b: Int)
    fun setTransform(pivotX: Float, pivotY: Float, rotation: Float, scale: Float)
    /** Draw a frame. [queued] runs once it is queued for the display, unless the frame is lost. */
    fun invalidate(queued: Runnable)
    fun postOnAnimation(action: Runnable)
    fun postDelayed(action: Runnable, delayMs: Long)
    fun removeCallbacks(action: Runnable)
}

internal class ViewRippleHost(private val view: View) : RippleHost {
    override val left: Int get() = view.left
    override val top: Int get() = view.top
    override fun layout(l: Int, t: Int, r: Int, b: Int) = view.layout(l, t, r, b)
    override fun setTransform(pivotX: Float, pivotY: Float, rotation: Float, scale: Float) {
        view.pivotX = pivotX
        view.pivotY = pivotY
        view.rotation = rotation
        view.scaleX = scale
        view.scaleY = scale
    }
    override fun invalidate(queued: Runnable) {
        view.invalidate()
        // A window drawn in software runs no commit callbacks.
        if (view.isHardwareAccelerated) {
            view.viewTreeObserver.registerFrameCommitCallback(queued)
        } else {
            view.post(queued)
        }
    }
    override fun postOnAnimation(action: Runnable) = view.postOnAnimation(action)
    override fun postDelayed(action: Runnable, delayMs: Long) { view.postDelayed(action, delayMs) }
    override fun removeCallbacks(action: Runnable) { view.removeCallbacks(action) }
}

internal class PressRipple(
    private val host: RippleHost,
    private val density: Float,
    private val nowMs: () -> Long = { SystemClock.uptimeMillis() },
    private val animatorsEnabled: () -> Boolean = { ValueAnimator.areAnimatorsEnabled() },
    private val tapTimeoutMs: () -> Long = { ViewConfiguration.getTapTimeout().toLong() },
    private val easeCurve: (Float) -> Float = PathInterpolator(0.4f, 0f, 0.2f, 1f)::getInterpolation,
) {
    constructor(view: View, density: Float) : this(ViewRippleHost(view), density)

    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val path = Path()
    private val rect = RectF()
    private val bounds = Rect()
    private val radii = FloatArray(8)
    private var hasRadius = false
    private var touchX = 0f
    private var touchY = 0f
    private var rotation = 0f
    private var scale = 1f
    private var colour = 0
    private var startMs = UNSET_MS
    private var releaseMs = UNSET_MS
    private var heldUntilMs = UNSET_MS
    private var painted = false
    private var pressHits: CanvasHitResult? = null
    private val begin = Runnable { start(recheckScroller = false) }
    private var frame = 0
    private var frameDueMs = UNSET_MS
    private val step = Runnable { step() }
    private var waiting = false

    val isActive: Boolean
        get() = waiting || startMs != UNSET_MS

    /**
     * Press a node at ([x], [y]) whose box is ([left], [top], [width], [height]) with corner radii
     * [corners] (top left, top right, bottom right, bottom left), all in px, in [content].
     * [inScroller] defers the wave by the tap timeout.
     */
    fun press(
        x: Float,
        y: Float,
        left: Float,
        top: Float,
        width: Float,
        height: Float,
        corners: FloatArray,
        content: Int,
        transform: GestureController.TransformState?,
        inScroller: Boolean,
    ) {
        cancel()
        rotation = transform?.rotateDeg ?: 0f
        scale = transform?.scale ?: 1f
        touchX = x
        touchY = y
        rect.set(left, top, left + width, top + height)
        var anyRadius = false
        for (i in 0 until 4) {
            val r = corners[i].coerceAtLeast(0f)
            if (r > 0f) anyRadius = true
            radii[i * 2] = r
            radii[i * 2 + 1] = r
        }
        hasRadius = anyRadius
        colour = content
        if (inScroller) {
            waiting = true
            host.postDelayed(begin, tapTimeoutMs())
        } else {
            start()
        }
    }

    fun pressNode(
        scene: SceneState,
        pressed: SceneNode,
        hits: CanvasHitResult,
        content: Int,
        transform: GestureController.TransformState?,
    ) {
        val corners = floatArrayOf(
            pressed.radiusTL * density,
            pressed.radiusTR * density,
            pressed.radiusBR * density,
            pressed.radiusBL * density,
        )
        press(
            hits.pressableTouchX * density,
            hits.pressableTouchY * density,
            hits.pressableX * density,
            hits.pressableY * density,
            hits.pressableW * density,
            hits.pressableH * density,
            corners,
            content,
            transform,
            inScroller = hits.canScrollAny(scene),
        )
        pressHits = hits
    }

    /** The finger lifted on the node: the wave finishes spreading, then fades. */
    fun release() {
        if (waiting) start(recheckScroller = false)
        if (startMs == UNSET_MS || releaseMs != UNSET_MS) return
        val reduced = !animatorsEnabled()
        if (reduced) {
            if (!painted) {
                // Keep the static pressed layer visible for one drawn frame before clearing on the next frame.
                releaseMs = nowMs()
                return
            }
            cancel()
            return
        }
        releaseMs = nowMs()
        // A wave that has spread draws no frames, and its fade starts at once.
        heldUntilMs = minOf(releaseMs + HOLD_MS, startMs + SPREAD_MS.toLong())
        if (heldUntilMs > releaseMs) {
            host.postDelayed(step, heldUntilMs - releaseMs)
        } else {
            postStep()
        }
    }

    /** The press became a scroll or a gesture, or the node went away: no wave. */
    fun cancel() {
        if (waiting) host.removeCallbacks(begin)
        host.removeCallbacks(step)
        heldUntilMs = UNSET_MS
        waiting = false
        if (startMs != UNSET_MS) redraw()
        startMs = UNSET_MS
        releaseMs = UNSET_MS
        painted = false
        pressHits = null
    }

    fun layout() {
        if (startMs == UNSET_MS) return
        host.layout(bounds.left, bounds.top, bounds.right, bounds.bottom)
    }

    private fun start(recheckScroller: Boolean = true) {
        host.removeCallbacks(begin)
        waiting = false
        if (!recheckScroller) pressHits = null
        painted = false
        startMs = nowMs()
        releaseMs = UNSET_MS
        // Keep the fractional centre when the layer rounds out to whole pixels.
        rect.roundOut(bounds)
        layout()
        host.setTransform(rect.centerX() - bounds.left, rect.centerY() - bounds.top, rotation, scale)
        // Invalidate directly so touch-down joins the current frame's traversal instead of waiting an extra vsync.
        redraw()
    }

    private fun redraw() {
        val asked = ++frame
        frameDueMs = nowMs() + LOST_MS
        host.invalidate { if (asked == frame) frameDueMs = UNSET_MS }
    }

    private fun postStep() {
        host.removeCallbacks(step)
        host.postOnAnimation(step)
    }

    /**
     * Draw the wave's next frame, once its last one is queued for the display. Drawn on every
     * refresh, frames behind a late one stay queued, and the app's answer to the tap waits its turn.
     */
    private fun step() {
        val now = nowMs()
        if (now < heldUntilMs) return
        if (now < frameDueMs) postStep() else redraw()
    }

    /** Draw for a scene target, dropping feedback if it became disabled or otherwise not live. */
    fun drawForTarget(
        canvas: Canvas,
        scene: SceneState,
        nodeId: Int,
        generation: Int,
        rootOverride: Int = 0,
    ): Boolean {
        if (!ExactCanvasView.isRippleTargetLive(scene, nodeId, generation, rootOverride)) {
            cancel()
            return false
        }
        return draw(canvas, scene)
    }

    /** Draw the active ripple frame. Returns `true` while the ripple remains active. */
    fun draw(canvas: Canvas, scene: SceneState? = null): Boolean {
        if (startMs == UNSET_MS || rect.isEmpty) return waiting
        // Re-check scrollability before painting the first frame in case content grew after touch-down.
        if (!painted && releaseMs == UNSET_MS && scene != null && pressHits?.canScrollAny(scene) == true) {
            val remaining = tapTimeoutMs() - (nowMs() - startMs).coerceAtLeast(0L)
            if (remaining > 0L) {
                startMs = UNSET_MS
                waiting = true
                host.postDelayed(begin, remaining)
                return true
            }
            pressHits = null
        }
        val now = nowMs()
        val reducedMotion = !animatorsEnabled()
        val state = rippleFrameState(
            nowMs = now,
            startMs = startMs,
            releaseMs = releaseMs,
            reducedMotion = reducedMotion,
            reducedPainted = painted,
        )
        if (!state.active) {
            startMs = UNSET_MS
            releaseMs = UNSET_MS
            painted = false
            pressHits = null
            return false
        }
        val spread = state.spread
        val w = rect.width()
        val h = rect.height()
        val from = max(w, h) * 0.3f
        val to = hypot(w, h) / 2f + BOUNDED_EXTRA_DP * density
        val radius = from + (to - from) * (if (reducedMotion) 1f else easeCurve(spread))
        val cx = touchX + (rect.centerX() - touchX) * spread
        val cy = touchY + (rect.centerY() - touchY) * spread
        // The state layer's opacity replaces the content colour's own alpha.
        paint.color = (state.alpha shl 24) or (colour and 0x00FFFFFF)
        val save = canvas.save()
        canvas.translate(-host.left.toFloat(), -host.top.toFloat())
        if (hasRadius) {
            path.rewind()
            path.addRoundRect(rect, radii, Path.Direction.CW)
            canvas.clipPath(path)
        } else {
            canvas.clipRect(rect)
        }
        canvas.drawCircle(cx, cy, radius, paint)
        canvas.restoreToCount(save)
        painted = true
        // A layer painted whole stays whole if animations are enabled before the release.
        if (reducedMotion) startMs = minOf(startMs, now - SPREAD_MS.toLong())
        if (state.needsNextFrame && now >= heldUntilMs) postStep()
        return true
    }

    internal data class RippleFrameState(
        val active: Boolean,
        val spread: Float,
        val alpha: Int,
        val needsNextFrame: Boolean,
    )

    internal companion object {
        const val UNSET_MS = Long.MIN_VALUE
        const val FADE_IN_MS = 75f
        const val SPREAD_MS = 225f
        const val FADE_OUT_MS = 150f
        const val BOUNDED_EXTRA_DP = 10f

        /**
         * How long the wave holds still once the finger lifts. A wave drawn on every refresh keeps a
         * late frame queue full, and the app's answer to the tap would wait behind it.
         */
        const val HOLD_MS = 33L

        /** How long the wave waits for a frame before it takes it for lost and draws the next. */
        const val LOST_MS = 100L
        const val PRESSED_OPACITY = 0.1f
        const val INITIAL_OPACITY = 0.5f

        /**
         * Pure frame-state evaluation for [PressRipple], shared with controlled-clock JVM tests.
         * At `elapsed == 0`, opacity starts at [INITIAL_OPACITY] so touch-down paints a visible
         * pressed state layer on its first frame instead of transparent alpha 0. Under
         * [reducedMotion], the layer appears immediately at full spread/opacity without scheduling
         * follow-up animation frames.
         */
        fun rippleFrameState(
            nowMs: Long,
            startMs: Long,
            releaseMs: Long,
            reducedMotion: Boolean,
            reducedPainted: Boolean = false,
        ): RippleFrameState {
            if (startMs == UNSET_MS) return RippleFrameState(false, 0f, 0, false)
            if (reducedMotion) {
                if (releaseMs != UNSET_MS && reducedPainted) {
                    return RippleFrameState(active = false, spread = 1f, alpha = 0, needsNextFrame = false)
                }
                val alpha = (255 * PRESSED_OPACITY).roundToInt().coerceIn(0, 255)
                return RippleFrameState(
                    active = true,
                    spread = 1f,
                    alpha = alpha,
                    needsNextFrame = releaseMs != UNSET_MS,
                )
            }
            val elapsed = (nowMs - startMs).coerceAtLeast(0L).toFloat()
            val spread = (elapsed / SPREAD_MS).coerceIn(0f, 1f)
            var opacity = (INITIAL_OPACITY + (1f - INITIAL_OPACITY) * (elapsed / FADE_IN_MS)).coerceIn(0f, 1f)
            if (releaseMs != UNSET_MS) {
                val fadeFrom = max(releaseMs, startMs + SPREAD_MS.toLong())
                val fade = ((nowMs - fadeFrom) / FADE_OUT_MS).coerceAtLeast(0f)
                if (fade >= 1f) {
                    return RippleFrameState(active = false, spread = 1f, alpha = 0, needsNextFrame = false)
                }
                opacity *= 1f - fade
            }
            val alpha = (255 * PRESSED_OPACITY * opacity).roundToInt().coerceIn(0, 255)
            val needsNext = spread < 1f || opacity < 1f || releaseMs != UNSET_MS
            return RippleFrameState(active = true, spread = spread, alpha = alpha, needsNextFrame = needsNext)
        }
    }
}
