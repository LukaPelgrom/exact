@file:Suppress("NOTHING_TO_INLINE")

package exact.android

import java.nio.ByteBuffer

/** Forget the effects a scene's nodes carry, when another session takes the canvas over. */
internal inline fun SceneState.clearEffects() {
    if (EXACT_GRADIENTS_ENABLED) gradients.clear()
    if (EXACT_BACKDROP_BLUR_ENABLED) backdrops.clear()
}

/** Read the effect tails that follow the gradients, in the order the host writes them. */
internal inline fun SceneState.applyEffectTails(buf: ByteBuffer, whole: Boolean) {
    if (EXACT_BACKDROP_BLUR_ENABLED) backdrops.applyTail(buf, whole)
}
