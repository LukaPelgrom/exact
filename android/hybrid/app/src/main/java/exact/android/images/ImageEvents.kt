package exact.android

import exact.android.images.ImageDemandSpec
import exact.android.images.ImageRequest
import exact.android.images.ImageResults
import exact.android.images.ImageStore

internal const val IMAGE_EVENTS = true

internal fun ImageDemandSpec.captureImageNode(id: Int) {
    nodeId = id
}

internal fun ImageStore.suspendImageEvents() {
    results?.suspendDelivery()
}

// A timer can change demand during dispatch. A refusal at rest is terminal.
internal inline fun ImageRequest.retryAfterDrain(
    postedKind: Int,
    pending: () -> Boolean,
    dispatch: () -> Boolean,
): Boolean {
    if (!current() || !mount.demanded || kind.get() != postedKind || pending()) return true
    return !dispatch() && pending()
}

internal fun ImageStore.bindImageEvents(
    scene: SceneState,
    owner: OwnerGate,
    handle: () -> Long,
    nowMs: () -> Long,
    drain: (() -> Unit) -> Unit,
) {
    results = ImageResults(scene) { rev, request, settled ->
        val kind = request.kind.get()
        owner.post {
            val h = handle()
            if (h == 0L) return@post
            val mount = request.mount
            val retry = request.retryAfterDrain(kind, { Native.hasPendingRevision(h) }) {
                Native.nativeEvent(h, rev, mount.id, mount.generation, kind, "", nowMs())
            }
            drain { settled(retry) }
        }
    }
}
