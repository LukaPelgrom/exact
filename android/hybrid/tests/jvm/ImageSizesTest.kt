package exact.android

import android.content.ContextWrapper
import exact.android.images.FLAG_IMAGE_SIZE
import exact.android.images.ImageMeasurement
import exact.android.images.ImageStore
import java.awt.image.BufferedImage
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import javax.imageio.ImageIO

internal object ImageSizesTest {
    private fun rotatedImageWithoutGestures() {
        val scene = SceneState()
        val image = SceneNode(1).apply {
            kind = KIND_IMAGE
            width = 60f
            height = 20f
            flags = FLAG_PRESSABLE
        }
        scene.nodes[1] = image
        scene.roots = intArrayOf(1)
        // The SDK's View constructor throws on the JVM.
        val field = sun.misc.Unsafe::class.java.getDeclaredField("theUnsafe").apply { isAccessible = true }
        val view = (field.get(null) as sun.misc.Unsafe).allocateInstance(android.view.View::class.java) as android.view.View
        val controller = GestureController(view, scene, 1f, 4f, { _, _, _ -> }, { _, _ -> }, {})
        fun hit() = hitTestScene(scene, 0, controller::transformFor, 45f, 35f).pressableId
        check(hit() == 0)
        val tail = ByteBuffer.allocate(41).order(ByteOrder.LITTLE_ENDIAN)
        tail.putInt(0x45585446).put(2).putInt(0).putInt(1).putInt(1)
        tail.putFloat(10f).putFloat(0f).putFloat(0f).putFloat(0f).putFloat(0f).putFloat(90f)
        tail.flip()
        scene.transforms.applyTail(tail, scene)
        check(controller.transformFor(1)?.rotateDeg == 90f && hit() == 1)
        fun explore(x: Float, y: Float) = CanvasAccessibility.hitVirtualAt(
            scene, x, y, 100f, 100f, controller::transformFor,
        )
        check(explore(45f, 35f) == hit() && explore(15f, 10f) != 1)
        scene.motionIds.add(1)
        val moved = CanvasMotion(0, 0, 1, 10f, 0f, 1f, null)
        image.motion = moved
        controller.syncFromScene()
        fun refuses(channel: String) {
            val error = runCatching { controller.syncFromScene() }.exceptionOrNull()
            check(error is IllegalStateException && channel in error.message.orEmpty()) { channel }
        }
        scene.gestureNodeIds.add(1)
        refuses("gesture")
        scene.gestureNodeIds.clear()
        scene.reorderHandles.add(ReorderHandleMeta(1, 2, 3, false))
        refuses("reorder")
        scene.reorderHandles.clear()
        image.motion = moved.copy(kind = HEIGHT_HANDLE, depth = 1)
        refuses("gesture")
        image.motion = moved.copy(scale = 2f)
        refuses("scale")
        image.motion = moved.copy(timing = CanvasTiming(0, 1f, 0f, 0f, 0f, 0f, 0f))
        refuses("transition")
        scene.transforms.clear()
        check(controller.transformFor(1) == null && hit() == 0)
    }

    @JvmStatic
    fun main(args: Array<String>) {
        rotatedImageWithoutGestures()
        check(!IMAGE_EVENTS)
        val root = Files.createTempDirectory("image-sizes").toFile()
        val context = object : ContextWrapper(null) {
            override fun getCacheDir() = root
            override fun getFilesDir() = File(root, "files")
        }
        val transport = HttpTransport({ error("unexpected network request") }, false)
        val ready = LinkedBlockingQueue<Unit>()
        val store = ImageStore(context, context.assets, transport, { it }) { ready.add(Unit) }
        try {
            val file = File(root, "app_assets/logo.png")
            checkNotNull(file.parentFile).mkdirs()
            ImageIO.write(BufferedImage(600, 144, BufferedImage.TYPE_INT_RGB), "png", file)
            val scene = SceneState()
            val reports = ArrayList<ImageMeasurement>()
            val pending = ArrayDeque<(Boolean) -> Unit>()
            store.observeSizes(scene) { revision, batch, settled ->
                check(revision == scene.revision)
                reports.addAll(batch)
                pending.addLast(settled)
            }
            val logo = SceneNode(1).apply {
                kind = KIND_IMAGE
                flags = FLAG_IMAGE_SIZE
                generation = 1
                imageUrl = "assets/logo.png"
                height = 16f
            }
            scene.revision = 1
            scene.nodes[logo.id] = logo
            scene.imageNodesByUrl[logo.imageUrl] = linkedSetOf(logo.id)
            syncSceneImageDemands(scene, store, 2f, 390f, 844f)
            check(ready.poll(5, TimeUnit.SECONDS) != null) { "height-only image was never decoded" }
            val urls = ArrayList<String>()
            store.drainReadyUrls(urls)
            check(urls.single() == logo.imageUrl)
            val thumbnail = checkNotNull(store.getOrFetch(logo.imageUrl, 0, 32, logo.objectFit))
            check(thumbnail.width == 134 && thumbnail.height == 32)
            val expected = ImageMeasurement(1, 1, logo.imageUrl, 600, 144)
            check(reports.single() == expected)
            pending.removeFirst()(false)
            check(store.getOrFetch(logo.imageUrl, 134, 32, logo.objectFit) === thumbnail) {
                "the measured frame requested a second decode of the same thumbnail"
            }
            reports.clear()
            fun sync() {
                scene.revision++
                syncSceneImageDemands(scene, store, 2f, 390f, 844f)
                store.drainReadyUrls(urls)
            }
            sync()
            check(reports.isEmpty()) { "unchanged image measured twice" }
            // A fade commits zero before the last frame needs the image.
            val fade = CanvasTiming(0, 1f, 0f, 0f, 0f, 0f, 0f)
            scene.nodes[2] = SceneNode(2).apply {
                opacity = 0f
                motion = CanvasMotion(0, 0, 0, 0f, 0f, 1f, null, opacityTiming = fade)
            }
            logo.parentId = 2
            logo.generation++
            sync()
            logo.parentId = 0
            scene.nodes.remove(2)
            check(ready.poll() != null) { "cached remount did not schedule a frame" }
            check(reports.single() == expected.copy(generation = 2)) { "cached remount lost its size" }
            // The acknowledgement for one mount can arrive after a row reuses the same URL.
            logo.generation++
            sync()
            pending.removeFirst()(false)
            check(reports.last() == expected.copy(generation = 3)) { "old receipt hid a new mount" }
            pending.removeFirst()(true)
            check(reports.size == 3 && reports.last() == expected.copy(generation = 3))
            pending.removeFirst()(false)
            scene.imageNodesByUrl.clear()
            logo.imageUrl = ""
            sync()
            check(reports.last() == ImageMeasurement(1, 3, "", 0, 0))
            pending.removeFirst()(false)
            check(pending.isEmpty())

            // Fifty pending measurements share the file and the next frame. The fixed
            // sibling uses the same bitmap but must never contribute to layout.
            logo.imageUrl = "assets/logo.png"
            val ids = (1..51).toMutableSet()
            scene.imageNodesByUrl[logo.imageUrl] = ids
            for (id in 2..51) {
                scene.nodes[id] = SceneNode(id).apply {
                    kind = KIND_IMAGE
                    if (id <= 50) flags = FLAG_IMAGE_SIZE else width = 12f
                    imageUrl = logo.imageUrl
                    height = logo.height
                }
            }
            // Evict after a cache hit and after a fresh decode, before either frame drains.
            for (gen in 4..5) {
                for (id in ids) scene.nodes.getValue(id).generation = gen
                scene.revision++
                reports.clear()
                urls.clear()
                ready.clear()
                syncSceneImageDemands(scene, store, 2f, 390f, 844f)
                check(ready.poll(5, TimeUnit.SECONDS) != null)
                store.onTrimMemory(80)
                store.drainReadyUrls(urls)
                // The worker publishes the size, which schedules a frame, before it queues the address.
                while (gen == 5 && urls.isEmpty()) {
                    check(ready.poll(5, TimeUnit.SECONDS) != null) { "missing fresh decode after eviction" }
                    store.drainReadyUrls(urls)
                }
                // A request that misses the cache while the decode ends delivers the address again.
                check(urls.all { it == logo.imageUrl })
                check(reports.sortedBy { it.id } == (1..50).map { expected.copy(id = it, generation = gen) }) {
                    "trim lost the natural dimensions for mount $gen"
                }
                check(pending.size == 1)
                pending.removeFirst()(false)
                check(pending.isEmpty())
            }
        } finally {
            store.shutdown()
            transport.shutdown()
            root.deleteRecursively()
        }
    }
}
