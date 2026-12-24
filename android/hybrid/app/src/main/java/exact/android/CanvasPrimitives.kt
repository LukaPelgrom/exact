package exact.android

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.text.Layout
import android.text.StaticLayout
import android.text.TextUtils
import kotlin.math.ceil
import kotlin.math.roundToInt

internal inline fun Canvas.drawLabel(
    node: SceneNode,
    density: Float,
    wPx: Float,
    hPx: Float,
    drawGlyphs: () -> Boolean,
    drawText: (Float) -> Unit,
) {
    var saved = -1
    if (node.animatingLayout || (node.singleLine && !node.ellipsize)) {
        saved = save()
        clipRect(0f, 0f, wPx, hPx)
    }
    // Glyph positions already include the insets. The fallback wraps at the
    // committed content width even while the visible bounds animate.
    if (!drawGlyphs()) {
        var width = node.width
        val edges = node.fieldHints
        if (edges != null) {
            if (saved < 0) saved = save()
            translate(edges.left * density, edges.top * density)
            width = node.width - edges.left - edges.right
        }
        drawText(width.coerceAtLeast(0f) * density)
    }
    if (saved >= 0) restoreToCount(saved)
}

/**
 * Reusable HWUI drawing primitives and scratch buffers owned per [ExactCanvasView] instance:
 * fills, borders, video cutout shapes, rounded hardware `BitmapShader` images, and single-line /
 * `StaticLayout` Tier-1 text.
 */
internal class CanvasPrimitives(
    val density: Float,
    val measurer: TextMeasurer,
    private val vectors: ExactVectorRenderer,
    val themeState: ExactThemeState,
) : BackdropCanvas() {
    val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private var clearVideoPaint: Paint? = null
    private val rectFillPaint = Paint().apply { style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val shaderPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var clearPaint: Paint? = null
    private var lastTintColor: Int = 0
    private var lastTintFilter: PorterDuffColorFilter? = null
    private val shaderMatrix = Matrix()
    private val tmpSrcRect = Rect()
    private val tmpDstRect = RectF()
    private val tmpPath = BoxPath()
    private val tmpRadii = FloatArray(8)

    private fun captionInk(node: SceneNode, part: SceneNode, fallback: Int) = when {
        part.hasTextColor -> part.textColor
        node.hasTextColor -> node.textColor
        else -> fallback
    }

    private fun hasBorder(node: SceneNode): Boolean =
        node.borderLeft > 0f || node.borderTop > 0f || node.borderRight > 0f || node.borderBottom > 0f

    fun isInvisibleLeaf(node: SceneNode, scene: SceneState): Boolean =
        node.kind == KIND_BOX &&
            node.children.isEmpty() &&
            node.bgColor == 0 &&
            (!BOX_SHADOWS || !scene.castsShadow(node)) &&
            (!EXACT_GRADIENTS_ENABLED || !scene.gradients.hasGradient(node.id)) &&
            !(EXACT_BACKDROP_BLUR_ENABLED && scene.backdrops.drawn(node.id)) &&
            !hasBorder(node)

    /**
     * The colour a press ripples in: the pressed node's content colour, the colour of the first
     * visible text or symbol inside it, as Material's ripple takes `LocalContentColor`. A child
     * with its own background is another surface and is not searched. Where the node holds no
     * text or symbol, the scheme's ink.
     */
    fun contentColour(scene: SceneState, node: SceneNode, fallbackInk: Int, depth: Int = 0): Int {
        if (depth == 0 && node.kind == KIND_BUTTON && node.width > 0f && node.height > 0f) {
            val caption = scene.buttonCaption(node)
            val part = caption.face ?: caption.symbol
            if (part != null) {
                val ink = captionInk(node, part, fallbackInk)
                if ((ink ushr 24) != 0) return ink
            }
        }
        if (node.kind == KIND_TEXT && node.text.isNotEmpty() && node.width > 0f && node.height > 0f) {
            if (!node.hasTextColor) return fallbackInk
            if ((node.textColor ushr 24) != 0) return node.textColor
        }
        if (node.kind == KIND_IMAGE && node.imageUrl.startsWith("exact-vec:") && node.width > 0f && node.height > 0f) {
            if ((node.textColor ushr 24) != 0) return node.textColor
            if (!node.hasTextColor) return fallbackInk
        }
        if (node.kind == KIND_SVG && node.width > 0f && node.height > 0f) {
            return vectors.currentColorOf(node.id, fallbackInk, themeState.onSurfaceArgb(false), themeState.onSurfaceArgb(true))
        }
        if (depth < MAX_SCENE_DEPTH) {
            for (id in if (PAINT_ORDER) node.readingChildren else node.children) {
                val child = scene.nodes[id] ?: continue
                if (child.isCovered || child.isDialogRoot || child.opacity <= 0f || (child.bgColor ushr 24) != 0 || (EXACT_GRADIENTS_ENABLED && scene.gradients.isPainted(child.id))) continue
                val colour = contentColour(scene, child, fallbackInk, depth + 1)
                if (colour != 0) return colour
            }
        }
        return if (depth == 0) fallbackInk else 0
    }

    fun drawSymbol(
        canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float,
        symbols: ExactSymbolRenderer, fallbackInk: Int,
    ) {
        val tint = if (node.hasTextColor) node.textColor else fallbackInk
        if ((tint ushr 24) != 0) symbols.draw(canvas, node.imageUrl, tint, wPx, hPx)
    }

    fun drawButtonCaption(
        canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float,
        symbols: ExactSymbolRenderer, fallbackInk: Int,
    ) {
        val caption = scene.buttonCaption(node)
        val symbol = caption.symbol
        val face = caption.face ?: symbol ?: return
        fun tint(part: SceneNode): Int {
            val color = captionInk(node, part, fallbackInk)
            val alpha = (color ushr 24) * (if (node.isDisabled) 0.38f else 1f)
            return (alpha.roundToInt() shl 24) or (color and 0xffffff)
        }
        val paint = measurer.drawPaintFor(face, tint(face))
        val hints = node.fieldHints
        val packed = hints?.traits ?: 0
        val placement = packed and 7
        val faceFlags = packed ushr 3
        val textAlign = (packed ushr 10) and 7
        val padTop = if ((faceFlags and 1) != 0) hints!!.top * density else 0f
        val padRight = if ((faceFlags and 2) != 0) hints!!.right * density else 0f
        val padBottom = if ((faceFlags and 4) != 0) hints!!.bottom * density else 0f
        val padLeft = if ((faceFlags and 8) != 0) hints!!.left * density else 0f
        val availW = (wPx - padLeft - padRight).coerceAtLeast(0f)
        val availH = (hPx - padTop - padBottom).coerceAtLeast(0f)
        val size = if (symbol == null) 0f else {
            val points = if (symbol.fontSize > 0f) symbol.fontSize else 18f
            minOf(availW, availH, points * density)
        }
        val gap = if (symbol == null || caption.title.isEmpty()) 0f else {
            val dp = if ((faceFlags and 16) != 0) hints!!.scrollMarginTop else 4f
            dp * density
        }
        val isRtl = (node.flags and FLAG_LAYOUT_RTL) != 0
        fun alignedX(itemW: Float): Float = when (textAlign) {
            1 -> if (isRtl) padLeft + availW - itemW else padLeft
            2 -> if (isRtl) padLeft else padLeft + availW - itemW
            3 -> padLeft
            4 -> padLeft + availW - itemW
            else -> padLeft + (availW - itemW) / 2f
        }
        val save = canvas.save()
        canvas.clipRect(0f, 0f, wPx, hPx)
        if (placement == 3 || placement == 4) {
            val label = TextUtils.ellipsize(caption.title, paint, availW, TextUtils.TruncateAt.END).toString()
            val textWidth = paint.measureText(label)
            val textHeight = if (label.isEmpty()) 0f else paint.descent() - paint.ascent()
            val spacing = if (label.isEmpty() || symbol == null) 0f else gap
            val topY = padTop + (availH - size - spacing - textHeight) / 2f
            if (label.isNotEmpty()) {
                val y = if (placement == 3) topY + size + spacing else topY
                canvas.drawText(label, alignedX(textWidth), y - paint.ascent(), paint)
            }
            if (symbol != null) {
                val y = if (placement == 3) topY else topY + textHeight + spacing
                canvas.translate(alignedX(size), y)
                val symTint = tint(symbol)
                if ((symTint ushr 24) != 0) symbols.draw(canvas, symbol.imageUrl, symTint, size, size)
            }
        } else {
            val logicalLeading = when (placement) {
                1 -> true
                2 -> false
                else -> caption.leading
            }
            val leading = if (isRtl) !logicalLeading else logicalLeading
            val room = (availW - size - gap).coerceAtLeast(0f)
            val label = TextUtils.ellipsize(caption.title, paint, room, TextUtils.TruncateAt.END).toString()
            val textWidth = paint.measureText(label)
            val spacing = if (label.isEmpty()) 0f else gap
            val left = alignedX(textWidth + spacing + size)
            val midY = padTop + availH / 2f
            if (label.isNotEmpty()) {
                val x = if (leading) left + size + spacing else left
                canvas.drawText(label, x, midY - (paint.ascent() + paint.descent()) / 2f, paint)
            }
            if (symbol != null) {
                val x = if (leading) left else left + textWidth + spacing
                canvas.translate(x, midY - size / 2f)
                val symTint = tint(symbol)
                if ((symTint ushr 24) != 0) symbols.draw(canvas, symbol.imageUrl, symTint, size, size)
            }
        }
        canvas.restoreToCount(save)
    }

    /** Draw the box's blurred backdrop under its own paint. True when the recorded pass stops here. */
    fun drawBackdropBlur(canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean): Boolean {
        val blur = scene.backdrops
        if (blur.reaches(canvas, node.id, wPx, hPx)) return true
        if (!blur.drawn(node.id)) return false
        val save = canvas.save()
        if (hasRadius) clipCorners(canvas, node, wPx, hPx)
        blur.draw(canvas, node.id)
        canvas.restoreToCount(save)
        return false
    }

    fun drawBackground(canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
        if (!EXACT_GRADIENTS_ENABLED || (node.bgColor != 0 && !scene.gradients.isOpaque(node.id))) {
            val blurred = MATERIAL_BACKDROPS && node.backdrop != null && drawBackdrop(
                canvas, node, density, wPx, hPx, if (hasRadius) roundPath(node, wPx, hPx) else null,
            )
            if (!blurred) {
                val paint = if (hasRadius) fillPaint else rectFillPaint
                paint.color = if (MATERIAL_BACKDROPS) node.paintedBackground else node.bgColor
                drawFill(canvas, paint, node, wPx, hPx, hasRadius)
            }
        }
        if (EXACT_GRADIENTS_ENABLED) {
            val gradient = scene.gradients.paintFor(node.id, wPx, hPx) ?: return
            drawFill(canvas, gradient, node, wPx, hPx, hasRadius)
            gradient.shader = null
        }
    }

    internal fun canUseBelowPage(scene: SceneState, page: SceneNode, width: Int, hasGesture: Boolean): Boolean =
        page.kind == KIND_BOX && !page.isCovered && !page.isDialogRoot &&
            page.opacity >= 1f && page.bgColor ushr 24 == 255 &&
            page.shownX == 0f && page.shownY == 0f && (page.shownWidth * density).roundToInt() == width &&
            page.radiusTL <= 0f && page.radiusTR <= 0f && page.radiusBL <= 0f && page.radiusBR <= 0f &&
            !page.animatingLayout && scene.columnOf(page.id) == null && !scene.transforms.hasTransform(page.id) &&
            !hasGesture && !(EXACT_GRADIENTS_ENABLED && scene.gradients.hasGradient(page.id))

    private var fullPageId = 0
    private var fullPageMount = 0L
    private var fullPageHeight = 0

    fun drawBelowPage(canvas: Canvas, scene: SceneState, page: SceneNode, width: Int, height: Int, hasGesture: Boolean) {
        if (!canUseBelowPage(scene, page, width, hasGesture)) {
            fullPageId = 0
            return
        }
        val bottom = (page.shownHeight * density).roundToInt()
        if (bottom >= height) {
            fullPageId = page.id
            fullPageMount = page.mountedAt
            fullPageHeight = height
        } else if (bottom > 0 && fullPageId == page.id && fullPageMount == page.mountedAt && fullPageHeight == height) {
            val save = canvas.save()
            canvas.clipRect(0, bottom, width, height)
            canvas.drawColor(page.bgColor)
            canvas.restoreToCount(save)
        }
    }

    /**
     * Draw a simple solid-fill leaf box directly at `(xPx, yPx)` without `canvas.save` / `translate`
     * / `restoreToCount` overhead. Returns `false` if the node needs the general path (children,
     * borders, gradients, non-uniform radius, opacity, column clip, or non-BOX kind).
     */
    fun tryDrawSimpleLeaf(
        canvas: Canvas,
        scene: SceneState,
        node: SceneNode,
        xPx: Float,
        yPx: Float,
        wPx: Float,
        hPx: Float,
    ): Boolean {
        if (node.kind != KIND_BOX || node.children.isNotEmpty() || node.opacity < 0.999f ||
            hasBorder(node) || (BOX_SHADOWS && scene.castsShadow(node)) ||
            (MATERIAL_BACKDROPS && node.backdrop != null) ||
            (EXACT_GRADIENTS_ENABLED && scene.gradients.hasGradient(node.id)) ||
            (EXACT_BACKDROP_BLUR_ENABLED && scene.backdrops.drawn(node.id))
        ) {
            return false
        }
        val bg = node.bgColor
        if (bg == 0 || wPx <= 0f || hPx <= 0f) return true
        val hasRadius = node.radiusTL > 0f || node.radiusTR > 0f || node.radiusBR > 0f || node.radiusBL > 0f
        if (!hasRadius) {
            rectFillPaint.color = bg
            canvas.drawRect(xPx, yPx, xPx + wPx, yPx + hPx, rectFillPaint)
            return true
        }
        if (uniformRadius(node)) {
            fillPaint.color = bg
            val r = node.radiusTL * density
            canvas.drawRoundRect(xPx, yPx, xPx + wPx, yPx + hPx, r, r, fillPaint)
            return true
        }
        return false
    }

    /** Open a translucent layer for [node]. A shadow in it can reach past the node's box. */
    fun saveLayer(canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float, opacity: Float): Int {
        val alpha = (opacity * 255f).roundToInt().coerceIn(0, 255)
        if (BOX_SHADOWS && scene.shadowBranch(node)) return canvas.saveLayerAlpha(null, alpha)
        return canvas.saveLayerAlpha(0f, 0f, wPx, hPx, alpha)
    }

    fun punchClearShape(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float) {
        if (wPx <= 0f || hPx <= 0f) return
        val clear = clearPaint ?: Paint(Paint.ANTI_ALIAS_FLAG).also {
            it.xfermode = PorterDuffXfermode(PorterDuff.Mode.CLEAR)
            clearPaint = it
        }
        val hasRadius = node.radiusTL > 0f || node.radiusTR > 0f || node.radiusBR > 0f || node.radiusBL > 0f
        drawFill(canvas, clear, node, wPx, hPx, hasRadius)
    }

    private fun drawFill(canvas: Canvas, paint: Paint, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
        if (!hasRadius) {
            canvas.drawRect(0f, 0f, wPx, hPx, paint)
        } else if (uniformRadius(node)) {
            val r = node.radiusTL * density
            canvas.drawRoundRect(0f, 0f, wPx, hPx, r, r, paint)
        } else {
            canvas.drawPath(roundPath(node, wPx, hPx), paint)
        }
    }

    fun clipChildren(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
        val left = node.clipX * density
        val top = node.clipY * density
        val right = (node.clipX + node.clipW) * density
        val bottom = (node.clipY + node.clipH) * density
        if (!hasRadius || left >= right || top >= bottom) {
            canvas.clipRect(left, top, right, bottom)
            return
        }
        val radii = outerRadii(node)
        val inset = hasBorder(node)
        if (inset) {
            insetRadii(
                radii, wPx, hPx,
                node.borderTop * density, node.borderRight * density, node.borderBottom * density, node.borderLeft * density,
            )
        }
        tmpPath.rewind()
        tmpPath.addRoundRect(left, top, right, bottom, radii, Path.Direction.CW)
        canvas.clipPath(tmpPath)
        if (inset && !radiiFit(radii, right - left, bottom - top)) {
            canvas.clipPath(roundPath(node, wPx, hPx))
        }
    }

    fun drawBorders(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
        if (!hasBorder(node)) return
        drawBoxBorders(
            canvas = canvas,
            wPx = wPx,
            hPx = hPx,
            bt = node.borderTop * density,
            br = node.borderRight * density,
            bb = node.borderBottom * density,
            bl = node.borderLeft * density,
            cTop = node.borderColorTop,
            cRight = node.borderColorRight,
            cBottom = node.borderColorBottom,
            cLeft = node.borderColorLeft,
            radii = if (hasRadius) outerRadii(node) else null,
            path = tmpPath,
            strokePaint = strokePaint,
            fillPaint = fillPaint,
        )
    }

    fun drawFittedBitmap(
        canvas: Canvas,
        bmp: Bitmap,
        node: SceneNode,
        wPx: Float,
        hPx: Float,
        hasRadius: Boolean,
    ) {
        val bw = bmp.width.toFloat()
        val bh = bmp.height.toFloat()
        if (bw <= 0f || bh <= 0f) return
        // Authored transparent tint (`#00000000` or any alpha == 0) renders completely invisible.
        if (node.hasTextColor && (node.textColor ushr 24) == 0) return

        val scaleX: Float
        val scaleY: Float
        val tx: Float
        val ty: Float
        when (node.objectFit) {
            FIT_COVER -> {
                val s = maxOf(wPx / bw, hPx / bh)
                scaleX = s
                scaleY = s
                tx = (wPx - bw * s) * 0.5f
                ty = (hPx - bh * s) * 0.5f
            }
            FIT_CONTAIN -> {
                val s = minOf(wPx / bw, hPx / bh)
                scaleX = s
                scaleY = s
                tx = (wPx - bw * s) * 0.5f
                ty = (hPx - bh * s) * 0.5f
            }
            FIT_NONE -> {
                scaleX = 1f
                scaleY = 1f
                tx = (wPx - bw) * 0.5f
                ty = (hPx - bh) * 0.5f
            }
            FIT_SCALE_DOWN -> {
                val s = minOf(1f, minOf(wPx / bw, hPx / bh))
                scaleX = s
                scaleY = s
                tx = (wPx - bw * s) * 0.5f
                ty = (hPx - bh * s) * 0.5f
            }
            else -> {
                scaleX = wPx / bw
                scaleY = hPx / bh
                tx = 0f
                ty = 0f
            }
        }

        val filter = if (node.hasTextColor) tintFilter(node.textColor) else null
        if (hasRadius) {
            // Single hardware textured rounded-rect draw call via cached BitmapShader (avoids clipPath stalls & per-frame allocation).
            val shader = if (node.cachedShader != null &&
                node.cachedShaderBmp === bmp &&
                node.cachedShaderW == wPx &&
                node.cachedShaderH == hPx &&
                node.cachedShaderFit == node.objectFit
            ) {
                node.cachedShader!!
            } else {
                val created = BitmapShader(bmp, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP)
                shaderMatrix.setScale(scaleX, scaleY)
                shaderMatrix.postTranslate(tx, ty)
                created.setLocalMatrix(shaderMatrix)
                node.cachedShader = created
                node.cachedShaderBmp = bmp
                node.cachedShaderW = wPx
                node.cachedShaderH = hPx
                node.cachedShaderFit = node.objectFit
                created
            }
            shaderPaint.shader = shader
            shaderPaint.colorFilter = filter
            val drawLeft = if (node.objectFit == FIT_CONTAIN || node.objectFit == FIT_NONE || node.objectFit == FIT_SCALE_DOWN) {
                tx.coerceIn(0f, wPx)
            } else {
                0f
            }
            val drawTop = if (node.objectFit == FIT_CONTAIN || node.objectFit == FIT_NONE || node.objectFit == FIT_SCALE_DOWN) {
                ty.coerceIn(0f, hPx)
            } else {
                0f
            }
            val drawRight = if (node.objectFit == FIT_CONTAIN || node.objectFit == FIT_NONE || node.objectFit == FIT_SCALE_DOWN) {
                (tx + bw * scaleX).coerceIn(drawLeft, wPx)
            } else {
                wPx
            }
            val drawBottom = if (node.objectFit == FIT_CONTAIN || node.objectFit == FIT_NONE || node.objectFit == FIT_SCALE_DOWN) {
                (ty + bh * scaleY).coerceIn(drawTop, hPx)
            } else {
                hPx
            }
            if (uniformRadius(node)) {
                val r = node.radiusTL * density
                canvas.drawRoundRect(drawLeft, drawTop, drawRight, drawBottom, r, r, shaderPaint)
            } else {
                canvas.drawPath(roundPath(node, wPx, hPx), shaderPaint)
            }
            shaderPaint.colorFilter = null
            shaderPaint.shader = null
            return
        }

        bitmapPaint.colorFilter = filter
        tmpSrcRect.set(0, 0, bmp.width, bmp.height)
        tmpDstRect.set(tx, ty, tx + bw * scaleX, ty + bh * scaleY)
        val needsClip = tmpDstRect.left < 0f || tmpDstRect.top < 0f || tmpDstRect.right > wPx || tmpDstRect.bottom > hPx
        if (needsClip) {
            val s = canvas.save()
            canvas.clipRect(0f, 0f, wPx, hPx)
            canvas.drawBitmap(bmp, tmpSrcRect, tmpDstRect, bitmapPaint)
            canvas.restoreToCount(s)
        } else {
            canvas.drawBitmap(bmp, tmpSrcRect, tmpDstRect, bitmapPaint)
        }
        bitmapPaint.colorFilter = null
    }

    private fun tintFilter(color: Int): PorterDuffColorFilter {
        val cached = lastTintFilter
        if (cached != null && color == lastTintColor) return cached
        lastTintColor = color
        return PorterDuffColorFilter(color, PorterDuff.Mode.SRC_IN).also { lastTintFilter = it }
    }

    fun drawTextFast(canvas: Canvas, node: SceneNode, wPx: Float, fallbackInk: Int) {
        val color = if (node.hasTextColor) node.textColor else fallbackInk
        if (node.singleLineState != 2) {
            val drawPaint = measurer.drawPaintFor(node, color)
            if (node.singleLineState == 0) {
                val text = node.text
                if (text.indexOf('\n') < 0 && (!node.singleLine || text.indexOf('\r') < 0)) {
                    val tw = drawPaint.measureText(text)
                    if (tw <= wPx || (!node.singleLine && tw <= wPx + 1.5f)) {
                        node.singleLineState = 1
                        node.singleLineWidthPx = tw
                    } else {
                        node.singleLineState = 2
                    }
                } else {
                    node.singleLineState = 2
                }
            }
            if (node.singleLineState == 1) {
                val tw = node.singleLineWidthPx
                val tx = when (node.textAlign) {
                    1 -> ((wPx - tw) * 0.5f).coerceAtLeast(0f)
                    2 -> (wPx - tw).coerceAtLeast(0f)
                    else -> 0f
                }
                val ascent = drawPaint.ascent()
                val shiftPx = if (node.lineHeight.isFinite() && node.lineHeight > 0f) {
                    lineLeadingShiftPx(ascent, drawPaint.descent(), node.lineHeight * density)
                } else {
                    0f
                }
                canvas.drawText(node.text, tx, -ascent + shiftPx, drawPaint)
                return
            }
        }
        val layout = obtainLayout(node, wPx, color) { node.text }
        if (node.lineHeight.isFinite() && node.lineHeight > 0f) {
            val lp = layout.paint
            val shiftPx = lineLeadingShiftPx(lp.ascent(), lp.descent(), node.lineHeight * density)
            if (shiftPx != 0f) {
                val save = canvas.save()
                canvas.translate(0f, shiftPx)
                layout.draw(canvas)
                canvas.restoreToCount(save)
                return
            }
        }
        layout.draw(canvas)
    }

    internal inline fun obtainLayout(
        node: SceneNode,
        wPx: Float,
        color: Int,
        content: () -> CharSequence,
    ): StaticLayout {
        val widthInt = ceil(wPx).toInt().coerceAtLeast(1)
        val cached = node.cachedLayout
        if (cached != null && node.cachedLayoutWidthPx == widthInt) {
            return cached
        }
        val drawPaint = measurer.drawPaintFor(node, color)
        val align = when (node.textAlign) {
            1 -> Layout.Alignment.ALIGN_CENTER
            2 -> Layout.Alignment.ALIGN_OPPOSITE
            else -> Layout.Alignment.ALIGN_NORMAL
        }
        val source = content()
        val text = if (source is String) node.layoutText(source) else source
        if (INLINE_CONTROLS) drawPaint.density = density
        // Without an ellipsis, setMaxLines still wraps. Give nowrap text its natural width and clip the ink.
        val lineWidth = if (node.singleLine && !node.ellipsize) {
            maxOf(widthInt, ceil(Layout.getDesiredWidth(text, drawPaint)).toInt())
        } else widthInt
        val layout = measurer.layout(text, drawPaint, lineWidth, node.lineHeight, node.maxLines, align, node.ellipsize)
        node.cachedLayout = layout
        node.cachedLayoutWidthPx = widthInt
        return layout
    }

    private fun uniformRadius(n: SceneNode): Boolean =
        n.radiusTL == n.radiusTR && n.radiusTR == n.radiusBR && n.radiusBR == n.radiusBL

    fun outerRadii(n: SceneNode): FloatArray {
        // Android squares every corner when one radius is infinite.
        fun corner(index: Int, radius: Float) =
            tmpRadii.fill(minOf(radius * density, Float.MAX_VALUE), index, index + 2)
        corner(0, n.radiusTL)
        corner(2, n.radiusTR)
        corner(4, n.radiusBR)
        corner(6, n.radiusBL)
        return tmpRadii
    }

    fun clipCorners(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float) {
        canvas.clipPath(roundPath(node, wPx, hPx))
    }

    fun roundPath(n: SceneNode, wPx: Float, hPx: Float): Path {
        tmpPath.rewind()
        tmpPath.addRoundRect(0f, 0f, wPx, hPx, outerRadii(n), Path.Direction.CW)
        return tmpPath
    }
}
