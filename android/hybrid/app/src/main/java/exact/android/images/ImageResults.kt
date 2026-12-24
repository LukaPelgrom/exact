package exact.android.images

import exact.android.KIND_IMAGE
import exact.android.SceneNode
import exact.android.SceneState
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicInteger

// NativeEvent ordinals checked against the scene table by the hybrid session test.
internal const val IMAGE_LOAD = 21
internal const val IMAGE_ERROR = 38

/** A source reports once per mount, even when its handler changes the requested size. */
internal class ImageMount(node: SceneNode, private val sceneGeneration: Int) {
    val id = node.id
    val generation = node.generation
    private val url = node.imageUrl
    private var token = node.inputIdentity()
    @Volatile var request: ImageRequest? = null
    var delivered = false
    @Volatile var demanded = false

    fun blocked(scene: SceneState): Boolean {
        val node = scene.nodes[id] ?: return true
        return !demanded || node.isDisabled || node.inert
    }

    fun current(scene: SceneState, recovering: Boolean = false): Boolean {
        val node = scene.nodes[id] ?: return false
        if (scene.generation != sceneGeneration || node.generation != generation ||
            node.kind != KIND_IMAGE || node.imageUrl != url
        ) return false
        // A torn delta cleared the entire node pool, including surviving input tokens.
        if (recovering) token = node.inputIdentity()
        return node.inputToken === token
    }
}

/** A resize can replace a pending outcome, but cannot reopen a delivered mount. */
internal class ImageRequest(val mount: ImageMount, val key: ImageCacheKey?) {
    val kind = AtomicInteger()
    var deferred = false
    fun current() = mount.request === this
}

/** Workers claim a single completion per request. The UI owns the displayed targets. */
internal class ImageResults(
    private val scene: SceneState,
    private val post: (Long, ImageRequest, (Boolean) -> Unit) -> Unit,
) {
    private val active = HashMap<Int, ImageMount>()
    private val ready = ConcurrentLinkedQueue<ImageRequest>()
    private var posting = false
    private var recovering = false

    fun suspendDelivery() {
        recovering = true
    }

    /** Returns whether results held during a recovery are ready to deliver. */
    fun beginScene(): Boolean {
        // Covered routes and closed dialogs keep their mounts but leave the demand list.
        active.values.removeAll {
            it.demanded = false
            val retired = !it.current(scene, recovering)
            if (retired) it.request = null
            retired
        }
        val recovered = recovering
        recovering = false
        return recovered && ready.isNotEmpty()
    }

    fun demand(spec: ImageDemandSpec, key: ImageCacheKey?): Boolean {
        spec.request = null
        val node = scene.nodes[spec.nodeId] ?: return false
        if (node.kind != KIND_IMAGE || node.imageUrl != spec.url) return false
        val mount = active.getOrPut(node.id) { ImageMount(node, scene.generation) }
        mount.demanded = true
        if (mount.delivered) return false
        val request = mount.request?.takeIf { it.key == key } ?: ImageRequest(mount, key).also { mount.request = it }
        spec.request = request
        if (!request.deferred || mount.blocked(scene)) return false
        request.deferred = false
        ready.add(request)
        return true
    }

    fun complete(request: ImageRequest, loaded: Boolean): Boolean {
        // Repeated misses keep the queued error until a retry decodes the same bitmap.
        val first = if (loaded) {
            request.kind.getAndSet(IMAGE_LOAD) == 0
        } else {
            request.kind.compareAndSet(0, IMAGE_ERROR)
        }
        if (first) ready.add(request)
        return first
    }

    fun flush() {
        if (posting || recovering) return
        while (true) {
            val request = ready.peek() ?: return
            val mount = request.mount
            if (!request.current() || mount.delivered || !mount.current(scene)) {
                ready.remove()
                continue
            }
            // Hold this outcome without blocking its siblings.
            if (mount.blocked(scene)) {
                request.deferred = true
                ready.remove()
                continue
            }
            posting = true
            post(scene.revision, request) { retry ->
                if (!retry) {
                    mount.delivered = true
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

    internal fun beginTargets() = results?.beginScene() == true
    internal fun demandTarget(spec: ImageDemandSpec, key: ImageCacheKey?) = results?.demand(spec, key) == true
    internal fun flushTargets() = results?.flush()

    internal fun reportCached(spec: ImageDemandSpec?, loaded: Boolean): Boolean {
        val request = spec?.request ?: return false
        return results?.complete(request, loaded) == true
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
        var queued = false
        for (request in targets.values) {
            if (results.complete(request, request.key in decoded)) queued = true
        }
        return queued
    }
}
