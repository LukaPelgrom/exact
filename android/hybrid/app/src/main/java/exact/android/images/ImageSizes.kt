package exact.android.images

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.util.LruCache
import android.util.Size
import exact.android.KIND_IMAGE
import exact.android.Native
import exact.android.OwnerGate
import exact.android.SceneState
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ConcurrentHashMap

internal const val IMAGE_SIZES = true
// Bit 6 is a field flag on text inputs. On images it requests the file dimensions.
internal const val FLAG_IMAGE_SIZE = 1 shl 6

internal class Decoded(val bitmap: Bitmap, val natural: Size)

internal fun decodeImage(src: ImageDecoder.Source, configure: ImageDecoder.OnHeaderDecodedListener): Decoded {
    lateinit var natural: Size
    val bitmap = ImageDecoder.decodeBitmap(src) { decoder, info, source ->
        natural = info.size
        configure.onHeaderDecoded(decoder, info, source)
    }
    return Decoded(bitmap, natural)
}

internal data class ImageMeasurement(
    val id: Int,
    val generation: Int,
    val source: String,
    val width: Int,
    val height: Int,
)

private object ImageNative {
    @JvmStatic external fun report(handle: Long, revision: Long, batch: ByteArray): Boolean
}

open class ImageSizeTarget : ImageTarget() {
    internal var measureId = 0
}

open class ImageSizeHost : ImageEventHost() {
    internal var sizes: ImageSizes? = null

    internal fun observeSizes(
        scene: SceneState,
        post: (Long, List<ImageMeasurement>, (Boolean) -> Unit) -> Unit,
    ) {
        sizes = ImageSizes(scene, post)
    }

    internal fun bindImageSizes(
        scene: SceneState,
        owner: OwnerGate,
        handle: () -> Long,
        drain: (() -> Unit) -> Unit,
    ) {
        observeSizes(scene) { revision, measurements, settled ->
            owner.post {
                val h = handle()
                if (h == 0L) return@post
                val busy = Native.hasPendingRevision(h)
                if (!busy) {
                    val sources = measurements.map { it.source.toByteArray() }
                    val bytes = ByteBuffer.allocate(20 * measurements.size + sources.sumOf { it.size })
                        .order(ByteOrder.LITTLE_ENDIAN)
                    measurements.forEachIndexed { i, m ->
                        bytes.putInt(m.id).putInt(m.generation).putInt(m.width).putInt(m.height)
                        bytes.putInt(sources[i].size).put(sources[i])
                    }
                    check(ImageNative.report(h, revision, bytes.array())) { "Invalid image measurements" }
                }
                drain { settled(busy) }
            }
        }
    }
}

internal class ImageSizes(
    private val scene: SceneState,
    private val post: (Long, List<ImageMeasurement>, (Boolean) -> Unit) -> Unit,
) {
    // The worker leaves just the dimensions here. Trimming the bitmap before
    // the next frame must not discard the successful measurement.
    private class Pending {
        @Volatile var natural: Size? = null
    }
    private val pending = ConcurrentHashMap<ImageCacheKey, Pending>()
    private val waiting = HashMap<Int, ImageCacheKey>()
    private val sent = HashMap<Int, ImageMeasurement>()
    private val thumbnails = HashMap<String, ImageCacheKey>()
    private var generation = scene.generation
    private var posting = false

    fun beginScene(live: Set<String>) {
        waiting.clear()
        thumbnails.keys.retainAll(live)
        if (generation != scene.generation) {
            generation = scene.generation
            sent.clear()
        }
        sent.values.removeAll {
            val node = scene.nodes[it.id]
            node?.generation != it.generation || node.kind != KIND_IMAGE
        }
    }

    fun demand(id: Int, key: ImageCacheKey) {
        waiting[id] = key
        pending.computeIfAbsent(key) { Pending() }
    }

    fun endScene(): Boolean {
        retireDelivered()
        return !posting && (sent.keys.any { scene.nodes[it]?.imageUrl == "" } ||
            waiting.values.any { pending[it]?.natural != null })
    }

    private fun retireDelivered() {
        waiting.entries.removeAll { (id, key) ->
            val size = pending[key]?.natural ?: return@removeAll false
            val prior = sent[id] ?: return@removeAll false
            prior.generation == scene.nodes[id]?.generation && prior.source == key.url &&
                prior.width == size.width && prior.height == size.height
        }
        pending.keys.retainAll(waiting.values.toHashSet())
    }

    fun decoded(key: ImageCacheKey, image: Decoded) {
        pending[key]?.natural = image.natural
    }

    fun reuse(
        key: ImageCacheKey,
        widthPx: Int,
        heightPx: Int,
        cache: LruCache<ImageCacheKey, Decoded>,
        files: AppImages<ImageCacheKey, Decoded>,
    ): ImageCacheKey {
        val old = thumbnails[key.url] ?: return key
        if (old == key || old.fit != key.fit) return key
        val hit = (if (old.url.startsWith("app:/")) files[old] else cache.get(old)) ?: return key
        return if (hit.bitmap.width >= minOf(widthPx, hit.natural.width) &&
            hit.bitmap.height >= minOf(heightPx, hit.natural.height)
        ) old else key
    }

    fun flush() {
        if (posting) return
        val batch = ArrayList<ImageMeasurement>()
        for ((id, key) in waiting) {
            val n = scene.nodes[id] ?: continue
            if (n.kind != KIND_IMAGE || n.imageUrl != key.url) continue
            val size = pending[key]?.natural ?: continue
            thumbnails[key.url] = key
            val m = ImageMeasurement(id, n.generation, key.url, size.width, size.height)
            if (sent[id] != m) batch.add(m)
        }
        for ((id, m) in sent) {
            if (scene.nodes[id]?.imageUrl == "") batch.add(ImageMeasurement(id, m.generation, "", 0, 0))
        }
        if (batch.isEmpty()) return
        posting = true
        val captured = generation
        post(scene.revision, batch) { retry ->
            if (!retry && captured == generation) for (m in batch) {
                if (scene.nodes[m.id]?.generation != m.generation) continue
                if (m.source.isEmpty()) sent.remove(m.id) else sent[m.id] = m
            }
            if (!retry) retireDelivered()
            posting = false
            flush()
        }
    }
}
