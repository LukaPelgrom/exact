package exact.android

import java.nio.ByteBuffer

internal const val PAINT_ORDER = true

// Keep a structural list only where paint order differs.
open class ChildOrder {
    internal var sourceChildren: IntArray? = null
}

internal val SceneNode.readingChildren get() = sourceChildren ?: children

internal fun SceneNode.resetOrder(): IntArray {
    sourceChildren = null
    return SceneNode.EMPTY_INTS
}

internal fun ByteBuffer.hasBothOrders(count: Int): Boolean =
    count < 0 && (count and Int.MAX_VALUE) in 2..(remaining() / 8)

internal fun SceneNode.readOrder(buf: ByteBuffer, count: Int): Boolean {
    val source = if (count < 0) IntArray(count and Int.MAX_VALUE) { buf.int } else null
    if (sourceChildren.contentEquals(source)) return false
    sourceChildren = source
    return true
}
