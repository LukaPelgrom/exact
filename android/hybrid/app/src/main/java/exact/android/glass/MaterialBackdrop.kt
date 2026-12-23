package exact.android

import android.app.UiModeManager
import android.graphics.Canvas
import android.graphics.Path
import android.graphics.RenderEffect
import android.graphics.RenderNode
import android.graphics.Shader
import android.os.Build
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityManager
import java.lang.reflect.Method
import java.nio.ByteBuffer
import java.util.function.Consumer
import kotlin.math.ceil

internal const val MATERIAL_BACKDROPS = true

open class BackdropNode : ChildOrder() {
    internal var backdrop: MaterialBackdrop? = null
    // A replacement paint keeps the last presented coverage until the canvas draws it.
    internal var blurring = false
    internal var paintStamp = 0L
    internal var inAlphaLayer = false

    internal fun resetBackdrop(stamp: Long) {
        if (stamp == 0L || backdrop == null) blurring = false
        backdrop = null
        paintStamp = stamp
    }
}

internal val SceneNode.paintedBackground: Int
    get() = if (blurring) bgColor else backdrop?.solid ?: bgColor

// saveLayerAlpha starts transparent. Its children cannot sample the destination behind the group.
internal fun SceneNode.updateBackdropLayer(scene: SceneState, gestureOpacity: Float) {
    if (backdrop == null && children.isEmpty()) return
    val isolated = opacity < 0.999f || gestureOpacity < 0.999f ||
        (!isDialogRoot && parentId != 0 && scene.nodeById(parentId)?.inAlphaLayer == true)
    if (isolated != inAlphaLayer) {
        inAlphaLayer = isolated
        renderDirty = true
    }
}

/** Only a new paint record can supply a backdrop. Omitting it clears the previous effect. */
internal fun SceneState.readBackdrops(buf: ByteBuffer) {
    if (buf.remaining() < 4 || buf.getInt(buf.position()) != 0x52554c42) return // BLUR
    buf.int
    check(buf.remaining() >= 4)
    val count = buf.int
    check(count in 1..buf.remaining() / 12)
    repeat(count) {
        val node = checkNotNull(nodes[buf.int])
        val radius = buf.float
        check(node.paintStamp == applyStamp && node.backdrop == null)
        check((node.bgColor ushr 24) in 1..254 && radius.isFinite() && radius > 0f)
        val solid = buf.int
        check(solid ushr 24 == 255)
        node.backdrop = MaterialBackdrop(radius, solid)
        if (node.blurring) return@repeat
        axTopologyChanged = true
        if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) nativeViewLayoutSeq++
        markEnclosingRowDirty(node.id)
    }
}

internal open class BackdropCanvas {
    private var effect: Method? = null
    private var coverageChanged = false

    fun takeCoverageChange() = coverageChanged.also { coverageChanged = false }

    fun observeMaterialBackdrop(view: View, scene: SceneState) {
        if (Build.VERSION.SDK_INT < 37 || Build.VERSION.SDK_INT_FULL < 3_700_002) return
        // The host also compiles against API 36. Resolve the public 37.2 API only on a capable device.
        val setter = try {
            RenderNode::class.java.getMethod("setBackdropRenderEffect", RenderEffect::class.java)
        } catch (_: NoSuchMethodException) {
            return
        } catch (_: SecurityException) {
            return
        }
        val context = view.context
        val wm = context.getSystemService(WindowManager::class.java) ?: return
        val ui = context.getSystemService(UiModeManager::class.java) ?: return
        val ax = context.getSystemService(AccessibilityManager::class.java) ?: return
        var attached = false
        fun update() {
            val enabled = attached && view.isHardwareAccelerated && wm.isCrossWindowBlurEnabled &&
                ui.contrast <= 0f && !ax.isHighContrastTextEnabled
            if (enabled == (effect != null)) return
            effect = setter.takeIf { enabled }
            for (node in scene.nodes.values) {
                if (node.backdrop != null) scene.markEnclosingRowDirty(node.id)
            }
            view.invalidate()
        }
        val window = Consumer<Boolean> { update() }
        val contrast = UiModeManager.ContrastChangeListener { update() }
        val text = AccessibilityManager.HighContrastTextStateChangeListener { update() }
        view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {
                attached = true
                wm.addCrossWindowBlurEnabledListener(context.mainExecutor, window)
                ui.addContrastChangeListener(context.mainExecutor, contrast)
                ax.addHighContrastTextStateChangeListener(context.mainExecutor, text)
                update()
            }

            override fun onViewDetachedFromWindow(v: View) {
                attached = false
                wm.removeCrossWindowBlurEnabledListener(window)
                ui.removeContrastChangeListener(contrast)
                ax.removeHighContrastTextStateChangeListener(text)
                update()
            }
        })
    }

    fun drawBackdrop(canvas: Canvas, node: SceneNode, density: Float, width: Float, height: Float, path: Path?): Boolean {
        val setter = effect
        val blurred = setter != null && !node.inAlphaLayer && canvas.isHardwareAccelerated &&
            checkNotNull(node.backdrop).draw(canvas, setter, node.bgColor, density, width, height, path)
        if (node.blurring != blurred) {
            node.blurring = blurred
            coverageChanged = true
        }
        return blurred
    }
}

internal class MaterialBackdrop(private val radius: Float, val solid: Int) {
    private var layer: RenderNode? = null

    fun draw(canvas: Canvas, effect: Method, tint: Int, density: Float, width: Float, height: Float, path: Path?): Boolean {
        val node = layer ?: RenderNode("glass").also {
            val px = density * radius
            val blur = RenderEffect.createBlurEffect(px, px, Shader.TileMode.CLAMP)
            try {
                if (effect.invoke(it, blur) != true) return false
            } catch (_: ReflectiveOperationException) {
                return false
            }
            layer = it
        }
        // Record only the tint. HWUI samples the current destination on every replay.
        if (node.setPosition(0, 0, ceil(width).toInt(), ceil(height).toInt()) || !node.hasDisplayList()) {
            val target = node.beginRecording()
            try {
                target.drawColor(tint)
            } finally {
                node.endRecording()
            }
        }
        val saved = canvas.save()
        if (path == null) canvas.clipRect(0f, 0f, width, height) else canvas.clipPath(path)
        canvas.drawRenderNode(node)
        canvas.restoreToCount(saved)
        return true
    }
}
