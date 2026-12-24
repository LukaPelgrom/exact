package exact.android

import android.content.ContextWrapper
import exact.android.images.IMAGE_ERROR
import exact.android.images.IMAGE_LOAD
import exact.android.images.ImageCacheKey
import exact.android.images.ImageRequest
import exact.android.images.ImageResults
import exact.android.images.ImageStore
import java.awt.image.BufferedImage
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import javax.imageio.ImageIO

internal object ImageEventsTest {
    private fun retryDelays() {
        val failures = ImageStore.FailureHistory()
        val small = ImageCacheKey("https://example.invalid/photo", 32, 32, FIT_FILL)
        val large = small.copy(bucketH = 64)
        failures.decoded(small, loaded = false, asset = false, now = 0)
        failures.decoded(large, loaded = true, asset = false, now = 0)
        check(!failures.suppressed(large, 1))
        check(failures.suppressed(small, 4999) && !failures.suppressed(small, 5000))
        failures.decoded(small, loaded = false, asset = false, now = 5000)
        check(failures.suppressed(small, 14999) && !failures.suppressed(small, 15000))
        failures.decoded(small, loaded = true, asset = false, now = 15000)
        failures.decoded(small, loaded = false, asset = false, now = 15001)
        check(!failures.suppressed(small, 20001)) { "Recovery must reset the delay" }

        failures.transport(small.url, 503, 20001)
        check(failures.suppressed(large, 25000) && !failures.suppressed(small, 25001))
        failures.decoded(large, loaded = false, asset = false, now = 25001)
        failures.transport(small.url, 422, 25002)
        check(!failures.suppressed(large, 30002)) { "A successful fetch resets transport backoff" }
        failures.transport(small.url, 404, 30002)
        check(failures.suppressed(large, 1_000_000))
    }

    private fun evictOldFailures() {
        val failures = ImageStore.FailureHistory()
        fun asset(i: Int) = ImageCacheKey("assets/$i.png", 32, 32, FIT_COVER)
        fun remote(i: Int) = asset(i).copy(url = "https://example.invalid/$i")
        fun fail(i: Int) {
            failures.decoded(asset(i), loaded = false, asset = true, now = 0)
            failures.transport(remote(i).url, 404, 0)
        }
        fun expect(i: Int, suppressed: Boolean) {
            check(failures.suppressed(asset(i), 1_000_000) == suppressed) { "asset $i" }
            check(failures.suppressed(remote(i), 1_000_000) == suppressed) { "source $i" }
        }
        repeat(1024, ::fail)
        expect(0, true)
        fail(1024)
        expect(1024, true)
        expect(0, true)
        expect(1, false)
        failures.clear()
        expect(1024, false)
    }

    fun run() {
        retryDelays()
        evictOldFailures()
        val root = Files.createTempDirectory("image-events").toFile()
        val context = object : ContextWrapper(null) {
            override fun getCacheDir(): File = root
            override fun getFilesDir(): File = File(root, "files")
        }
        val assets = File(root, "app_assets").apply { mkdir() }
        File(assets, "broken.png").writeText("broken")
        ImageIO.write(BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB), "png", File(assets, "good.png"))
        val replies = LinkedBlockingQueue<(HttpReply) -> Unit>()
        val transport = HttpTransport(object : HttpBackend {
            override fun execute(
                method: String,
                url: String,
                headers: List<Pair<String, String>>,
                body: ByteArray,
                maxBytes: Int,
                priority: Int,
                onDone: (HttpReply) -> Unit,
            ): HttpCallHandle {
                if (url.endsWith("offline.png")) throw java.io.IOException("offline")
                replies.add { reply ->
                    check(priority == HTTP_PRIORITY_HIGH) { "viewport image priority $priority for $url" }
                    onDone(reply)
                }
                return object : HttpCallHandle {
                    override fun cancel() {}
                }
            }
        }, false)
        val ready = LinkedBlockingQueue<Unit>()
        val store = ImageStore(context, context.assets, transport, { it }) { ready.add(Unit) }
        try {
            val scene = SceneState()
            val delivered = ArrayList<String>()
            val pending = ArrayDeque<(Boolean) -> Unit>()
            lateinit var queued: ImageRequest
            store.results = ImageResults(scene) { rev, request, settle ->
                queued = request
                val mount = request.mount
                delivered.add("$rev/${mount.id}/${mount.generation}/${request.kind.get()}")
                pending.addLast(settle)
            }
            fun show(
                vararg nodes: Pair<Int, String>,
                generation: Int = 1,
                transparentParent: Boolean = false,
                renewed: Int? = null,
                width: Float = 32f,
                fit: Int = FIT_FILL,
            ) {
                val buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN)
                buf.putLong(scene.revision + 1).putInt(1).put(1)
                buf.putInt(nodes.size)
                for ((id, _) in nodes) buf.putInt(id)
                buf.putInt(0) // removals
                if (renewed == null) buf.putInt(0) else buf.putInt(1).putInt(renewed)
                buf.putInt(nodes.size)
                for ((id, url) in nodes) {
                    buf.putInt(id).put((MASK_GEOM or MASK_META_STR).toByte())
                    buf.putInt(generation).put(KIND_IMAGE.toByte()).put(0).putInt(0).putInt(0)
                    buf.putFloat(0f).putFloat(0f).putFloat(width).putFloat(32f).put(0)
                    val source = url.toByteArray()
                    buf.putInt(0).putInt(0).putInt(source.size).put(source).putInt(0).put(0)
                }
                repeat(4) { buf.putInt(0) } // gesture and reorder tables
                scene.applyDelta(buf.array().copyOf(buf.position()))
                for ((id, _) in nodes) scene.nodes.getValue(id).objectFit = fit
                if (transparentParent) {
                    scene.nodes[4] = SceneNode(4).apply { opacity = 0f }
                    scene.nodes.getValue(1).parentId = 4
                }
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            }
            fun drain() {
                check(ready.poll(5, TimeUnit.SECONDS) != null) { "no terminal image result at revision ${scene.revision}" }
                store.drainReadyUrls(ArrayList())
            }
            fun expect(expected: String, retry: Boolean = false) {
                check(delivered.singleOrNull() == expected) { "expected $expected, got $delivered" }
                delivered.clear()
                pending.removeFirst()(retry)
            }

            val missing = 1 to "assets/missing.png"
            val broken = 1 to "assets/broken.png"
            val good = 1 to "assets/good.png"
            show(missing)
            drain()
            expect("1/1/1/$IMAGE_ERROR")
            show(missing)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty())
            show(broken)
            drain()
            expect("3/1/1/$IMAGE_ERROR")
            show(good)
            drain()
            expect("4/1/1/$IMAGE_LOAD")
            show(1 to "https://example.invalid/offline.png")
            drain()
            expect("5/1/1/$IMAGE_ERROR")

            // Cached outcomes for the same node are queued before the next frame.
            show(missing)
            show(good)
            drain()
            expect("7/1/1/$IMAGE_LOAD")
            show(missing)
            show()
            drain()
            check(delivered.isEmpty())
            show(broken)
            show(broken, generation = 2)
            drain()
            expect("11/1/2/$IMAGE_ERROR")

            // The first handler can retire the second target before the owner settles.
            show(missing, 2 to missing.second)
            drain()
            show(missing, 2 to good.second)
            expect("12/1/1/$IMAGE_ERROR")
            drain()
            expect("13/2/1/$IMAGE_LOAD", retry = true)
            expect("13/2/1/$IMAGE_LOAD")

            // The second node keeps the shared HTTP flight alive after the first changes source.
            val remote = "https://example.invalid/shared.png"
            show(1 to remote, 2 to remote)
            val reply = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            show(good, 2 to remote)
            reply(HttpReply(404, emptyList(), null))
            drain()
            expect("15/1/1/$IMAGE_LOAD")
            expect("15/2/1/$IMAGE_ERROR")

            show(1 to "symbol:unavailable")
            drain()
            expect("16/1/1/$IMAGE_ERROR")
            show(1 to "exact-vec:0,0,24,24,1:M0,0;L1,1;Z;")
            drain()
            expect("17/1/1/$IMAGE_LOAD")

            // A covered route cannot accept the cached failure. Its sibling can still load.
            fun cover(covered: Boolean) {
                scene.revision++
                scene.nodes[3] = SceneNode(3).apply { flags = if (covered) FLAG_COVERED else 0 }
                scene.nodes.getValue(1).parentId = 3
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            }
            show(missing, 2 to good.second)
            cover(true)
            drain()
            expect("19/2/1/$IMAGE_LOAD")
            check(delivered.isEmpty()) { "covered image posted $delivered" }
            cover(false)
            drain()
            expect("20/1/1/$IMAGE_ERROR")
            cover(true)
            cover(false)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty()) { "an accepted result was replayed" }

            // Both listeners share a response while the first is temporarily inert.
            val shared = "https://example.invalid/inert.png"
            show(1 to shared, 2 to shared)
            val finish = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            scene.nodes.getValue(1).inert = true
            finish(HttpReply(404, emptyList(), null))
            drain()
            expect("23/2/1/$IMAGE_ERROR")
            check(delivered.isEmpty())
            scene.nodes.getValue(1).inert = false
            scene.revision++
            syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            drain()
            expect("24/1/1/$IMAGE_ERROR")

            // A publication can disable the target before the owner retries its result.
            show(good)
            drain()
            scene.nodes.getValue(1).flags = FLAG_DISABLED
            scene.revision++
            syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            expect("25/1/1/$IMAGE_LOAD", retry = true)
            check(delivered.isEmpty()) { "disabled image retried $delivered" }
            show(good)
            drain()
            expect("27/1/1/$IMAGE_LOAD")

            show(missing)
            cover(true)
            drain()
            check(delivered.isEmpty())
            show(good)
            drain()
            expect("30/1/1/$IMAGE_LOAD")

            val data = File(context.filesDir, "data").apply { mkdirs() }
            val png = File(assets, "good.png")
            png.copyTo(File(data, "held.png"))
            val held = "app:/data/held.png"
            show(1 to held)
            drain()
            expect("31/1/1/$IMAGE_LOAD")
            show(1 to held, 2 to held)
            drain()
            expect("32/2/1/$IMAGE_LOAD")

            val late = 1 to "app:/data/late.png"
            show(late)
            drain()
            expect("33/1/1/$IMAGE_ERROR")
            png.copyTo(File(data, "late.png"))
            show(late, generation = 2)
            drain()
            expect("34/1/2/$IMAGE_LOAD")
            File(root, "cache").mkdirs()
            File(root, "cache/held.png").writeText("broken")
            show(1 to "app:/cache/held.png")
            drain()
            expect("35/1/1/$IMAGE_ERROR")

            // The handler can be what makes a transparent parent visible.
            png.copyTo(File(assets, "faded.png"))
            fun reveal() {
                scene.nodes.getValue(4).opacity = 1f
                scene.revision++
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
                store.drainReadyUrls(ArrayList())
                check(delivered.isEmpty()) { "revealed image re-posted $delivered" }
            }
            show(1 to "assets/faded.png", transparentParent = true)
            drain()
            expect("36/1/1/$IMAGE_LOAD")
            reveal()
            show(1 to "https://example.invalid/faded.png", transparentParent = true)
            val fail = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            fail(HttpReply(404, emptyList(), null))
            drain()
            expect("38/1/1/$IMAGE_ERROR")
            reveal()

            // Closing a dialog leaves its nodes mounted. A sibling still needs the same download.
            fun dialog(open: Boolean) {
                scene.revision++
                scene.nodes[3] = SceneNode(3).apply { flags = FLAG_DIALOG_ROOT }
                scene.nodes.getValue(1).parentId = 3
                syncSceneImageDemands(scene, store, 1f, 100f, 100f) { it == 3 && open }
            }
            val photo = "https://example.invalid/photo.png"
            show(1 to photo, 2 to photo)
            val respond = checkNotNull(replies.poll(5, TimeUnit.SECONDS))
            dialog(true)
            dialog(false)
            respond(HttpReply(200, listOf("Cache-Control" to "no-store"), png.readBytes()))
            drain()
            expect("42/2/1/$IMAGE_LOAD")
            check(delivered.isEmpty()) { "closed dialog received $delivered" }
            dialog(true)
            drain()
            expect("43/1/1/$IMAGE_LOAD")

            // Only the second A can report, behind the sibling queued during B.
            show(good)
            show(missing, 2 to missing.second)
            show(good, 2 to missing.second)
            drain()
            expect("46/2/1/$IMAGE_ERROR")
            expect("46/1/1/$IMAGE_LOAD")

            show(1 to ":exact-vec:missing")
            drain()
            expect("47/1/1/$IMAGE_ERROR")

            val blue = 0xff0078e6.toInt()
            val orange = 0xffee700f.toInt()
            fun reply(color: Int, policy: String): HttpReply {
                val image = BufferedImage(1, 1, BufferedImage.TYPE_INT_RGB)
                image.setRGB(0, 0, color)
                val bytes = java.io.ByteArrayOutputStream()
                ImageIO.write(image, "png", bytes)
                return HttpReply(200, listOf("Cache-Control" to policy), bytes.toByteArray())
            }
            fun redisplay(mode: String, policy: String, expected: Int) {
                val url = "https://example.invalid/$mode.png"
                fun current() = store.getOrFetch(url, 32, 32)?.getPixel(0, 0)
                fun next() = checkNotNull(replies.poll(5, TimeUnit.SECONDS)) { "no GET for $mode" }
                show(1 to url)
                val first = next()
                if (mode != "late") {
                    first(reply(blue, policy))
                    drain()
                    expect("${scene.revision}/1/1/$IMAGE_LOAD")
                    check(current() == blue)
                }
                show()
                show(1 to url)
                if (mode == "late") first(reply(blue, policy))
                if (expected == orange) {
                    check(current() == null) { "$mode showed old pixels before GET 2" }
                    next()(reply(orange, policy))
                }
                drain()
                expect("${scene.revision}/1/1/$IMAGE_LOAD")
                check(current() == expected && replies.isEmpty()) { "$mode reused the wrong response" }
            }
            // Removing no-store makes the first bitmap observable again on remount.
            redisplay("control", "private, max-age=600", blue)
            redisplay("late", "private, no-store", orange)
            redisplay("visible", "private, No-Store", orange)

            // A scroll can retry the same missing file before the owner handles the first miss.
            show(1 to "app:/data/missing.png")
            drain()
            syncSceneImageDemands(scene, store, 1f, 100f, 100f)
            val retryMiss = queued.retryAfterDrain(IMAGE_ERROR, { false }) { true }
            check(!retryMiss) { "retrying the same bitmap displaced its pending error" }
            expect("${scene.revision}/1/1/$IMAGE_ERROR")

            // A file can arrive while the owner is waiting for a new image size.
            for (width in listOf(32f, 80f)) {
                val resized = 1 to "app:/data/resized-$width.png"
                show(resized)
                drain()
                val before = scene.revision
                png.copyTo(File(data, "resized-$width.png"))
                scene.nodes.getValue(1).width = width
                scene.revision++
                syncSceneImageDemands(scene, store, 1f, 100f, 100f)
                drain()
                val stale = queued.retryAfterDrain(IMAGE_ERROR, { false }) { error("posted an obsolete bitmap") }
                expect("$before/1/1/$IMAGE_ERROR", retry = stale)
                var busy = false
                val retry = queued.retryAfterDrain(IMAGE_LOAD, { busy }) {
                    busy = true
                    false
                }
                expect("${scene.revision}/1/1/$IMAGE_LOAD", retry)
                busy = false
                val retryAccepted = queued.retryAfterDrain(IMAGE_LOAD, { busy }) {
                    busy = true
                    true
                }
                expect("${scene.revision}/1/1/$IMAGE_LOAD", retryAccepted)
                show(resized)
                store.drainReadyUrls(ArrayList())
                check(delivered.isEmpty()) { "resizing replayed an accepted load" }
            }

            // A failed decode belongs to one bitmap, even after another variant succeeds.
            fun outcome(kind: Int) {
                drain()
                expect("${scene.revision}/1/1/$kind")
            }
            show(1 to remote, width = 64f)
            outcome(IMAGE_ERROR)
            check(replies.isEmpty()) { "A 404 must cover every size" }

            png.copyTo(File(assets, "broken.png"), overwrite = true)
            show(broken, width = 33f)
            outcome(IMAGE_LOAD)
            show()
            show(broken)
            outcome(IMAGE_ERROR)

            // The owner may have published a new size while settling the error.
            for (retry in listOf(true, false)) {
                show()
                show(broken)
                drain()
                val revision = scene.revision
                show(broken, width = 33f)
                expect("$revision/1/1/$IMAGE_ERROR", retry)
                if (retry) expect("${scene.revision}/1/1/$IMAGE_LOAD")
                drain()
                check(delivered.isEmpty())
            }

            val resized = 1 to "https://example.invalid/resize.png"
            show(resized)
            checkNotNull(replies.poll(5, TimeUnit.SECONDS))(HttpReply(200, emptyList(), byteArrayOf(1)))
            outcome(IMAGE_ERROR)
            show()
            show(resized, fit = FIT_COVER)
            val coverReply = checkNotNull(replies.poll(5, TimeUnit.SECONDS)) { "decode failure blocked another fit" }
            coverReply(reply(blue, "no-store"))
            outcome(IMAGE_LOAD)
            show()
            show(resized)
            outcome(IMAGE_ERROR)
            check(replies.isEmpty())

            // A closed dialog can retain the mount and the same source.
            show(missing)
            drain()
            val open = scene.revision
            dialog(false)
            val hidden = queued.retryAfterDrain(IMAGE_ERROR, { false }) { error("posted to a closed dialog") }
            expect("$open/1/1/$IMAGE_ERROR", hidden)
            check(delivered.isEmpty())
            dialog(true)
            drain()
            expect("${scene.revision}/1/1/$IMAGE_ERROR")
            show(good)
            drain()
            expect("${scene.revision}/1/1/$IMAGE_LOAD")

            // The UI batch can run between rejecting a torn delta and applying its replacement.
            show(missing)
            scene.resetOnDecodeFailure()
            store.suspendImageEvents()
            drain()
            check(delivered.isEmpty())
            show(missing)
            drain()
            expect("${scene.revision}/1/1/$IMAGE_ERROR")
            scene.resetOnDecodeFailure()
            store.suspendImageEvents()
            show(missing)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty()) { "recovery replayed an accepted failure" }
            show(missing)
            store.drainReadyUrls(ArrayList())
            check(delivered.isEmpty()) { "whole snapshot replayed an accepted failure" }
            show(missing, renewed = 1)
            drain()
            expect("${scene.revision}/1/1/$IMAGE_ERROR")

            show(good)
            store.shutdown()
            drain()
            check(delivered.isEmpty() && pending.isEmpty())
        } finally {
            store.shutdown()
            transport.shutdown()
            root.deleteRecursively()
        }
    }
}
