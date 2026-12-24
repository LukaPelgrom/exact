package exact.android.images

import android.content.ComponentCallbacks2
import android.content.Context
import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.os.Build
import android.os.SystemClock
import android.util.LruCache
import exact.android.FIT_NONE
import exact.android.HTTP_PRIORITY_HIGH
import exact.android.HTTP_PRIORITY_LOW
import exact.android.HTTP_PRIORITY_NORMAL
import exact.android.HttpCallHandle
import exact.android.HttpTransport
import exact.android.IMAGE_BODY_CEILING_BYTES
import exact.android.IMAGE_EVENTS
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.PriorityBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.ceil

data class ImageCacheKey(
    val url: String,
    val bucketW: Int,
    val bucketH: Int,
    val fit: Int,
)

data class ImageDemandSpec(
    val url: String,
    val widthPx: Int,
    val heightPx: Int,
    val fit: Int,
    val priority: Int,
) : ImageSizeTarget()

/**
 * Prioritized, decoupled Android image pipeline with size-bucketed RAM LRU, `onTrimMemory`
 * eviction, scene-commit prefetch, per-URL cancellation, persistent `ImageDiskCache`, and
 * safe `ImageDecoder` (`ALLOCATOR_SOFTWARE` + `MEMORY_SIZE_POLICY_LOW_RAM`) (`LLP 1240.003` D3).
 */
class ImageStore(
    context: Context,
    private val assets: AssetManager,
    private val transport: HttpTransport,
    private val address: (String) -> String,
    private val onBatchReady: () -> Unit,
) : ImageSizeHost() {
    private val maxRamBytes = (Runtime.getRuntime().maxMemory() / 8L)
        .coerceIn(12L * 1024L * 1024L, 32L * 1024L * 1024L)
        .toInt()
    // The canvas draws from the LRU. A no-store entry belongs only to its live scene.
    private val noStoreKeys = HashSet<ImageCacheKey>()
    private val cache = object : LruCache<ImageCacheKey, Decoded>(maxRamBytes) {
        override fun sizeOf(key: ImageCacheKey, value: Decoded): Int = value.bitmap.allocationByteCount
        override fun entryRemoved(evicted: Boolean, key: ImageCacheKey, oldValue: Decoded, newValue: Decoded?) {
            if (evicted) noStoreKeys.remove(key)
        }
    }
    private val diskCache = ImageDiskCache(context.cacheDir)
    private val appImages = AppImages<ImageCacheKey, Decoded>(
        AppFiles.forApp(context.filesDir, context.cacheDir),
    ) { it.url }
    private val deliveredInSession = ConcurrentHashMap.newKeySet<String>()
    private val failures = FailureHistory()
    private val pendingUrls = ConcurrentLinkedQueue<String>()
    private val notifyScheduled = AtomicBoolean(false)
    private val seqGen = AtomicLong(0L)
    private val shutdown = AtomicBoolean(false)
    private val poolLock = Any()

    internal class Flight(
        val url: String,
        val demands: LinkedHashMap<ImageCacheKey, Int> = LinkedHashMap(),
        @Volatile var handle: HttpCallHandle? = null,
        @Volatile var cancelled: Boolean = false,
        var completed: Boolean = false,
    ) : FlightTargets() {
        /** Attach a demand if this flight is still open; returns false once cancelled or completed. */
        fun addDemand(key: ImageCacheKey, priority: Int, spec: ImageDemandSpec? = null): Boolean = synchronized(this) {
            if (cancelled || completed) return false
            if (IMAGE_EVENTS) listen(spec)
            val prev = demands[key]
            demands[key] = if (prev != null) maxOf(prev, priority) else priority
            true
        }

        /** Claim the next pending demand not yet in [processed], or mark the flight completed when drained. */
        fun nextUnprocessedOrComplete(processed: Set<ImageCacheKey>): ImageCacheKey? = synchronized(this) {
            if (cancelled) {
                completed = true
                return null
            }
            for (k in demands.keys) {
                if (!processed.contains(k)) return k
            }
            completed = true
            null
        }

        /** Install network handle atomically; cancels it immediately if flight was already cancelled. */
        fun installHandle(newHandle: HttpCallHandle): Boolean {
            val cancelNow = synchronized(this) {
                if (cancelled || completed) {
                    true
                } else {
                    handle = newHandle
                    false
                }
            }
            if (cancelNow) {
                try {
                    newHandle.cancel()
                } catch (_: Throwable) {
                }
                return false
            }
            return true
        }

        /** Cancel flight and return any installed handle to cancel outside the lock. */
        fun cancel(): HttpCallHandle? = synchronized(this) {
            cancelled = true
            val h = handle
            handle = null
            h
        }
    }

    private val flights = ConcurrentHashMap<String, Flight>()
    private val revalidations = ConcurrentHashMap<Long, HttpCallHandle>()

    private class DecodeTask(
        val priority: Int,
        val seq: Long,
        val block: () -> Unit,
    ) : Runnable, Comparable<DecodeTask> {
        override fun run() = block()
        override fun compareTo(other: DecodeTask): Int {
            val p = other.priority.compareTo(priority)
            return if (p != 0) p else other.seq.compareTo(seq) // LIFO within equal priority
        }
    }

    private val decodeWorkers = (Runtime.getRuntime().availableProcessors() / 2).coerceIn(2, 4)
    private val decodePool = ThreadPoolExecutor(
        decodeWorkers,
        decodeWorkers,
        30L,
        TimeUnit.SECONDS,
        PriorityBlockingQueue(),
    ) { r ->
        Thread(r, "ExactImageDecode").apply { isDaemon = true }
    }.apply {
        allowCoreThreadTimeOut(true)
    }
    private val lookupPool = ThreadPoolExecutor(
        4,
        4,
        15L,
        TimeUnit.SECONDS,
        PriorityBlockingQueue(),
    ) { r ->
        Thread(r, "ExactImgLookup").apply { isDaemon = true }
    }.apply {
        allowCoreThreadTimeOut(true)
    }

    private val acceptHeader: String = if (Build.VERSION.SDK_INT >= 31) {
        "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8"
    } else {
        "image/webp,image/png,image/jpeg,*/*;q=0.8"
    }

    fun drainReadyUrls(out: MutableList<String>) {
        notifyScheduled.set(false)
        while (true) {
            val url = pendingUrls.poll() ?: break
            out.add(url)
        }
        if (IMAGE_SIZES && !shutdown.get()) sizes?.flush()
        if (IMAGE_EVENTS && !shutdown.get()) flushTargets()
    }

    private fun scheduleBatch() {
        if (notifyScheduled.compareAndSet(false, true)) onBatchReady()
    }

    fun onTrimMemory(level: Int) = synchronized(cache) {
        when {
            level >= ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN ||
                level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL -> cache.evictAll()
            level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW -> cache.trimToSize(maxRamBytes / 2)
            else -> Unit
        }
    }

    /** Trigger prefetch/fetches directly from committed scene delta nodes and cancel retired URLs. */
    fun syncSceneNodes(liveSpecs: List<ImageDemandSpec>) {
        if (shutdown.get()) return
        if (IMAGE_EVENTS && beginTargets()) scheduleBatch()
        val liveUrls = liveSpecs.mapTo(HashSet(liveSpecs.size)) { it.url }
        val it = flights.entries.iterator()
        while (it.hasNext()) {
            val (url, flight) = it.next()
            if (!liveUrls.contains(url)) {
                it.remove()
                flight.cancel()?.cancel()
            }
        }
        synchronized(cache) {
            noStoreKeys.removeAll { key ->
                if (key.url in liveUrls) return@removeAll false
                cache.remove(key)
                true
            }
        }
        // A file missing on the previous mount may be present for this one.
        appImages.sync(liveUrls)
        if (IMAGE_SIZES) sizes?.beginScene(liveUrls)
        for (spec in liveSpecs) {
            if (spec.url.isEmpty()) continue
            val key = if (spec.url.startsWith("exact-vec:")) {
                null
            } else {
                cacheKey(spec.url, spec.widthPx, spec.heightPx, spec.fit)
            }
            if (IMAGE_EVENTS && demandTarget(spec, key)) scheduleBatch()
            if (key == null) {
                if (IMAGE_EVENTS && reportCached(spec, true)) scheduleBatch()
                continue
            }
            if (IMAGE_SIZES && spec.measureId != 0) sizes?.demand(spec.measureId, key)
            requestIfNeeded(key, spec.priority, spec)
        }
        if (IMAGE_SIZES && sizes?.endScene() == true) scheduleBatch()
    }

    /** Non-blocking draw-time lookup (falls back to triggering a load only on dynamic size changes). */
    fun getOrFetch(url: String, reqWidthPx: Int, reqHeightPx: Int, fit: Int = 0): Bitmap? {
        val key = cacheKey(url, reqWidthPx, reqHeightPx, fit)
        (if (url.startsWith("app:/")) appImages[key] else cache.get(key))?.let { return it.bitmap }
        requestIfNeeded(key, HTTP_PRIORITY_HIGH, null)
        return null
    }

    private fun requestIfNeeded(key: ImageCacheKey, priority: Int, spec: ImageDemandSpec?) {
        val url = key.url
        val isHttp = url.startsWith("http://") || url.startsWith("https://")
        val appFile = url.startsWith("app:/")
        val assetPath = if (isHttp || appFile) null else bundledAssetPath(url)
        val flight: Flight
        while (true) {
            if (shutdown.get()) return
            // Only the UI starts flights. Observe the flight before reading its results
            // so a worker finishing during this lookup forces a fresh check below.
            val existing = flights[url]
            if (appFile && !appImages.wanted(key)) {
                val hit = appImages[key]
                if (IMAGE_SIZES && hit != null) sizes?.decoded(key, hit)
                if (IMAGE_EVENTS && reportCached(spec, hit != null)) scheduleBatch()
                return
            }
            val hit = if (appFile) null else cache.get(key)
            if (IMAGE_SIZES && hit != null) sizes?.decoded(key, hit)
            val failed = !appFile && hit == null &&
                ((!isHttp && assetPath == null) || failures.suppressed(key, SystemClock.uptimeMillis()))
            if (hit != null || failed) {
                if (IMAGE_EVENTS && reportCached(spec, hit != null)) scheduleBatch()
                return
            }
            if (existing != null) {
                if (existing.addDemand(key, priority, spec)) return
                flights.remove(url, existing)
                continue
            }
            val candidate = Flight(url)
            candidate.addDemand(key, priority, spec)
            if (flights.putIfAbsent(url, candidate) == null) {
                flight = candidate
                break
            }
        }

        if (appFile || assetPath != null) {
            if (!enqueueDecode(priority) {
                    try {
                        if (appFile) {
                            loadAppImages(flight)
                        } else if (!flight.cancelled && !shutdown.get()) {
                            decodeAndDeliverAll(flight, null, assetPath, null, null)
                        }
                    } finally {
                        flight.cancel()
                        flights.remove(url, flight)
                    }
                }
            ) {
                flight.cancel()
                flights.remove(url, flight)
            }
            return
        }

        // Check persistent encoded disk cache on a dedicated lookup pool so CPU image decodes
        // never head-of-line block dispatching network fetches for cache misses!
        if (!enqueueLookup(priority) {
                if (flight.cancelled || shutdown.get()) {
                    flight.cancel()
                    flights.remove(url, flight)
                    return@enqueueLookup
                }
                val diskEntry = diskCache.get(url)
                if (diskEntry != null) {
                    val now = System.currentTimeMillis()
                    val state = diskCache.freshness(diskEntry.meta, now, deliveredInSession.contains(url))
                    when (state) {
                        ImageDiskCache.Freshness.FRESH -> {
                            if (!enqueueDecode(priority) {
                                    try {
                                        if (!flight.cancelled && !shutdown.get()) {
                                            decodeAndDeliverAll(flight, diskEntry.bytes, null, null, null)
                                        }
                                    } finally {
                                        flight.cancel()
                                        flights.remove(url, flight)
                                    }
                                }
                            ) {
                                flight.cancel()
                                flights.remove(url, flight)
                            }
                            return@enqueueLookup
                        }
                        ImageDiskCache.Freshness.STALE_WHILE_REVALIDATE -> {
                            if (!enqueueDecode(priority) {
                                    try {
                                        if (!flight.cancelled && !shutdown.get()) {
                                            decodeAndDeliverAll(flight, diskEntry.bytes, null, null, null)
                                        }
                                    } finally {
                                        flight.cancel()
                                        flights.remove(url, flight)
                                    }
                                }
                            ) {
                                flight.cancel()
                                flights.remove(url, flight)
                            }
                            revalidateBackground(url, diskEntry)
                            return@enqueueLookup
                        }
                        ImageDiskCache.Freshness.REVALIDATE -> {
                            startNetworkFetch(flight, priority, diskEntry)
                            return@enqueueLookup
                        }
                        ImageDiskCache.Freshness.EXPIRED -> {}
                    }
                }
                startNetworkFetch(flight, priority, null)
            }
        ) {
            flight.cancel()
            flights.remove(url, flight)
        }
    }

    private fun failFetch(flight: Flight, status: Int) {
        val notify = synchronized(flight) {
            if (flight.cancelled || shutdown.get() || flights[flight.url] !== flight) return
            failures.transport(flight.url, status, SystemClock.uptimeMillis())
            val completed = IMAGE_EVENTS && finishFlight(flight)
            flight.cancel()
            completed
        }
        flights.remove(flight.url, flight)
        if (notify) scheduleBatch()
    }

    private fun startNetworkFetch(flight: Flight, priority: Int, revalidating: ImageDiskCache.CachedEntry?) {
        if (flight.cancelled || shutdown.get()) {
            flight.cancel()
            flights.remove(flight.url, flight)
            return
        }
        val headers = ArrayList<Pair<String, String>>(3)
        headers.add("Accept" to acceptHeader)
        if (revalidating != null) {
            revalidating.meta.etag?.let { headers.add("If-None-Match" to it) }
            revalidating.meta.lastModified?.let { headers.add("If-Modified-Since" to it) }
        }
        val handle = try {
            transport.execute(
                id = 0L,
                method = "GET",
                url = address(flight.url),
                headers = headers,
                body = ByteArray(0),
                maxBytes = IMAGE_BODY_CEILING_BYTES,
                priority = priority,
            ) { reply ->
                if (flight.cancelled || shutdown.get()) {
                    flight.cancel()
                    flights.remove(flight.url, flight)
                    return@execute
                }
                if (reply.status == 304 && revalidating != null) {
                    diskCache.refreshMetadataAsync(flight.url, revalidating, reply.headers)
                    if (!enqueueDecode(priority) {
                            try {
                                if (!flight.cancelled && !shutdown.get()) {
                                    decodeAndDeliverAll(flight, revalidating.bytes, null, reply.headers, null)
                                }
                            } finally {
                                flight.cancel()
                                flights.remove(flight.url, flight)
                            }
                        }
                    ) {
                        flight.cancel()
                        flights.remove(flight.url, flight)
                    }
                    return@execute
                }
                val bytes = reply.body
                if (!reply.ok || bytes == null || bytes.isEmpty() || reply.status !in 200..299) {
                    failFetch(flight, reply.status)
                    return@execute
                }
                if (!enqueueDecode(priority) {
                        try {
                            if (!flight.cancelled && !shutdown.get()) {
                                decodeAndDeliverAll(flight, bytes, null, reply.headers, flight.url)
                            }
                        } finally {
                            flight.cancel()
                            flights.remove(flight.url, flight)
                        }
                    }
                ) {
                    flight.cancel()
                    flights.remove(flight.url, flight)
                }
            }
        } catch (_: Throwable) {
            failFetch(flight, 0)
            return
        }
        if (!flight.installHandle(handle)) {
            flights.remove(flight.url, flight)
        }
    }

    private fun revalidateBackground(url: String, existing: ImageDiskCache.CachedEntry) {
        if (shutdown.get()) return
        val headers = ArrayList<Pair<String, String>>(3)
        headers.add("Accept" to acceptHeader)
        existing.meta.etag?.let { headers.add("If-None-Match" to it) }
        existing.meta.lastModified?.let { headers.add("If-Modified-Since" to it) }
        val revalId = seqGen.incrementAndGet()
        val done = AtomicBoolean(false)
        val handle = try {
            transport.execute(
                id = 0L,
                method = "GET",
                url = address(url),
                headers = headers,
                body = ByteArray(0),
                maxBytes = IMAGE_BODY_CEILING_BYTES,
                priority = HTTP_PRIORITY_LOW,
            ) { reply ->
                done.set(true)
                revalidations.remove(revalId)
                if (shutdown.get()) return@execute
                if (reply.status == 304) {
                    diskCache.refreshMetadataAsync(url, existing, reply.headers)
                } else if (reply.ok && reply.status in 200..299 && reply.body != null && reply.body.isNotEmpty()) {
                    enqueueDecode(HTTP_PRIORITY_LOW) {
                        if (shutdown.get()) return@enqueueDecode
                        val probe = decodeBitmap(reply.body, null, 64, 64, 0)
                        if (probe != null && !shutdown.get()) {
                            diskCache.storeAsync(url, reply.headers, reply.body)
                        }
                    }
                }
            }
        } catch (_: Throwable) {
            return
        }
        if (shutdown.get()) {
            try {
                handle.cancel()
            } catch (_: Throwable) {
            }
            return
        }
        if (!done.get()) {
            revalidations[revalId] = handle
            if (shutdown.get() || done.get()) {
                revalidations.remove(revalId, handle)
                if (shutdown.get()) {
                    try {
                        handle.cancel()
                    } catch (_: Throwable) {
                    }
                }
            }
        }
    }

    /** Reads an app file afresh for each demanded size. */
    private fun loadAppImages(flight: Flight) {
        val processed = HashSet<ImageCacheKey>(4)
        var loaded = false
        while (true) {
            val key = flight.nextUnprocessedOrComplete(processed) ?: break
            processed.add(key)
            if (flight.cancelled || shutdown.get()) return
            val decoded = appImages.load(key, IMAGE_BODY_CEILING_BYTES, { !flight.cancelled }) { bytes ->
                decodeBitmap(bytes, null, key.bucketW, key.bucketH, key.fit)?.also { it.bitmap.prepareToDraw() }
            }
            if (decoded) {
                if (IMAGE_SIZES) appImages[key]?.let { sizes?.decoded(key, it) }
                if (IMAGE_EVENTS) flight.decoded(key)
                loaded = true
            }
        }
        if (flight.cancelled || shutdown.get()) return
        deliverResults(flight, loaded)
    }

    private fun decodeAndDeliverAll(
        flight: Flight,
        bytes: ByteArray?,
        assetPath: String?,
        headers: List<Pair<String, String>>?,
        storeUrl: String?,
    ) {
        val processed = HashSet<ImageCacheKey>(4)
        val noStore = headers != null && ImageDiskCache.noStore(headers)
        var anyDecoded = false
        while (true) {
            val key = flight.nextUnprocessedOrComplete(processed) ?: break
            processed.add(key)
            if (flight.cancelled || shutdown.get()) return
            val hit = cache.get(key)
            val bmp = hit ?: decodeBitmap(bytes, assetPath, key.bucketW, key.bucketH, key.fit)
                ?.also { it.bitmap.prepareToDraw() }
            // Publish each outcome before the flight can close, including misses
            // when another size in this download succeeds.
            synchronized(flight) {
                if (flight.cancelled || shutdown.get() || flights[flight.url] !== flight) return
                failures.decoded(key, bmp != null, assetPath != null, SystemClock.uptimeMillis())
                if (bmp != null) {
                    if (hit == null) synchronized(cache) {
                        if (noStore) noStoreKeys.add(key) else noStoreKeys.remove(key)
                        cache.put(key, bmp)
                    }
                    if (IMAGE_SIZES) sizes?.decoded(key, bmp)
                    if (IMAGE_EVENTS) flight.decoded(key)
                    anyDecoded = true
                }
            }
        }
        if (flight.cancelled || shutdown.get()) return
        if (anyDecoded) {
            if (!noStore && deliveredInSession.size < 1024) {
                deliveredInSession.add(flight.url)
            }
            if (!noStore && bytes != null && headers != null && storeUrl != null) {
                diskCache.storeAsync(storeUrl, headers, bytes)
            }
        }
        deliverResults(flight, anyDecoded)
    }

    private fun deliverResults(flight: Flight, anyDecoded: Boolean) {
        if (anyDecoded) pendingUrls.add(flight.url)
        val completed = IMAGE_EVENTS && finishFlight(flight)
        if (anyDecoded || completed) scheduleBatch()
    }

    private fun decodeBitmap(
        bytes: ByteArray?,
        assetPath: String?,
        bucketW: Int,
        bucketH: Int,
        fit: Int,
    ): Decoded? {
        return try {
            val src = if (assetPath != null) {
                ImageDecoder.createSource(assets, assetPath)
            } else if (bytes != null) {
                ImageDecoder.createSource(ByteBuffer.wrap(bytes))
            } else {
                return null
            }
            decodeImage(src) { decoder, info, _ ->
                // Software allocator keeps GestureController software-canvas rendering safe (LLP 1240.003 D3).
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                decoder.memorySizePolicy = ImageDecoder.MEMORY_POLICY_LOW_RAM
                val nw = info.size.width
                val nh = info.size.height
                if (fit != FIT_NONE && bucketW > 0 && bucketH > 0 && nw > 0 && nh > 0) {
                    val sx = bucketW.toFloat() / nw.toFloat()
                    val sy = bucketH.toFloat() / nh.toFloat()
                    val scale = minOf(1f, maxOf(sx, sy))
                    if (scale < 1f) {
                        val tw = ceil(nw * scale).toInt().coerceAtLeast(1)
                        val th = ceil(nh * scale).toInt().coerceAtLeast(1)
                        decoder.setTargetSize(tw, th)
                    }
                }
            }
        } catch (_: Throwable) {
            null
        }
    }

    private fun enqueueLookup(priority: Int, block: () -> Unit): Boolean {
        synchronized(poolLock) {
            if (shutdown.get() || lookupPool.isShutdown) return false
            return try {
                lookupPool.execute(DecodeTask(priority, seqGen.incrementAndGet(), block))
                true
            } catch (_: RejectedExecutionException) {
                false
            }
        }
    }

    private fun enqueueDecode(priority: Int, block: () -> Unit): Boolean {
        synchronized(poolLock) {
            if (shutdown.get() || decodePool.isShutdown) return false
            return try {
                decodePool.execute(DecodeTask(priority, seqGen.incrementAndGet(), block))
                true
            } catch (_: RejectedExecutionException) {
                false
            }
        }
    }

    private fun cacheKey(url: String, reqWidthPx: Int, reqHeightPx: Int, fit: Int): ImageCacheKey {
        if (fit == FIT_NONE) {
            return ImageCacheKey(url, 0, 0, fit)
        }
        val bw = (reqWidthPx.coerceIn(32, 2048) + 31) and -32
        val bh = (reqHeightPx.coerceIn(32, 2048) + 31) and -32
        val key = ImageCacheKey(url, bw, bh, fit)
        if (IMAGE_SIZES) return sizes?.reuse(key, reqWidthPx, reqHeightPx, cache, appImages) ?: key
        return key
    }

    private fun bundledAssetPath(url: String): String? {
        var path = url
        while (path.startsWith("./")) {
            path = path.removePrefix("./")
        }
        val stripped = path.removePrefix("assets/")
        if (stripped == path || stripped.isEmpty() || stripped.startsWith("/") || stripped.contains('\\')) {
            return null
        }
        val parts = stripped.split('/')
        if (parts.any { it.isEmpty() || it == "." || it == ".." || it.startsWith('.') }) return null
        return "app_assets/$stripped"
    }

    fun shutdown() {
        synchronized(poolLock) {
            if (!shutdown.compareAndSet(false, true)) return
            lookupPool.shutdownNow()
            decodePool.shutdownNow()
        }
        val entries = flights.entries.toList()
        for ((url, f) in entries) {
            flights.remove(url, f)
            f.cancel()?.cancel()
        }
        val revals = revalidations.entries.toList()
        for ((id, handle) in revals) {
            revalidations.remove(id, handle)
            try {
                handle.cancel()
            } catch (_: Throwable) {
            }
        }
        diskCache.shutdown()
        synchronized(cache) { cache.evictAll() }
        failures.clear()
        deliveredInSession.clear()
    }

    internal class FailureHistory {
        private class Backoff(val attempts: Int, val retryAt: Long)

        private class Recent<K> : LinkedHashMap<K, Backoff>(16, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<K, Backoff>?) = size > 1024
        }

        private val sources = Recent<String>()
        private val bitmaps = Recent<ImageCacheKey>()

        @Synchronized
        fun suppressed(key: ImageCacheKey, now: Long): Boolean =
            (sources[key.url]?.retryAt ?: 0L) > now || (bitmaps[key]?.retryAt ?: 0L) > now

        @Synchronized
        fun transport(url: String, status: Int, now: Long) {
            val permanent = status in 400..499 && status != 408 && status != 422 && status != 429
            sources[url] = backoff(sources[url], permanent, now)
        }

        @Synchronized
        fun decoded(key: ImageCacheKey, loaded: Boolean, asset: Boolean, now: Long) {
            sources.remove(key.url)
            if (loaded) {
                bitmaps.remove(key)
            } else {
                bitmaps[key] = backoff(bitmaps[key], asset, now)
            }
        }

        private fun backoff(previous: Backoff?, permanent: Boolean, now: Long): Backoff {
            if (permanent) return Backoff(1, Long.MAX_VALUE)
            val attempts = ((previous?.attempts ?: 0) + 1).coerceAtMost(5)
            val delay = (5_000L shl (attempts - 1)).coerceAtMost(60_000L)
            return Backoff(attempts, now + delay)
        }

        @Synchronized
        fun clear() {
            sources.clear()
            bitmaps.clear()
        }
    }
}
