@file:Suppress("UNUSED_PARAMETER")
package exact.android

import java.nio.ByteBuffer

internal const val PAINT_ORDER = false
typealias ChildOrder = Any
internal val SceneNode.readingChildren get() = children
internal fun SceneNode.resetOrder() = SceneNode.EMPTY_INTS
internal fun ByteBuffer.hasBothOrders(count: Int) = false
internal fun SceneNode.readOrder(buf: ByteBuffer, count: Int) = false
