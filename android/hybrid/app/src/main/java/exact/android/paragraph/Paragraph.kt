package exact.android

import android.graphics.Canvas
import android.text.SpannableString
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextPaint
import android.text.style.MetricAffectingSpan
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.TreeMap
import kotlin.math.ceil

internal const val INLINE_PARAGRAPHS = true

internal class PlanTextMeasurer(density: Float, fonts: ExactFontRegistry?, shaper: Any?) :
    TextMeasurer(density, fonts, shaper) {
    fun measureRuns(
        text: String,
        fontSize: Float,
        fontWeight: Int,
        fontFamily: Int,
        italic: Boolean,
        lineHeight: Float,
        spacingDp: Float,
        tabularNums: Boolean,
        maxWidth: Float,
        maxLines: Int,
        out: FloatArray,
        runs: ByteArray?,
    ) {
        if (runs == null || text.isEmpty()) {
            measure(text, fontSize, fontWeight, fontFamily, italic, lineHeight, spacingDp, tabularNums, maxWidth, maxLines, out)
            return
        }
        val paint = paintFor(fontSize, fontWeight, fontFamily, italic, tabularNums, spacingDp)
        val width = if (maxWidth.isFinite()) ceil(maxWidth * density).toInt() else Int.MAX_VALUE
        measureLines(styledText(text, runs), paint, width, lineHeight, maxLines, out)
    }

    private fun styledText(text: String, runs: ByteArray): SpannableString {
        val result = SpannableString(text)
        val buf = ByteBuffer.wrap(runs).order(ByteOrder.LITTLE_ENDIAN)
        var start = 0
        while (buf.hasRemaining()) {
            val end = buf.int
            val size = buf.float
            val weight = buf.short.toInt() and 0xFFFF
            val family = buf.short.toInt() and 0xFFFF
            val italic = buf.get().toInt() != 0
            val tabular = buf.get().toInt() != 0
            val paint = paintFor(size, weight, family, italic, tabular, buf.float)
            if (end > start) result.setSpan(InlineStyle(paint), start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            start = end
        }
        return result
    }
}

internal class InlineStyle(private val style: TextPaint, private val background: Int = 0) : MetricAffectingSpan() {
    override fun updateMeasureState(paint: TextPaint) {
        paint.textSize = style.textSize
        paint.letterSpacing = style.letterSpacing
        paint.typeface = style.typeface
        paint.fontFeatureSettings = style.fontFeatureSettings
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        paint.color = style.color
        paint.bgColor = background
        if (TEXT_DECORATION) {
            paint.isUnderlineText = style.isUnderlineText
            paint.isStrikeThruText = style.isStrikeThruText
        }
    }
}

/**
 * Inline leaves have no layout boxes. The paragraph owns both their paint and their spoken text.
 * Each leaf comes with the nearest background inside the paragraph, whose own box paints the rest.
 */
internal fun SceneState.textRuns(
    node: SceneNode, accessible: Boolean, covered: Boolean = false, background: Int = 0, visit: (SceneNode, Int) -> Unit,
) {
    if (node.kind != KIND_TEXT || (node.isCovered && !covered) || (accessible && (node.isAxHidden || node.inert))) return
    if (node.children.isEmpty()) {
        if (node.text.isNotEmpty()) visit(node, background)
        return
    }
    for (id in if (PAINT_ORDER) node.readingChildren else node.children) {
        val run = nodes[id] ?: continue
        textRuns(run, accessible, covered, if (run.bgColor ushr 24 != 0) run.bgColor else background, visit)
    }
}

internal fun SceneState.paragraphText(node: SceneNode): String =
    if (node.children.isEmpty()) node.text
    else buildString { textRuns(node, accessible = true) { run, _ -> append(run.text) } }

internal fun SceneNode.paragraphInk(inherited: Int): Int = if (hasTextColor) textColor else inherited

private fun SceneState.paintsRuns(node: SceneNode): Boolean {
    for (id in node.children) {
        val run = nodes[id] ?: continue
        if (run.bgColor ushr 24 != 0 || paintsRuns(run)) return true
    }
    return false
}

/**
 * Each run's background under the UTF-8 offset where the run ends in the glyphs' source, or null
 * when none is painted. That source also holds the covered runs.
 */
internal fun SceneState.runBackgrounds(paragraph: SceneNode): TreeMap<Int, Int>? {
    if (!paintsRuns(paragraph)) return null
    val ends = TreeMap<Int, Int>()
    var end = 0
    textRuns(paragraph, accessible = false, covered = true) { run, background ->
        end += run.text.encodeToByteArray().size
        ends[end] = background
    }
    return ends
}

internal fun CanvasPrimitives.drawParagraph(canvas: Canvas?, scene: SceneState, node: SceneNode, width: Float, ink: Int) {
    val color = node.paragraphInk(ink)
    obtainLayout(node, width, color) {
        val text = SpannableStringBuilder()
        scene.textRuns(node, accessible = false) { run, background ->
            val paint = measurer.drawPaintFor(run, run.paragraphInk(color))
            text.append(node.layoutText(run.text), InlineStyle(paint, background), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        text
    }.draw(canvas ?: return)
}
