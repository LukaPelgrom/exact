@file:Suppress("UNUSED_PARAMETER")
package exact.android

import android.widget.OverScroller
import java.nio.ByteBuffer

internal const val SCROLL_SNAP = false
typealias ScrollSnapHost = ExactPickerHost

internal fun SceneState.clearSnap() {}
internal fun SceneState.removeSnap(id: Int) {}
internal fun SceneState.readSnap(id: Int, geometry: Int, buf: ByteBuffer) {}
internal fun SceneState.cancelSnapSettle(node: SceneNode? = null, x: Boolean = true, y: Boolean = true) {}
internal fun SceneState.beginSnap(node: SceneNode, across: Boolean, scroller: OverScroller, density: Float) {}
internal fun SceneState.snapTarget(node: SceneNode, across: Boolean, projected: Float) = projected
