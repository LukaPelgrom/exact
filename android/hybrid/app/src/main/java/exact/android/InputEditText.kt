package exact.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Path
import android.widget.EditText

internal const val SINGLE_LINE_INPUTS = true

internal open class InputEditText(context: Context) : EditText(context) {
    private var ignoreVerticalInsets = false
    private var baselineShift = 0
    private var radius = 0f
    private var border = 0
    private var outline: Path? = null

    fun syncOutline(binding: ExactFieldHost.FieldBinding) {
        if (radius != binding.radiusPx || border != binding.borderPx) {
            radius = binding.radiusPx
            border = binding.borderPx
            updateOutline()
        }
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val metrics = if (isSingleLine && (paddingTop > 0 || paddingBottom > 0)) paint.fontMetricsInt else null
        val room = MeasureSpec.getSize(heightMeasureSpec) - paddingTop - paddingBottom
        // If the line cannot fit, let Android centre it in the full height instead of scrolling it.
        ignoreVerticalInsets = metrics != null && room < metrics.descent - metrics.ascent
        if (isSingleLine) includeFontPadding = metrics == null || ignoreVerticalInsets
        baselineShift = 0
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        // Accents can rise above ascent. Move the line and caret together into available padding.
        if (metrics != null && !ignoreVerticalInsets && paddingBottom > 0) {
            baselineShift = (-metrics.top - baseline).coerceIn(0, paddingBottom)
        }
    }

    // TextView uses compound padding for hints and derives extended padding from it for text.
    override fun getCompoundPaddingTop() =
        if (ignoreVerticalInsets) 0 else super.getCompoundPaddingTop() + baselineShift

    override fun getCompoundPaddingBottom() =
        if (ignoreVerticalInsets) 0 else super.getCompoundPaddingBottom() - baselineShift

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        updateOutline()
    }

    private fun updateOutline() {
        if (radius <= 0f && border == 0) {
            outline = null
            return
        }
        // Keep the background radius at the inner edge. A tighter arc can expose stroke pixels.
        val edge = border.toFloat()
        outline = (outline ?: Path()).apply {
            rewind()
            addRoundRect(edge, edge, width - edge, height - edge, radius, radius, Path.Direction.CW)
        }
    }

    override fun onDraw(canvas: Canvas) {
        val clip = outline
        if (clip == null || !isSingleLine) {
            super.onDraw(canvas)
            return
        }
        // EditText scrolls its canvas. Hold the clip fixed at the edge of the background.
        val save = canvas.save()
        val x = scrollX.toFloat()
        val y = scrollY.toFloat()
        canvas.translate(x, y)
        canvas.clipPath(clip)
        canvas.translate(-x, -y)
        super.onDraw(canvas)
        canvas.restoreToCount(save)
    }
}
