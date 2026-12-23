package exact.android

import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import java.util.concurrent.CompletableFuture

/** One activity's guard-safe manifest requests and development origin override (LLP 1240.002 D3). */
internal class ExactPreloadCache(private val openAsset: (String) -> InputStream) {
    private data class PreloadKey(
        val method: String,
        val url: String,
        val headers: List<String>,
        val body: ByteBuffer?,
    )

    private val preloads = HashMap<PreloadKey, CompletableFuture<HttpReply>>()
    private var finished = false

    // A build given `--origin FROM=TO` carries the asset; other builds read nothing.
    private val originRewrite: Pair<String, String>? by lazy {
        try {
            val lines = openAsset("exact-origin.txt").use { it.readBytes() }.toString(Charsets.UTF_8).lines()
            if (lines.size >= 2 && lines[0].isNotEmpty()) lines[0] to lines[1] else null
        } catch (_: IOException) {
            null
        }
    }

    fun rewriteOrigin(url: String): String {
        val rewrite = originRewrite ?: return url
        return if (url.startsWith(rewrite.first)) rewrite.second + url.substring(rewrite.first.length) else url
    }

    fun startExlsPreload(
        httpTransport: HttpTransport,
        scheduleIo: (() -> Unit) -> Boolean,
    ): CompletableFuture<Unit> {
        val reserved = CompletableFuture<Unit>()
        val scheduled = try {
            scheduleIo {
                val pending = try {
                    val rows = openAsset("launch.exls").use {
                        ExlsReader.decode(it.readBytes(), allowCleartextHttp = originRewrite != null)
                    }
                    rows.orEmpty().mapNotNull { row -> reserve(row)?.let { row to it } }
                } catch (_: Throwable) {
                    finishLaunch()
                    return@scheduleIo
                } finally {
                    // The owner can claim a row while the backend starts.
                    reserved.complete(Unit)
                }
                for ((row, future) in pending) {
                    if (future.isCancelled) continue
                    try {
                        val handle = httpTransport.execute(
                            id = 0L,
                            method = row.method,
                            url = rewriteOrigin(row.url),
                            headers = row.headers,
                            body = row.body,
                        ) { reply -> future.complete(reply) }
                        future.whenComplete { _, _ -> if (future.isCancelled) handle.cancel() }
                    } catch (_: Throwable) {
                        synchronized(preloads) { preloads.values.remove(future) }
                        future.cancel(false)
                    }
                }
            }
        } catch (_: Throwable) {
            false
        }
        if (!scheduled) reserved.complete(Unit)
        return reserved
    }

    fun take(
        method: String,
        url: String,
        headers: List<Pair<String, String>>,
        body: ByteArray,
    ): CompletableFuture<HttpReply>? = synchronized(preloads) {
        if (preloads.isEmpty()) null else preloads.remove(preloadKey(method, url, headers, body))
    }

    /** The first loader drain claims the launch rows. A later visit must fetch fresh data. */
    fun finishLaunch() {
        val unclaimed = synchronized(preloads) {
            finished = true
            preloads.values.toList().also { preloads.clear() }
        }
        unclaimed.forEach { it.cancel(false) }
    }

    private fun reserve(row: ExlsReader.Row): CompletableFuture<HttpReply>? {
        // An app-supplied backend can change the array after the key enters the map.
        val body = if (row.body.isEmpty()) row.body else row.body.copyOf()
        val key = preloadKey(row.method, row.url, row.headers, body)
        val future = CompletableFuture<HttpReply>()
        synchronized(preloads) {
            if (finished || preloads.putIfAbsent(key, future) != null) return null
        }
        return future
    }

    private fun preloadKey(
        method: String,
        url: String,
        headers: List<Pair<String, String>>,
        body: ByteArray,
    ): PreloadKey = PreloadKey(
        method = method.uppercase(),
        url = url,
        headers = headers.mapNotNull { (k, v) ->
            val lower = k.lowercase()
            if (lower == "if-none-match" || lower == "if-modified-since") null else "$lower:${v.trim()}"
        }.sorted(),
        body = if (body.isEmpty()) null else ByteBuffer.wrap(body),
    )
}
