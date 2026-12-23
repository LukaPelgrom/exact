package exact.android

import android.graphics.Canvas
import java.util.TreeMap

internal const val INLINE_PARAGRAPHS = false
internal typealias PlanTextMeasurer = TextMeasurer

internal fun SceneState.paragraphText(node: SceneNode): String = node.text

internal fun CanvasPrimitives.drawParagraph(canvas: Canvas, scene: SceneState, node: SceneNode, width: Float, ink: Int) {}

internal fun SceneState.runBackgrounds(paragraph: SceneNode): TreeMap<Int, Int>? = null
