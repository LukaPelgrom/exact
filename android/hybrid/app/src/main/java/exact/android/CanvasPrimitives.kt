package exact.android

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.text.Layout
import android.text.StaticLayout
import android.text.TextUtils
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * Reusable HWUI drawing primitives and scratch buffers owned per [ExactCanvasView] instance:
 * fills, borders, video cutout shapes, rounded hardware `BitmapShader` images, and single-line /
 * `StaticLayout` Tier-1 text.
 */
internal class CanvasPrimitives(
    private val density: Float,
    val measurer: TextMeasurer,
    private val vectors: ExactVectorRenderer,
    private val themeState: ExactThemeState,
) {
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val rectFillPaint = Paint().apply { style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val shaderPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private var lastTintColor: Int = 0
    private var lastTintFilter: PorterDuffColorFilter? = null
    private val shaderMatrix = Matrix()
    private val tmpRectF = RectF()
    private val tmpSrcRect = Rect()
    private val tmpDstRect = RectF()
    private val tmpPath = Path()
    private val tmpRadii = FloatArray(8)

    fun isInvisibleLeaf(node: SceneNode, scene: SceneState): Boolean =
        node.kind == KIND_BOX &&
            node.children.isEmpty() &&
            node.bgColor == 0 &&
            (!EXACT_GRADIENTS_ENABLED || !scene.gradients.hasGradient(node.id)) &&
            node.borderTop == 0f &&
            node.borderRight == 0f &&
            node.borderBottom == 0f &&
            node.borderLeft == 0f

    /**
     * The colour a press ripples in: the pressed node's content colour, the colour of the first
     * visible text or symbol inside it, as Material's ripple takes `LocalContentColor`. A child
     * with its own background is another surface and is not searched. Where the node holds no
     * text or symbol, the scheme's ink.
     */
    fun contentColour(scene: SceneState, node: SceneNode, fallbackInk: Int, depth: Int = 0): Int {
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
            for (id in node.children) {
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
            val color = if (part.hasTextColor) part.textColor else fallbackInk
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

    /** Draw a Material 3 native switch (52x32dp track, 24dp/16dp thumb, checked checkmark). */
    fun drawSwitch(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float, dark: Boolean) {
        if (wPx <= 0f || hPx <= 0f) return
        val checked = node.isAxChecked
        val disabled = node.isDisabled
        val alphaMul = if (disabled) 0.38f else 1f
        fun withAlpha(argb: Int): Int {
            if (!disabled) return argb
            val a = ((argb ushr 24) * alphaMul).roundToInt().coerceIn(0, 255)
            return (a shl 24) or (argb and 0x00FFFFFF)
        }
        val targetW = 52f * density
        val targetH = 32f * density
        val scale = minOf(1f, wPx / targetW, hPx / targetH)
        val trackW = targetW * scale
        val trackH = targetH * scale
        val left = (wPx - trackW) * 0.5f
        val top = (hPx - trackH) * 0.5f
        val radius = trackH * 0.5f
        val accent = if (node.hasTextColor && (node.textColor ushr 24) != 0) {
            node.textColor
        } else if (dark) {
            0xFF0A84FF.toInt()
        } else {
            0xFF007AFF.toInt()
        }
        val outlineColor = if (dark) 0xFF938F99.toInt() else 0xFF79747E.toInt()
        val offTrackColor = if (dark) 0xFF36343B.toInt() else 0xFFE6E0E9.toInt()

        tmpRectF.set(left, top, left + trackW, top + trackH)
        fillPaint.color = withAlpha(if (checked) accent else offTrackColor)
        canvas.drawRoundRect(tmpRectF, radius, radius, fillPaint)

        if (!checked) {
            val strokeW = 2f * density * scale
            strokePaint.strokeWidth = strokeW
            strokePaint.color = withAlpha(outlineColor)
            val inset = strokeW * 0.5f
            tmpRectF.set(left + inset, top + inset, left + trackW - inset, top + trackH - inset)
            canvas.drawRoundRect(tmpRectF, radius - inset, radius - inset, strokePaint)
        }

        val thumbRadius = (if (checked) 12f else 8f) * density * scale
        val isRtl = (node.flags and FLAG_LAYOUT_RTL) != 0
        val onRight = if (isRtl) !checked else checked
        val cx = if (onRight) left + trackW - radius else left + radius
        val cy = top + radius
        fillPaint.color = withAlpha(if (checked) 0xFFFFFFFF.toInt() else outlineColor)
        canvas.drawCircle(cx, cy, thumbRadius, fillPaint)

        if (checked) {
            val prevCap = strokePaint.strokeCap
            val prevJoin = strokePaint.strokeJoin
            strokePaint.strokeCap = Paint.Cap.ROUND
            strokePaint.strokeJoin = Paint.Join.ROUND
            strokePaint.strokeWidth = 2f * density * scale
            strokePaint.color = withAlpha(accent)
            val s = 5.5f * density * scale
            tmpPath.reset()
            tmpPath.moveTo(cx - s * 0.78f, cy + s * 0.04f)
            tmpPath.lineTo(cx - s * 0.16f, cy + s * 0.66f)
            tmpPath.lineTo(cx + s * 0.85f, cy - s * 0.52f)
            canvas.drawPath(tmpPath, strokePaint)
            strokePaint.strokeCap = prevCap
            strokePaint.strokeJoin = prevJoin
        }
    }

    /** Draw a Material 3 native checkbox (18x18dp rounded square with checkmark when checked). */
    fun drawCheckbox(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float, dark: Boolean) {
        if (wPx <= 0f || hPx <= 0f) return
        val checked = node.isAxChecked
        val disabled = node.isDisabled
        fun withAlpha(argb: Int): Int {
            if (!disabled) return argb
            val a = ((argb ushr 24) * 0.38f).roundToInt().coerceIn(0, 255)
            return (a shl 24) or (argb and 0x00FFFFFF)
        }
        val box = minOf(18f * density, wPx, hPx)
        val left = (wPx - box) * 0.5f
        val top = (hPx - box) * 0.5f
        val rad = 2.5f * density
        val accent = if (node.hasTextColor && (node.textColor ushr 24) != 0) {
            node.textColor
        } else if (dark) {
            0xFF0A84FF.toInt()
        } else {
            0xFF007AFF.toInt()
        }
        if (checked) {
            tmpRectF.set(left, top, left + box, top + box)
            fillPaint.color = withAlpha(accent)
            canvas.drawRoundRect(tmpRectF, rad, rad, fillPaint)
            val prevCap = strokePaint.strokeCap
            val prevJoin = strokePaint.strokeJoin
            strokePaint.strokeCap = Paint.Cap.ROUND
            strokePaint.strokeJoin = Paint.Join.ROUND
            strokePaint.strokeWidth = 2f * density
            strokePaint.color = withAlpha(0xFFFFFFFF.toInt())
            val cx = left + box * 0.5f
            val cy = top + box * 0.5f
            val s = box * 0.28f
            tmpPath.reset()
            tmpPath.moveTo(cx - s * 0.85f, cy + s * 0.05f)
            tmpPath.lineTo(cx - s * 0.15f, cy + s * 0.72f)
            tmpPath.lineTo(cx + s * 0.9f, cy - s * 0.58f)
            canvas.drawPath(tmpPath, strokePaint)
            strokePaint.strokeCap = prevCap
            strokePaint.strokeJoin = prevJoin
        } else {
            val strokeW = 2f * density
            val inset = strokeW * 0.5f
            tmpRectF.set(left + inset, top + inset, left + box - inset, top + box - inset)
            strokePaint.strokeWidth = strokeW
            strokePaint.color = withAlpha(if (dark) 0xFFCAC4D0.toInt() else 0xFF49454F.toInt())
            canvas.drawRoundRect(tmpRectF, rad, rad, strokePaint)
        }
    }

    /** Draw a Material 3 dropdown / select control (selected option label + trailing chevron). */
    fun drawSelect(
        canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float, fallbackInk: Int,
    ) {
        if (wPx <= 0f || hPx <= 0f) return
        val baseColor = if (node.hasTextColor && (node.textColor ushr 24) != 0) node.textColor else fallbackInk
        val color = if (node.isDisabled) {
            val a = ((baseColor ushr 24) * 0.38f).roundToInt().coerceIn(0, 255)
            (a shl 24) or (baseColor and 0x00FFFFFF)
        } else {
            baseColor
        }
        val paint = measurer.drawPaintFor(node, color)
        val chevronW = 10f * density
        val chevronGap = 6f * density
        val padH = 2f * density
        val availTextW = (wPx - chevronW - chevronGap - padH * 2f).coerceAtLeast(0f)
        val rawTitle = scene.selectDisplayTitle(node)
        val label = if (rawTitle.isEmpty()) "" else {
            TextUtils.ellipsize(rawTitle, paint, availTextW, TextUtils.TruncateAt.END).toString()
        }
        val textW = if (label.isEmpty()) 0f else paint.measureText(label)
        val totalW = textW + (if (label.isEmpty()) 0f else chevronGap) + chevronW
        val isRtl = (node.flags and FLAG_LAYOUT_RTL) != 0
        val startX = when (node.textAlign) {
            1 -> (wPx - totalW) * 0.5f
            2 -> if (isRtl) padH else (wPx - padH - totalW).coerceAtLeast(padH)
            else -> if (isRtl) (wPx - padH - totalW).coerceAtLeast(padH) else padH
        }
        val midY = hPx * 0.5f
        val save = canvas.save()
        canvas.clipRect(0f, 0f, wPx, hPx)
        if (label.isNotEmpty()) {
            val baseline = midY - (paint.ascent() + paint.descent()) * 0.5f
            canvas.drawText(label, startX, baseline, paint)
        }
        // Subtle vertical expand/collapse chevron matching Material dropdown affordance.
        val chevX = startX + textW + (if (label.isEmpty()) 0f else chevronGap) + chevronW * 0.5f
        val prevCap = strokePaint.strokeCap
        val prevJoin = strokePaint.strokeJoin
        strokePaint.strokeCap = Paint.Cap.ROUND
        strokePaint.strokeJoin = Paint.Join.ROUND
        strokePaint.strokeWidth = 1.6f * density
        strokePaint.color = color
        val halfW = 3.5f * density
        val halfH = 2.0f * density
        tmpPath.reset()
        tmpPath.moveTo(chevX - halfW, midY - halfH * 0.6f)
        tmpPath.lineTo(chevX, midY + halfH * 1.1f)
        tmpPath.lineTo(chevX + halfW, midY - halfH * 0.6f)
        canvas.drawPath(tmpPath, strokePaint)
        strokePaint.strokeCap = prevCap
        strokePaint.strokeJoin = prevJoin
        canvas.restoreToCount(save)
    }

    fun drawBackground(canvas: Canvas, scene: SceneState, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
        if (!EXACT_GRADIENTS_ENABLED || (node.bgColor != 0 && !scene.gradients.isOpaque(node.id))) {
            val paint = if (hasRadius) fillPaint else rectFillPaint
            // Android HWUI renders blur materials without live backdrop blur; elevate untinted
            // glass and sidebar fallback tokens to crisp Material 3 high-opacity containers so
            // scrolling list text never bleeds sharply through floating bars or action pills.
            paint.color = when (node.bgColor) {
                0xB3262629.toInt() -> 0xFF1C1F27.toInt()
                0xB3FFFFFF.toInt() -> 0xFFFFFFFF.toInt()
                0xB31E1E1E.toInt() -> 0xFA14171E.toInt()
                0xB3EEEEEE.toInt() -> 0xFAF2F3F7.toInt()
                else -> node.bgColor
            }
            drawFill(canvas, paint, node, wPx, hPx, hasRadius)
        }
        if (EXACT_GRADIENTS_ENABLED) {
            val gradient = scene.gradients.paintFor(node.id, wPx, hPx) ?: return
            drawFill(canvas, gradient, node, wPx, hPx, hasRadius)
            gradient.shader = null
        }
    }

    fun punchClearShape(canvas: Canvas, clear: Paint, node: SceneNode, wPx: Float, hPx: Float) {
        if (wPx <= 0f || hPx <= 0f) return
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
        tmpRectF.set(left, top, right, bottom)
        canvas.clipPath(roundPath(node, wPx, hPx, tmpRectF))
    }

    fun drawBorders(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float, hasRadius: Boolean) {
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
            uniformRadiusPx = if (hasRadius && uniformRadius(node)) node.radiusTL * density else 0f,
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
        // Without ellipsis, setMaxLines alone still lays out wrapped lines. Give an
        // unclamped nowrap label its natural advance and let the canvas clip its ink.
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

    private fun roundPath(n: SceneNode, wPx: Float, hPx: Float, clip: RectF? = null): Path {
        val inset = clip != null && (n.borderLeft > 0f || n.borderTop > 0f || n.borderRight > 0f || n.borderBottom > 0f)
        val scale = if (inset) {
            // Fit the outer corners before insetting each axis at the padding edge.
            val horizontal = maxOf(n.radiusTL + n.radiusTR, n.radiusBL + n.radiusBR)
            val vertical = maxOf(n.radiusTL + n.radiusBL, n.radiusTR + n.radiusBR)
            minOf(density, wPx / horizontal, hPx / vertical)
        } else density
        fun corner(index: Int, radius: Float, x: Float, y: Float) {
            val r = radius * scale
            tmpRadii[index] = if (inset) (r - x * density).coerceAtLeast(0f) else r
            tmpRadii[index + 1] = if (inset) (r - y * density).coerceAtLeast(0f) else r
        }
        corner(0, n.radiusTL, n.borderLeft, n.borderTop)
        corner(2, n.radiusTR, n.borderRight, n.borderTop)
        corner(4, n.radiusBR, n.borderRight, n.borderBottom)
        corner(6, n.radiusBL, n.borderLeft, n.borderBottom)
        tmpPath.rewind()
        val bounds = clip ?: tmpRectF.apply { set(0f, 0f, wPx, hPx) }
        tmpPath.addRoundRect(bounds, tmpRadii, Path.Direction.CW)
        return tmpPath
    }
}
