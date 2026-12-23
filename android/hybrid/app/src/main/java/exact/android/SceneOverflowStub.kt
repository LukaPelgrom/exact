@file:Suppress("UNUSED_PARAMETER", "NOTHING_TO_INLINE")
package exact.android

internal const val TRACK_OVERFLOW = false

internal inline fun sceneOverflowClear(scene: SceneState) {}

internal inline fun sceneOverflowOnRemove(
    scene: SceneState,
    id: Int,
) {}

internal inline fun sceneOverflowMarkDirtyOnTopology(
    scene: SceneState,
    id: Int,
    parentChanged: Boolean,
    clipOrScrollChanged: Boolean,
) {}

internal inline fun sceneOverflowBeginDelta(scene: SceneState) {}

internal inline fun sceneOverflowFinishDelta(
    scene: SceneState,
    childTouched: ArrayList<Int>?,
    parentTouched: ArrayList<Int>?,
    oldEntries: ArrayList<SceneEntry>?,
) {}

internal inline fun sceneOverflowRefreshNode(
    scene: SceneState,
    node: SceneNode,
) {}

internal inline fun sceneOverflowIsAncestor(
    scene: SceneState,
    id: Int,
): Boolean = false
