package exact.android

import android.app.Activity
import android.app.Instrumentation
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.os.Bundle
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.util.TypedValue
import android.view.View.MeasureSpec
import kotlin.math.ceil
import kotlin.math.roundToInt

internal fun checkRunBackground(draw: CanvasPrimitives) {
    val scene = SceneState()
    val label = SceneNode(1).apply {
        kind = KIND_TEXT
        children = intArrayOf(2, 3, 4)
    }
    for (id in intArrayOf(2, 5, 4)) {
        scene.nodes[id] = SceneNode(id).apply {
            kind = KIND_TEXT
            text = "M M"
            parentId = if (id == 5) 3 else 1
        }
    }
    scene.nodes[3] = SceneNode(3).apply {
        kind = KIND_TEXT
        parentId = 1
        children = intArrayOf(5)
        bgColor = Color.CYAN
    }
    val bitmap = Bitmap.createBitmap(512, 128, Bitmap.Config.ARGB_8888)
    draw.drawParagraph(Canvas(bitmap), scene, label, bitmap.width.toFloat(), Color.BLACK)
    val layout = checkNotNull(label.cachedLayout)
    fun middle(offset: Int): Int {
        val x = (layout.getPrimaryHorizontal(offset) + layout.getPrimaryHorizontal(offset + 1)) / 2
        return bitmap.getPixel(x.toInt(), layout.height / 2)
    }
    check(middle(1) == Color.TRANSPARENT && middle(4) == Color.CYAN && middle(7) == Color.TRANSPARENT)
    bitmap.recycle()
}

class LineHeightTest : Instrumentation() {
    override fun onCreate(arguments: Bundle?) {
        Native.ensureLoaded()
        val plan = context.assets.open("height.plan").use { it.readBytes() }
        val fonts = ExactFontRegistry(context.assets)
        val failures = mutableListOf<String>()
        for (density in listOf(1f, 1.5f, 2f, 2.625f, 2.75f, 2.875f, 3f, 3.5f, 4f)) {
            for (registry in listOf(fonts, null)) {
                val measurer = TextMeasurer(density, registry)
                val draw = CanvasPrimitives(density, measurer, ExactVectorRenderer(context.assets), ExactThemeState())
                checkRunBackground(draw)
                val scene = measure(plan, measurer)
                val nodes = scene.nodes.values.filter { it.kind == KIND_TEXT || it.kind == KIND_FIELD }
                check(nodes.size == 15)
                for (node in nodes) {
                    val paint = measurer.drawPaintFor(node, if (node.hasTextColor) node.textColor else Color.BLACK)
                    val metrics = paint.fontMetricsInt
                    val natural = metrics.descent - metrics.ascent
                    val gap = metrics.leading
                    check((gap > 0) == (registry != null && node.fontFamily == 8))
                    val frame = (node.height * density).roundToInt()
                    val width = node.width * density
                    val pitch = if (node.lineHeight > 0f) (node.lineHeight * density).roundToInt() else natural
                    val tight = pitch < natural
                    val lines = node.text.count { it == ' ' } + 1
                    if (registry != null && lines == 11 && density == 2f) check(natural == 36 && gap == 0)
                    val field = node.kind == KIND_FIELD
                    val layout = if (field) {
                        editorLayout(node, paint, density, width.roundToInt(), frame, failures)
                    } else {
                        checkLabel(draw, measurer, node, paint, density, frame, tight, failures)
                        checkNotNull(node.cachedLayout)
                    }
                    val advance = if (tight && !field) pitch - gap else pitch
                    val correctPitch = (1 until layout.lineCount).all { i ->
                        layout.getLineBaseline(i) - layout.getLineBaseline(i - 1) == advance
                    }
                    val heightDp = if (node.lineHeight > 0f) lines * node.lineHeight else layout.height / density
                    val requested = (ceil(heightDp) * density).roundToInt()
                    val expected = if (tight) requested else maxOf(requested, layout.height)
                    if (!correctPitch || layout.lineCount != lines || frame != expected) {
                        failures.add("density=$density gap=$gap kind=${node.kind} lineHeight=${node.lineHeight} " +
                            "lines=${layout.lineCount} pitch=$advance frame=$frame expected=$expected layout=${layout.height}")
                    }
                }
            }
        }
        val code = if (failures.isEmpty()) Activity.RESULT_OK else Activity.RESULT_CANCELED
        finish(code, Bundle().apply { putString("result", failures.joinToString("\n").ifEmpty { "passed" }) })
    }

    private fun checkLabel(
        draw: CanvasPrimitives, measurer: TextMeasurer, node: SceneNode, paint: TextPaint,
        density: Float, frame: Int, tight: Boolean, failures: MutableList<String>,
    ) {
        val width = node.width * density
        val w = ceil(width).toInt()
        val pitch = (node.lineHeight * density).roundToInt()
        val bitmap = Bitmap.createBitmap(w, frame + pitch, Bitmap.Config.ARGB_8888)
        draw.drawTextFast(Canvas(bitmap), node, width, Color.BLACK)
        if (tight) {
            val reference = tightLabel(node, paint, density, w, bitmap.height)
            if (!bitmap.sameAs(reference)) failures.add("tight label at $density with pitch $pitch changed")
            reference.recycle()
        }
        if (node.lineHeight == 1f && density == 2.625f) {
            val out = FloatArray(3)
            measurer.measure(node.text, 13f, 400, node.fontFamily, false, 1f, 0f, false, 46f, 0, out)
            val pixels = IntArray(w * frame)
            bitmap.getPixels(pixels, 0, w, 0, 0, w, frame)
            if (out[2] != 2f || pixels.none { it != 0 }) failures.add("missing tight label or wrong baseline")
        }
        if (paint.fontMetricsInt.leading > 0 && node.lineHeight == 20f && (density == 2.625f || density == 2.875f)) {
            val below = IntArray(w * pitch)
            bitmap.getPixels(below, 0, w, 0, frame, w, pitch)
            if (below.any { Color.alpha(it) >= 128 }) failures.add("ink below frame at $density")
        }
        bitmap.recycle()
    }

    private fun tightLabel(node: SceneNode, paint: TextPaint, density: Float, width: Int, height: Int): Bitmap {
        val target = node.lineHeight * density
        val add = target.roundToInt() - paint.getFontMetricsInt(null)
        val layout = StaticLayout.Builder.obtain(node.text, 0, node.text.length, paint, width)
            .setIncludePad(false).setLineSpacing(add.toFloat(), 1f).build()
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.translate(0f, (target - (paint.descent() - paint.ascent())) / 2f)
        layout.draw(canvas)
        return bitmap
    }

    private fun measure(plan: ByteArray, measurer: TextMeasurer): SceneState {
        val handle = Native.createWithKept(plan, null, 390f, 5000f, 16f, 0f, 0f, 0f, 0f, false, measurer)
        check(handle != 0L)
        try {
            return SceneState().apply { applyDelta(checkNotNull(Native.takeDelta(handle))) }
        } finally {
            Native.destroy(handle)
        }
    }

    private fun editorLayout(
        node: SceneNode, paint: TextPaint, density: Float, width: Int, height: Int, failures: MutableList<String>,
    ): Layout {
        val edit = GrowingEditText(targetContext)
        edit.setSingleLine(false)
        edit.background = null
        edit.setPadding(0, 0, 0, 0)
        edit.setTextSize(TypedValue.COMPLEX_UNIT_PX, paint.textSize)
        edit.typeface = paint.typeface
        edit.setText(node.text)
        syncGrowingField(node, edit, density)
        check(edit.contentSized)
        edit.maxLines = textareaLineLimit(edit, height)
        edit.measure(
            MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
            MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY),
        )
        edit.layout(0, 0, width, height)
        val layout = checkNotNull(edit.layout)
        val visible = height - edit.extendedPaddingTop - edit.extendedPaddingBottom
        if (visible != height || edit.allowVerticalScroll) {
            failures.add("density=$density frame=$height lineHeight=${edit.lineHeight} " +
                "lines=${layout.lineCount} layout=${layout.height} visible=$visible scroll=${edit.allowVerticalScroll}")
        }
        return layout
    }
}
