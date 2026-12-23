package exact.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.os.Build
import sun.misc.Unsafe

private const val RED = 0xffff0000.toInt()
private const val BLUE = 0xff0000ff.toInt()

/** The colors that `GlyphTextRenderer.draw` leaves at `y` under a line from x 10 to 10 + `used`, y 5.2 to 25.2. */
private fun glyphBackgrounds(
    runs: List<Pair<String, Int>>, xs: List<Float>, advances: List<Float>, starts: List<Int>, ends: List<Int>,
    used: Float, y: Int = 15, covered: Int = 0,
): IntArray {
    val scene = SceneState()
    val paragraph = SceneNode(1).apply { kind = KIND_TEXT; children = IntArray(runs.size) { it + 2 } }
    runs.forEachIndexed { i, (words, color) ->
        scene.nodes[i + 2] = SceneNode(i + 2).apply {
            kind = KIND_TEXT; text = words; bgColor = color; parentId = 1
            if (id == covered) flags = FLAG_COVERED
        }
    }
    // Without glyph ids, only backgrounds are drawn. The JVM has no Android font.
    val glyphs = ExglWire.GlyphRun(
        0, 18f.toBits(), 0, 0, intArrayOf(), xs.flatMap { listOf(it, 0f) }.toFloatArray(),
        advances.toFloatArray(), starts.toIntArray(), ends.toIntArray(),
    )
    val line = ExglWire.DecodedLine(10f, 5.2f, 13f, used, 20f, listOf(glyphs))
    val doc = ExglWire.DecodedDocument(3, listOf(line), runs.joinToString("") { it.first }, false)
    val bitmap = Bitmap.createBitmap(80, 30, Bitmap.Config.ARGB_8888)
    val canvas = object : Canvas(bitmap) {
        override fun drawRect(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) {
            check(!paint.isAntiAlias) { "adjacent backgrounds leave no seam" }
            super.drawRect(left, top, right, bottom, paint)
        }
    }
    check(GlyphTextRenderer().draw(canvas, scene, paragraph, doc, emptyMap(), 1f, false))
    return IntArray(80) { bitmap.getPixel(it, y) }
}

internal fun testGlyphBackgrounds() {
    // Android draws glyphs from API 31. The JVM's android.jar reports a lower level.
    val unsafe = Unsafe::class.java.getDeclaredField("theUnsafe").apply { isAccessible = true }
        .get(null) as Unsafe
    val sdk = Build.VERSION::class.java.getField("SDK_INT")
    // Reading it runs the class initializer, which would overwrite the level.
    val jvm = sdk.getInt(null)
    @Suppress("DEPRECATION")
    fun report(level: Int) = unsafe.putInt(unsafe.staticFieldBase(sdk), unsafe.staticFieldOffset(sdk), level)
    report(31)
    try {
        // One collapsed space covers bytes 1 to 3, every letter is followed by 5 of letter spacing
        // that its advance leaves out, and an ellipsis without a source stands for the last run.
        fun spaced(y: Int) = glyphBackgrounds(
            listOf("A " to RED, " B" to BLUE, "CD" to RED), listOf(10f, 25f, 40f, 55f), List(4) { 10f },
            listOf(0, 1, 3, 4), listOf(1, 3, 4, 4), used = 55f, y = y,
        )
        val row = spaced(15)
        for ((x, color) in listOf(9 to 0, 10 to RED, 22 to RED, 30 to RED, 37 to RED, 41 to BLUE, 52 to BLUE, 56 to 0)) {
            requireHybridEquals(color, row[x], "glyph background at $x")
        }
        check((spaced(4) + spaced(26)).all { it == 0 }) { "nothing above or below the line" }

        val covered = glyphBackgrounds(
            listOf("H" to 0, "B" to BLUE), listOf(10f, 20f), listOf(10f, 10f), listOf(0, 1), listOf(1, 2),
            used = 20f, covered = 2,
        )
        requireHybridEquals(0, covered[15], "a covered run keeps its place in the glyphs' source")
        requireHybridEquals(BLUE, covered[25], "the run after a covered run")

        // Letter spacing of -2 leaves each letter 8 of its 10, and a mark precedes the blue letter it marks.
        val tight = glyphBackgrounds(
            listOf("A" to RED, "B\u0301" to BLUE), listOf(10f, 15f, 18f), listOf(10f, 0f, 10f),
            listOf(0, 1, 1), listOf(1, 4, 4), used = 16f,
        )
        requireHybridEquals(RED, tight[16], "a mark starts no background")
        requireHybridEquals(BLUE, tight[25], "the last letter's room")
        requireHybridEquals(0, tight[27], "nothing past the measured line")
    } finally {
        report(jvm)
    }
}
