@file:Suppress("UNUSED_PARAMETER")
package exact.android

import java.nio.ByteBuffer

internal const val STATUS_BAR_STYLE = false
typealias StatusHost = PlacementOwner

internal fun SceneState.removeStatus(node: SceneNode) {}
internal fun SceneState.readStatus(node: SceneNode, buf: ByteBuffer) {}
internal fun SceneState.applyStatus(view: ExactCanvasView, paint: CanvasPrimitives) {}
