@file:Suppress("UNUSED_PARAMETER", "NOTHING_TO_INLINE")

package exact.android

import android.view.View

typealias KeyboardOwner = ScrollSnapHost
internal inline val SceneState.keyboardMotion get() = this

internal inline fun SceneState.attach(root: View, onFrame: () -> Unit) {}
internal inline fun SceneState.pad(window: WindowSample, bottom: Float, pad: (WindowSample) -> Unit) =
    pad(window.copy(bottom = bottom))
internal inline fun SceneState.unpad() {}
internal inline fun SceneState.hold(window: WindowSample) {}
internal inline fun SceneState.release() {}
internal inline fun <T> SceneState.settled(block: () -> T): T = block()
internal inline fun SceneState.shownScrollY(node: SceneNode, y: Float) = y
internal inline fun SceneState.imageWidth(node: SceneNode): Float? = null
internal inline fun SceneState.imageHeight(node: SceneNode): Float? = null
internal inline val SceneState.isMoving get() = false
