@file:Suppress("UNUSED_PARAMETER")

package exact.android

import java.nio.ByteBuffer

internal val SceneNode.animatingLayout get() = false
internal val SceneNode.shownX get() = x
internal val SceneNode.shownY get() = y
internal val SceneNode.shownWidth get() = width
internal val SceneNode.shownHeight get() = height

internal class LayoutMotion(scene: SceneState) {
    fun read(node: SceneNode, buf: ByteBuffer, timed: Boolean) {
        check(!timed) { "Layout timing requires the layout motion presenter" }
    }
    val running get() = false
    fun onFrame(invalidate: () -> Unit) {}
    fun geometry(node: SceneNode, gen: Int, parent: Int, x: Float, y: Float, w: Float, h: Float) {}
    fun positionMoved(node: SceneNode, oldX: Float, oldY: Float) {}
    fun commit(whole: Boolean) = false
    fun forEachNode(visit: (Int) -> Unit) {}
    fun remove(id: Int) {}
    fun clear() {}
}
