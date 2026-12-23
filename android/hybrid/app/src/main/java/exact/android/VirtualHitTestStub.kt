@file:Suppress("NOTHING_TO_INLINE")

package exact.android

internal const val TRANSFORM_HIT_TEST = false

internal inline fun hitVirtualAtWithTransforms(
    @Suppress("UNUSED_PARAMETER") scene: SceneState,
    @Suppress("UNUSED_PARAMETER") xDp: Float,
    @Suppress("UNUSED_PARAMETER") yDp: Float,
    @Suppress("UNUSED_PARAMETER") viewW: Float,
    @Suppress("UNUSED_PARAMETER") viewH: Float,
    @Suppress("UNUSED_PARAMETER") transformFor: (Int) -> GestureController.TransformState?,
    @Suppress("UNUSED_PARAMETER") hiddenReorderRowId: Int,
    @Suppress("UNUSED_PARAMETER") renderRootOverride: Int,
    @Suppress("UNUSED_PARAMETER") nativeViewsEnabled: Boolean,
    @Suppress("UNUSED_PARAMETER") includeSentinels: Boolean,
): Int = -1
