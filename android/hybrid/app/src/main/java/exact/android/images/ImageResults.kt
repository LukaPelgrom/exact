package exact.android.images

import exact.android.KIND_IMAGE
import exact.android.SceneState
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicBoolean

// NativeEvent ordinals checked against the scene table by the hybrid session test.
internal const val IMAGE_LOAD = 21
internal const val IMAGE_ERROR = 38

/** A new object for each mount or source change, including A -> B -> A. */
internal class ImageMount(
    val id: Int,
    val generation: Int,
    val sceneGeneration: Int,
    val url: String,
) {
    var accepted = false
    var demanded = false

    fun blocked(scene: SceneState): Boolean {
        val node = scene.nodes[id] ?: return true
        return !demanded || node.isDisabled || node.inert
    }

    fun current(scene: SceneState): Boolean {
        val node = scene.nodes[id] ?: return false
        return scene.generation == sceneGeneration && node.generation == generation &&
            node.kind == KIND_IMAGE && node.imageUrl == url
    }
}

/** A resize can replace a pending outcome, but cannot reopen an accepted mount. */
internal class ImageRequest(val mount: ImageMount, val key: ImageCacheKey?) {
    val completed = AtomicBoolean(false)
    var deferred: Int? = null
}

/** Workers claim a single completion per request. The UI owns the displayed targets. */
internal class ImageResults(
    private val scene: SceneState,
    private val post: (Long, Int, Int, Int, (Boolean) -> Unit) -> Unit,
) {
    private val active = HashMap<Int, ImageRequest>()
    private val ready = ConcurrentLinkedQueue<Pair<ImageRequest, Int>>()
    private var posting = false

    fun beginScene() {
        // Covered routes and closed dialogs keep their mounts but leave the demand list.
        active.values.removeAll {
            it.mount.demanded = false
            !it.mount.current(scene)
        }
    }

    fun demand(spec: ImageDemandSpec, key: ImageCacheKey?): Boolean {
        spec.request = null
        val node = scene.nodes[spec.nodeId] ?: return false
        if (node.kind != KIND_IMAGE || node.imageUrl != spec.url) return false
        val old = active[node.id]
        val mount = old?.mount ?: ImageMount(node.id, node.generation, scene.generation, spec.url)
        mount.demanded = true
        if (mount.accepted) return false
        val request = old?.takeIf { it.key == key } ?: ImageRequest(mount, key).also { active[node.id] = it }
        spec.request = request.takeUnless { it.completed.get() }
        val kind = request.deferred ?: return false
        if (mount.blocked(scene)) return false
        request.deferred = null
        ready.add(request to kind)
        return true
    }

    fun complete(request: ImageRequest, loaded: Boolean) {
        if (request.completed.compareAndSet(false, true)) {
            ready.add(request to if (loaded) IMAGE_LOAD else IMAGE_ERROR)
        }
    }

    fun flush() {
        if (posting) return
        while (true) {
            val (request, kind) = ready.peek() ?: return
            val mount = request.mount
            if (mount.accepted || active[mount.id] !== request || !mount.current(scene)) {
                ready.remove()
                continue
            }
            // Hold this outcome without blocking its siblings.
            if (mount.blocked(scene)) {
                request.deferred = kind
                ready.remove()
                continue
            }
            // One handler can replace the next image. Wait for its publication and
            // retry the head only if another publication preceded us on the owner.
            posting = true
            post(scene.revision, mount.id, mount.generation, kind) { retry ->
                if (!retry) {
                    mount.accepted = true
                    ready.remove()
                }
                posting = false
                flush()
            }
            return
        }
    }
}

open class ImageTarget {
    internal var nodeId = 0
    internal var request: ImageRequest? = null
}

open class ImageEventHost {
    internal var results: ImageResults? = null

    internal fun beginTargets() = results?.beginScene()
    internal fun demandTarget(spec: ImageDemandSpec, key: ImageCacheKey?) = results?.demand(spec, key) == true
    internal fun flushTargets() = results?.flush()

    internal fun reportCached(spec: ImageDemandSpec?, loaded: Boolean): Boolean {
        val request = spec?.request ?: return false
        results?.complete(request, loaded)
        return true
    }

    internal fun finishFlight(flight: ImageStore.Flight): Boolean = synchronized(flight) {
        flight.completed = true
        if (flight.cancelled) return false
        flight.report(results ?: return false)
    }
}

internal open class FlightTargets {
    private var listeners: MutableMap<ImageMount, ImageRequest>? = null
    private val decoded = HashSet<ImageCacheKey>()

    internal fun listen(spec: ImageDemandSpec?) {
        val request = spec?.request ?: return
        val targets = listeners ?: LinkedHashMap<ImageMount, ImageRequest>().also { listeners = it }
        targets[request.mount] = request
    }

    // A listener can join the flight after its size has decoded.
    internal fun decoded(key: ImageCacheKey) {
        decoded.add(key)
    }

    internal fun report(results: ImageResults): Boolean {
        val targets = listeners ?: return false
        listeners = null
        for (request in targets.values) results.complete(request, request.key in decoded)
        return true
    }
}
