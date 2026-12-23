package exact.android

import android.app.Activity
import android.content.pm.ApplicationInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.Animatable
import android.os.Looper
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import com.google.android.material.materialswitch.MaterialSwitch
import exact.android.images.ImageStore
import java.nio.ByteBuffer
import java.time.Duration
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 36, 37], manifest = Config.NONE, qualifiers = "mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NativeSwitchesTest {
    private val controller = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = controller.get()
    private val sent = mutableListOf<Int>()
    private val scene = SceneState()
    private val images = ImageStore(activity, activity.assets, HttpTransport({ error("No HTTP") }, false), { it }) {}
    private val page = FrameLayout(activity)
    private val canvas = ExactCanvasView(
        activity, scene, TextMeasurer(1f), images, ExactVectorRenderer(activity.assets), ExactThemeState(),
        { _, id, _ -> sent.add(id) }, { _, _ -> }, { _, _, _, _, _ -> }, {},
    )
    private val image = Bitmap.createBitmap(320, 100, Bitmap.Config.ARGB_8888)

    // A row with a label and a drawn switch at its end.
    private val row = node(1, 0) {
        kind = KIND_PRESSABLE
        role = ROLE_SWITCH
        flags = FLAG_PRESSABLE
        label = "Sounds"
        width = 320f
        height = 56f
        children = intArrayOf(2, 3)
    }
    private val label = node(2, 1) { kind = KIND_TEXT; text = "Sounds"; x = 16f; y = 18f; width = 80f; height = 20f }
    private val track = node(3, 1) {
        flags = FLAG_AX_HIDDEN
        x = 252f
        y = 12f
        width = 52f
        height = 32f
        bgColor = Color.GRAY
        round(16f)
        children = intArrayOf(4)
    }
    private val thumb = node(4, 3) { x = 4f; y = 4f; width = 24f; height = 24f; bgColor = Color.WHITE; round(12f) }

    init {
        scene.roots = intArrayOf(row.id)
        page.addView(canvas)
        activity.setContentView(mountControls(page, scene, canvas) { _, _, _ -> error("The canvas sends the press") })
        controller.windowFocusChanged(true)
        update()
    }

    @After fun finish() {
        images.shutdown()
        controller.pause().stop().destroy()
    }

    private fun node(id: Int, parent: Int, change: SceneNode.() -> Unit) = SceneNode(id).apply {
        parentId = parent
        change()
        scene.nodes[id] = this
    }

    private fun SceneNode.round(radius: Float) {
        radiusTL = radius
        radiusTR = radius
        radiusBR = radius
        radiusBL = radius
    }

    private fun update() {
        scene.revision++
        scene.axTopologyChanged = true
        canvas.onSceneUpdated()
        repeat(2) {
            image.eraseColor(Color.TRANSPARENT)
            canvas.draw(Canvas(image))
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
        }
        image.eraseColor(Color.TRANSPARENT)
        canvas.draw(Canvas(image))
    }

    private fun switches() = (0 until canvas.childCount).map(canvas::getChildAt).filterIsInstance<MaterialSwitch>()

    private fun set(on: Boolean, thumbX: Float = if (on) 24f else 4f) {
        row.flags = if (on) FLAG_PRESSABLE or FLAG_AX_CHECKED else FLAG_PRESSABLE
        track.bgColor = if (on) Color.BLUE else Color.GRAY
        thumb.x = thumbX
        update()
    }

    @Test fun theSwitchFollowsTheScene() {
        val switch = switches().single()
        assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, switch.importantForAccessibility)
        assertFalse(switch.isFocusable || switch.isChecked)
        assertEquals("The track is not where the row has it", Color.GRAY, image.getPixel(278, 16))
        assertEquals(0, image.getPixel(248, 28))

        // A press asks for a change. Only the scene turns the switch.
        val provider = canvas.accessibilityNodeProvider
        assertTrue(provider.performAction(row.id, AccessibilityNodeInfo.ACTION_CLICK, null))
        update()
        assertEquals(listOf(row.id), sent)
        assertFalse(switch.isChecked)
        val off = image.copy(Bitmap.Config.ARGB_8888, false)
        row.flags = FLAG_PRESSABLE or FLAG_AX_CHECKED
        thumb.x = 24f
        scene.revision++
        canvas.onSceneUpdated()
        canvas.draw(Canvas(image))
        assertTrue(switch.isChecked)
        assertFalse("The render thread owns the thumb's size", (switch.thumbDrawable!!.current as? Animatable)?.isRunning == true)
        set(true)
        assertSame(switch, switches().single())
        assertTrue(switch.isChecked)
        assertEquals("The track lost its colour", Color.BLUE, image.getPixel(278, 16))
        assertEquals("The thumb did not move", Color.WHITE, image.getPixel(288, 28))
        set(false)
        assertTrue("Off looks different the second time", image.sameAs(off))
        val info = provider.createAccessibilityNodeInfo(row.id)!!
        assertTrue(info.isCheckable && !info.isChecked)
        assertEquals("Sounds", info.contentDescription ?: info.text)

        // The canvas records the row again for a new state, which the row's own look may not show, and
        // for each frame of the thumb's move.
        fun records(expected: Boolean, action: () -> Unit) {
            for (node in listOf(row, track)) node.renderDirty = false
            action()
            assertEquals(expected, row.renderDirty && track.renderDirty)
        }
        records(false) { canvas.draw(Canvas(image)) }
        row.flags = FLAG_PRESSABLE or FLAG_DISABLED
        records(true) { canvas.draw(Canvas(image)) }
        assertFalse(switch.isEnabled)
        records(true) { canvas.onDescendantInvalidated(switch, switch) }
    }

    @Test fun theThumbSlides() {
        // The thumb takes its new size at once, so only its centre shows the slide.
        fun place() = (252..303).filter { image.getPixel(it, 28) == Color.WHITE }.average()
        val off = place()
        row.flags = FLAG_PRESSABLE or FLAG_AX_CHECKED
        thumb.x = 24f
        scene.revision++
        canvas.onSceneUpdated()
        image.eraseColor(Color.TRANSPARENT)
        canvas.draw(Canvas(image))
        assertEquals("The slide does not start where the thumb was", off, place(), 1.0)
        update()
        val on = place()
        assertTrue(on > off + 10)

        // Another row with the same id is on from its first frame.
        fun first(why: String) {
            canvas.onSceneUpdated()
            image.eraseColor(Color.TRANSPARENT)
            canvas.draw(Canvas(image))
            assertEquals(why, on, place(), 1.0)
        }
        scene.roots = intArrayOf()
        update()
        scene.roots = intArrayOf(row.id)
        first("A switch that comes into view slides")
        for (other in listOf(row, track)) {
            row.flags = FLAG_PRESSABLE
            thumb.x = 4f
            update()
            row.flags = FLAG_PRESSABLE or FLAG_AX_CHECKED
            other.generation++
            thumb.x = 24f
            first("The switch before it slides")
        }
    }

    @Test fun aTransformCanMoveTheThumb() {
        for (on in listOf(true, false)) {
            val tail = ByteBuffer.allocate(37).putInt(0x45585446).put(0).putInt(0).putInt(1).putInt(thumb.id)
            for (value in listOf(if (on) 20f else 0f, 0f, 0f, 0f)) tail.putFloat(value)
            scene.transforms.applyTail(tail.putFloat(0f).rewind() as ByteBuffer, scene)
            set(on, thumbX = 4f)
            assertEquals(View.LAYOUT_DIRECTION_LTR, switches().single().layoutDirection)
            assertEquals(Color.WHITE, image.getPixel(if (on) 288 else 266, 28))
        }
    }

    /** A translation can be a share of the size, and then ends with it. */
    @Test fun aThumbThatIsMovedWhileItGrowsStaysDrawnUntilItRests() {
        thumb.layoutSample = doubleArrayOf(4.0, 4.0, 16.0, 16.0)
        update()
        assertEquals("Only its size changes", 1, switches().size)
        val tail = ByteBuffer.allocate(37).putInt(0x45585446).put(0).putInt(0).putInt(1).putInt(thumb.id)
        for (value in listOf(0f, 0f, -100f, 0f)) tail.putFloat(value)
        scene.transforms.applyTail(tail.putFloat(0f).rewind() as ByteBuffer, scene)
        // It has almost grown, and is already inside the track.
        thumb.layoutSample = doubleArrayOf(48.0, 4.0, 22.0, 22.0)
        set(true, thumbX = 48f)
        assertTrue(switches().isEmpty())
        thumb.layoutSample = null
        update()
        assertEquals(1, switches().size)
        assertEquals(Color.WHITE, image.getPixel(288, 28))
    }

    @Test fun theThumbIsOnTheSideOfTheDrawnOne() {
        val app = activity.applicationInfo
        for (supported in listOf(true, false)) {
            app.flags = if (supported) app.flags or ApplicationInfo.FLAG_SUPPORTS_RTL
            else app.flags and ApplicationInfo.FLAG_SUPPORTS_RTL.inv()
            // From right to left, "on" is at the left, wherever the row has its track.
            for (at in listOf(16, 252)) for (on in listOf(true, false)) {
                track.x = at.toFloat()
                scene.roots = intArrayOf()
                update()
                scene.roots = intArrayOf(row.id)
                set(on, if (on) 4f else 24f)
                assertEquals(supported, switches().isNotEmpty())
                assertEquals(Color.WHITE, image.getPixel(at + if (on) 14 else 38, 28))
                assertEquals(track.bgColor, image.getPixel(at + if (on) 38 else 14, 28))
                set(on)
                assertEquals(View.LAYOUT_DIRECTION_LTR, switches().single().layoutDirection)
                assertEquals(Color.WHITE, image.getPixel(at + if (on) 38 else 14, 28))
            }
        }
    }

    @Test fun aPageThatTakesNoInputKeepsItsSwitches() {
        val page = node(9, 0) { width = 320f; height = 100f; children = intArrayOf(row.id) }
        row.parentId = page.id
        scene.roots = intArrayOf(page.id)
        update()
        val switch = switches().single()
        val open = image.copy(Bitmap.Config.ARGB_8888, false)
        row.inert = true
        update()
        assertSame(switch, switches().single())
        assertTrue(image.sameAs(open))
        row.inert = false
        // A back gesture shows the page that another one covers.
        page.flags = FLAG_COVERED
        update()
        assertSame(switch, switches().single())
        page.flags = 0
        scene.roots = intArrayOf()
        scene.nodes.remove(row.id)
        update()
        assertTrue(switches().isEmpty())
    }

    @Test fun theSwitchIsInTheTracksPlace() {
        val box = node(5, row.id) { width = 320f; height = 56f; bgColor = Color.YELLOW; children = intArrayOf(2, 3) }
        row.children = intArrayOf(box.id)
        label.parentId = box.id
        track.parentId = box.id
        update()
        assertEquals(1, switches().size)
        assertEquals(Color.GRAY, image.getPixel(278, 16))
        assertEquals(Color.YELLOW, image.getPixel(200, 4))

        // Above what comes before the track, and inside the box that clips it.
        node(6, box.id) { width = 320f; height = 56f; bgColor = Color.CYAN }
        box.children = intArrayOf(6, 2, 3)
        box.clipEnabled = true
        box.clipW = 280f
        box.clipH = 56f
        update()
        assertEquals(Color.GRAY, image.getPixel(278, 16))
        assertEquals(0, image.getPixel(282, 28))
    }

    @Test fun onlyADrawnSwitchIsReplaced() {
        fun kept(why: String, change: () -> Unit, undo: () -> Unit) {
            change()
            update()
            assertTrue(why, switches().isEmpty())
            undo()
            update()
            assertEquals(1, switches().size)
        }
        kept("Another role", { row.role = ROLE_CHECKBOX }, { row.role = ROLE_SWITCH })
        kept("A narrow track", { track.width = 50f }, { track.width = 52f })
        kept("A low track", { track.height = 30f }, { track.height = 32f })
        kept("A wide track", { track.width = 100f }, { track.width = 52f })
        kept("Square corners", { track.round(4f) }, { track.round(16f) })
        kept("A swatch with stripes", { node(6, 3) { width = 10f; height = 32f; bgColor = Color.RED }; track.children = intArrayOf(4, 6) },
            { track.children = intArrayOf(4) })
        kept("An icon in the thumb", { node(7, 4) { kind = KIND_IMAGE }; thumb.children = intArrayOf(7) }, { thumb.children = intArrayOf() })
        kept("A track with its own name", { track.flags = 0 }, { track.flags = FLAG_AX_HIDDEN })
        kept("A thumb in the middle", { thumb.x = 14f }, { thumb.x = 4f })
        kept("A dot above the end", { thumb.y = -4f }, { thumb.y = 4f })
        fun sized(size: Float, x: Float, y: Float) {
            thumb.x = x
            thumb.y = y
            thumb.width = size
            thumb.height = size
            thumb.round(size / 2)
        }
        kept("A thumb higher than the track", { sized(36f, 0f, -2f) }, { sized(24f, 4f, 4f) })
        kept("A thumb below the track's end", { sized(32f, 0f, 1f) }, { sized(24f, 4f, 4f) })
        kept("A thumb off the middle", { thumb.y = 1f }, { thumb.y = 4f })
        kept("An empty thumb", { sized(0f, 4f, 16f) }, { sized(24f, 4f, 4f) })
        kept("A thumb without a width", { sized(1f, 4f, 15.5f); thumb.width = 0f }, { sized(24f, 4f, 4f) })
        kept("A dot beyond the end", { thumb.x = 40f; row.flags = FLAG_PRESSABLE or FLAG_AX_CHECKED },
            { thumb.x = 4f; row.flags = FLAG_PRESSABLE })
        for (part in listOf(track, thumb)) {
            kept("Its own opacity", { part.opacity = 0.5f }, { part.opacity = 1f })
            val color = part.bgColor
            kept("No visible colour", { part.bgColor = color and 0xffffff }, { part.bgColor = color })
            kept("An outline", { part.borderTop = 2f }, { part.borderTop = 0f })
            kept("A timed transform", { part.motion = CanvasMotion(0, 0, 0, 0f, 0f, 1f, CanvasTiming(0, 300f, 0f, 0f, 0f, 0f, 0f)) },
                { part.motion = null })
            kept("A gradient", { gradient(part) }, { scene.gradients.clear() })
            kept("A shadow", { shadow(part, 0x80) }, { shadow(part, 0) })
            kept("A gesture", { part.gestureSpec = "press" }, { part.gestureSpec = "" })
        }
        // The track can be all that the row holds.
        row.children = intArrayOf(track.id)
        update()
        assertEquals(1, switches().size)

        // A common track is one dp smaller than Material's.
        track.width = 51f
        track.height = 31f
        update()
        assertEquals(1, switches().size)
    }

    /** A first byte of 0x80 announces a shadow. */
    private fun shadow(node: SceneNode, tag: Int) = with(scene) {
        val wire = ByteBuffer.allocate(21).put(tag.toByte())
        for (value in listOf(0f, 2f, 4f, 0f)) wire.putFloat(value)
        readShadow(node, wire.putInt(Color.BLACK).rewind() as ByteBuffer)
    }

    private fun gradient(node: SceneNode) {
        val tail = ByteBuffer.allocate(50).putInt(0x45584752).put(0).putInt(0).putInt(1).putInt(node.id)
        for (value in listOf(0f, 0f, 1f, 0f)) tail.putFloat(value)
        tail.put(2).putFloat(0f).putInt(Color.RED).putFloat(1f).putInt(Color.BLUE).rewind()
        scene.gradients.applyTail(tail, scene, whole = false)
    }
}
