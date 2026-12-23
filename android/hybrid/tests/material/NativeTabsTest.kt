package exact.android

import android.app.Activity
import android.content.pm.ApplicationInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Insets
import android.os.Build
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.View.MeasureSpec
import android.view.WindowInsets
import android.view.accessibility.AccessibilityManager
import android.widget.EditText
import android.widget.FrameLayout
import com.google.android.material.bottomnavigation.BottomNavigationView
import exact.android.images.ImageStore
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29, 36, 37], manifest = Config.NONE, qualifiers = "w393dp-h820dp-mdpi")
class NativeTabsTest {
    private val controller = Robolectric.buildActivity(Activity::class.java).setup()
    private val activity = controller.get()
    private val page = FrameLayout(activity)
    private val draft = EditText(activity)
    private val scene = SceneState()
    private val sent = mutableListOf<Int>()
    private val posted = ArrayDeque<() -> Unit>()
    private val press = NativePress(scene, { true }, posted::addLast) { _, id, _ -> sent.add(id) }
    private val root = ExactControls(page, scene, press)
    private val samples = mutableListOf<WindowSample>()
    private val row = SceneNode(1).apply {
        role = ROLE_TABLIST
        children = intArrayOf(10, 20, 30)
        width = 393f
        height = 56f
    }

    init {
        page.addView(draft)
        activity.setContentView(root)
        controller.windowFocusChanged(true)
        draft.setText("Sample")
        draft.requestFocus()
        draft.setSelection(2, 4)
        shadowOf(Looper.getMainLooper()).idle()
        ExactWindowInsets(activity, 1f, samples::add).attach(page)
        scene.nodes[1] = row
        scene.roots = intArrayOf(1)
        for ((i, id) in row.children.withIndex()) {
            scene.nodes[id] = SceneNode(id).apply {
                role = ROLE_TAB
                parentId = 1
                x = 131f * i
                width = 131f
                height = 56f
                flags = FLAG_PRESSABLE or if (i == 0) FLAG_AX_SELECTED else 0
                label = listOf("Today", "Week", "Month")[i]
                children = intArrayOf(id + 1)
            }
            scene.nodes[id + 1] = SceneNode(id + 1).apply {
                parentId = id
                kind = KIND_IMAGE
                imageUrl = "exact-vec:0,0,10,10,1:M0,0;L8,0;L8,8;Z;"
            }
        }
    }

    @After fun finish() { controller.pause().stop().destroy() }

    @Suppress("DEPRECATION")
    private fun layout(keyboard: Int, width: Int = 393, height: Int = 820) {
        val builder = WindowInsets.Builder()
        if (Build.VERSION.SDK_INT >= 30) {
            builder.setInsets(WindowInsets.Type.statusBars(), Insets.of(0, 24, 0, 0))
            builder.setInsets(WindowInsets.Type.navigationBars(), Insets.of(0, 0, 0, 24))
            builder.setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, keyboard))
            builder.setVisible(WindowInsets.Type.ime(), keyboard > 0)
        } else builder.setSystemWindowInsets(Insets.of(0, 24, 0, maxOf(24, keyboard)))
        root.dispatchApplyWindowInsets(builder.build())
        fun fixed(n: Int) = MeasureSpec.makeMeasureSpec(n, MeasureSpec.EXACTLY)
        root.measure(fixed(width), fixed(height))
        root.layout(0, 0, width, height)
        page.viewTreeObserver.dispatchOnPreDraw()
    }

    @Test fun onlyTheProjectedRowMovesToMaterial() {
        root.sync()
        check(!row.nativeControl && root.childCount == 1)
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val bar = root.getChildAt(1) as BottomNavigationView
        check(row.nativeControl && page.bottom == bar.top && bar.bottom == root.height)
        check(bar.selectedItemId == 10 && bar.menu.getItem(0).icon != null)
        val next = bar.findViewById<View>(20)
        scene.nodes.getValue(20).testId = "tab-week"
        val described = next.createAccessibilityNodeInfo()
        check(described.contentDescription == "Week")
        check(described.viewIdResourceName == "${activity.packageName}:id/tab-week")
        row.testId = "tabs"
        check(bar.createAccessibilityNodeInfo().viewIdResourceName == "${activity.packageName}:id/tabs")
        check(next.requestFocusFromTouch())
        next.performClick()
        posted.removeFirst()()
        check(sent == listOf(20) && bar.selectedItemId == 10)
        next.performClick()
        bar.findViewById<View>(30).performClick()
        scene.nodes.getValue(10).flags = FLAG_PRESSABLE
        scene.nodes.getValue(20).flags = FLAG_PRESSABLE or FLAG_AX_SELECTED
        root.sync()
        check(root.getChildAt(1) === bar && next.hasFocus())
        check(bar.selectedItemId == 20 && next.isSelected)
        while (posted.isNotEmpty()) posted.removeFirst()()
        check(sent == listOf(20, 30))
        next.performClick()
        posted.removeFirst()()
        check(sent == listOf(20, 30, 20))
        scene.tabBar = 0
        root.sync()
        next.performClick()
        check(!row.nativeControl && root.childCount == 1 && posted.isEmpty() && sent == listOf(20, 30, 20))
    }

    @Test fun anAccessibilityClickSupersedesAHeldKeyOnAnotherTab() {
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val bar = root.getChildAt(1) as BottomNavigationView
        check(bar.findViewById<View>(20).requestFocusFromTouch())
        SystemClock.sleep(2)
        val start = SystemClock.uptimeMillis()
        fun key(action: Int) = root.dispatchKeyEvent(
            KeyEvent(start, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_ENTER, 0)
        )
        check(key(KeyEvent.ACTION_DOWN))
        check(bar.findViewById<View>(30).performAccessibilityAction(
            android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK, null))
        key(KeyEvent.ACTION_UP)
        shadowOf(Looper.getMainLooper()).idle()
        check(posted.size == 1)
        posted.removeFirst()()
        check(sent == listOf(30)) { "Expected only the spoken tab, got $sent" }
    }

    /** The engine paints a symbol after its caption. A button's parts have empty frames. */
    private fun part(id: Int, tab: Int, type: Int, change: SceneNode.() -> Unit) {
        scene.nodes[id] = SceneNode(id).apply {
            parentId = tab
            kind = type
            change()
        }
    }

    @Test fun theBarFollowsTheAuthoredOrderAndLeavesOutHiddenParts() {
        for (id in listOf(10, 20)) {
            part(id + 2, id, KIND_TEXT) { text = if (id == 10) "Workout" else "Teams" }
            part(id + 3, id, KIND_BOX) {
                children = intArrayOf(id + 4)
                if (id == 10) flags = FLAG_COVERED
            }
            part(id + 4, id + 3, KIND_TEXT) { text = "7" }
            scene.nodes.getValue(id).apply {
                label = ""
                children = intArrayOf(id + 2, id + 1, id + 3)
                sourceChildren = intArrayOf(id + 1, id + 2, id + 3)
            }
        }
        row.children = intArrayOf(20, 10, 30)
        row.sourceChildren = intArrayOf(10, 20, 30)
        scene.nodes.getValue(30).flags = FLAG_COVERED
        scene.tabBar = row.id
        root.sync()
        check(row.nativeControl) { "An authored image and caption stayed on the canvas" }
        val bar = root.getChildAt(1) as BottomNavigationView
        val titles = (0 until bar.menu.size()).map { bar.menu.getItem(it).title.toString() }
        check(titles == listOf("Workout", "Teams")) { "The bar shows $titles" }
        check(bar.getBadge(10) == null) { "The bar shows a hidden badge" }
        check(bar.getBadge(20)?.text == "7")
        scene.nodes.getValue(23).opacity = 0f
        root.sync()
        check(bar.getBadge(20) == null) { "The bar shows a transparent badge" }
        scene.nodes.getValue(23).opacity = 0.5f
        root.sync()
        check(!row.nativeControl) { "The bar cannot show a badge that is half transparent" }
    }

    @Test fun aNewCaptionRetiresThePressOnTheOldOne() {
        for ((i, id) in row.children.withIndex()) {
            part(id + 2, id, KIND_TEXT) { text = listOf("Today", "Week", "Month")[i] }
            scene.nodes.getValue(id).apply { label = ""; children = intArrayOf(id + 1, id + 2) }
        }
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val tab = root.getChildAt(1).findViewById<View>(20)
        tab.performClick()
        scene.nodes.getValue(22).text = "Delete"
        root.sync()
        posted.removeFirst()()
        check(sent.isEmpty()) { "A press on Week chose Delete" }
        tab.performClick()
        posted.removeFirst()()
        check(sent == listOf(20))
    }

    @Test fun theBarFollowsSelectionAndDisplaySettings() {
        scene.nodes[2] = SceneNode(2).apply { children = intArrayOf(row.id) }
        scene.roots = intArrayOf(2)
        row.parentId = 2
        scene.axTopologyChanged = false
        scene.nodes.getValue(2).renderDirty = false
        scene.tabBar = row.id
        root.sync()
        check(scene.axTopologyChanged && scene.nodes.getValue(2).renderDirty) { "The canvas kept the drawn row" }
        val bar = root.getChildAt(1) as BottomNavigationView
        for (selected in listOf(20, 10, 30, 20)) {
            for (id in row.children) {
                scene.nodes.getValue(id).flags = FLAG_PRESSABLE or if (id == selected) FLAG_AX_SELECTED else 0
            }
            root.sync()
            val back = row.children.filter { id ->
                bar.findViewById<View>(id).createAccessibilityNodeInfo().actionList
                    .any { it.label?.startsWith("Return to") == true }
            }
            check(back == listOf(selected)) { "Tab $selected is selected; $back offer to return" }
        }
        check(root.getChildAt(1) === bar)
        val config = Configuration(activity.resources.configuration).apply { fontScale = 1.5f }
        @Suppress("DEPRECATION")
        activity.resources.updateConfiguration(config, activity.resources.displayMetrics)
        root.dispatchConfigurationChanged(config)
        check(root.childCount == 2 && root.getChildAt(1) !== bar) { "The bar kept the old font scale" }
    }

    @Test fun tabsTheViewCannotShowStayDrawn() {
        scene.tabBar = row.id
        val icon = scene.nodes.getValue(21)
        val symbol = icon.imageUrl
        icon.imageUrl = "assets/icons/week.png"
        root.sync()
        check(!row.nativeControl) { "The bar dropped a picture" }
        icon.imageUrl = symbol
        for ((i, id) in row.children.withIndex()) scene.nodes.getValue(id).x = 131f * (2 - i)
        root.sync()
        check(!row.nativeControl) { "Android would show these tabs in the opposite order" }
        activity.applicationInfo.flags = activity.applicationInfo.flags or ApplicationInfo.FLAG_SUPPORTS_RTL
        root.sync()
        check(row.nativeControl && root.getChildAt(1).layoutDirection == View.LAYOUT_DIRECTION_RTL)
    }

    /** Longer apart than the turns of a layout that depends on the bar. */
    private fun rest() = SystemClock.sleep(401)

    /** Without a limit, a row that the shorter page hides or resizes would come and go with the bar. */
    @Test fun aRowThatFollowsTheBarSettlesAsADrawnRow() {
        layout(0)
        fun native(height: Float): Boolean {
            row.height = height
            row.flags = FLAG_TAB_BAR or FLAG_TAB_SLOT
            scene.tabBar = if (height > 0f) row.id else 0
            root.sync()
            return row.nativeControl
        }
        rest()
        val hiding = listOf(56f, 0f, 56f, 0f, 56f, 56f).map(::native)
        check(hiding == listOf(true, false, false, false, false, false)) { "The row and the bar alternate: $hiding" }
        rest()
        check(!native(56f)) { "The bar returned without a change" }
        val sizing = listOf(48f, 56f, 48f, 56f).map(::native)
        check(sizing == listOf(true, true, false, false)) { "The row and the bar resize each other: $sizing" }
        repeat(3) {
            rest()
            check(!native(0f))
            rest()
            check(native(56f)) { "Tabs that an app hid for the keyboard stayed drawn" }
        }
    }

    /** The bar keeps its own place, has no gestures and speaks each tab. */
    @Test fun aRowWithMoreThanTabsStaysDrawn() {
        val window = SceneNode(2).apply { width = 393f; height = 820f; children = intArrayOf(row.id) }
        scene.nodes[2] = window
        scene.roots = intArrayOf(2)
        row.apply { parentId = 2; y = 764f; width = 393f; height = 56f }
        scene.tabBar = row.id
        val tab = scene.nodes.getValue(20)
        fun native(node: SceneNode, change: SceneNode.() -> Unit): Boolean {
            rest()
            node.change()
            root.sync()
            return row.nativeControl
        }
        for (node in listOf(window, row, tab)) {
            check(native(node) {}) { "node ${node.id}" }
            check(!native(node) { gestureSpec = "press" }) { "The bar dropped the gesture of ${node.id}" }
            check(native(node) { gestureSpec = "" })
            check(!native(node) { flags = flags or FLAG_AX_HIDDEN }) { "The bar spoke ${node.id}" }
            check(native(node) { flags = flags and FLAG_AX_HIDDEN.inv() })
            check(!native(node) { flags = flags or FLAG_AX_LIVE_POLITE }) { "The bar would not announce ${node.id}" }
            check(native(node) { flags = flags and FLAG_AX_LIVE_POLITE.inv() })
            check(!native(node) { move(-24f) }) { "The bar left ${node.id} behind" }
            check(native(node) { move(0f) })
            check(!native(node) { move(0f, 5f) }) { "The bar ignored the angle of ${node.id}" }
            check(native(node) { move(0f) })
        }
        check(!native(window) { clipEnabled = true; clipW = 393f; clipH = 800f }) { "The bar ignored a clip" }
        check(native(window) { clipH = 820f })
        check(!native(window) { flags = FLAG_SCROLLS; contentHeight = 900f }) { "The bar did not scroll" }
        check(native(window) { contentHeight = 820f })
        check(!native(tab) { inert = true }) { "The bar offered an inert tab" }
        check(native(tab) { inert = false })
        check(!native(tab) { textFlags = 32 }) { "The bar offered a tab without pointer events" }
        check(native(tab) { textFlags = 0 })
        check(!native(window) { radiusBL = 20f }) { "The bar filled a rounded corner" }
        check(native(window) { radiusBL = 0f })
        for (node in listOf(window, row, tab)) {
            check(!native(node) { motion = CanvasMotion(0, 0, 0, 0f, 0f, 0.8f, null) }) { "The bar ignored the scale of ${node.id}" }
            check(native(node) { motion = null })
        }
        val icon = scene.nodes.getValue(21)
        check(!native(icon) { flags = FLAG_PRESSABLE }) { "The bar dropped the action of a tab's part" }
        check(native(icon) { flags = 0 })
        val caption = SceneNode(22).apply { parentId = 20; kind = KIND_TEXT; text = "Week"; width = 40f; height = 12f }
        scene.nodes[22] = caption
        check(native(tab) { label = ""; children = intArrayOf(21, 22) })
        check(!native(caption) { flags = FLAG_AX_HIDDEN }) { "The bar spoke a hidden caption" }
        check(native(tab) { label = "Week" })
        check(!native(row) { height = 0f }) { "The bar opened a collapsed row" }
        check(native(row) { height = 56f })

        // A covered page keeps its look, but takes no input.
        for (id in listOf(1, 10, 20, 30)) scene.nodes.getValue(id).inert = true
        root.sync()
        layout(0)
        val bar = root.getChildAt(1)
        val week = bar.findViewById<View>(20)
        check(row.nativeControl && week.isEnabled && !week.requestFocusFromTouch())
        check(bar.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS)
        week.performClick()
        left = 196f
        touch(MotionEvent.ACTION_DOWN, SystemClock.uptimeMillis(), bar.top + 20f)
        check(!week.isPressed && posted.isEmpty() && sent.isEmpty()) { "An inert tab took a press" }
        touch(MotionEvent.ACTION_CANCEL, SystemClock.uptimeMillis(), bar.top + 20f)
        for (id in listOf(1, 10, 20, 30)) scene.nodes.getValue(id).inert = false
        root.sync()
        check(week.requestFocusFromTouch() && bar.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_AUTO)
        row.nativeControl = false // A theme refresh sends the whole scene again.
        root.sync()
        check(root.getChildAt(1) === bar && week.isFocused) { "A theme refresh dropped the focus" }
        check(row.nativeControl) { "The canvas drew the tabs under the bar" }
    }

    private fun SceneNode.move(dy: Float, angle: Float = 0f) {
        val tail = ByteBuffer.allocate(64).order(ByteOrder.LITTLE_ENDIAN)
        tail.putInt(0x45585446).put(2).putInt(0).putInt(1).putInt(id)
        for (n in listOf(0f, dy, 0f, 0f, 0f, angle)) tail.putFloat(n)
        tail.flip()
        check(scene.transforms.applyTail(tail, scene))
    }

    /** What the scene draws over the tabs cannot show above a view. */
    @Test fun contentAboveTheTabsReturnsThemToTheCanvas() {
        val window = SceneNode(2).apply { width = 393f; height = 820f; children = intArrayOf(row.id, 3) }
        val panel = SceneNode(3).apply { parentId = 2; width = 393f; height = 820f }
        scene.nodes[2] = window
        scene.nodes[3] = panel
        scene.roots = intArrayOf(2)
        row.apply { parentId = 2; y = 764f; width = 393f; height = 56f }
        scene.tabBar = row.id
        fun native(change: SceneNode.() -> Unit): Boolean {
            rest()
            panel.reset(3)
            panel.apply { parentId = 2; width = 393f; height = 820f; opacity = 1f }.change()
            root.sync()
            return row.nativeControl
        }
        check(native {}) { "An empty box hid the tabs" }
        check(!native { bgColor = -1 }) { "The bar covered a panel" }
        check(native { bgColor = -1; height = 764f }) { "A panel beside the tabs hid them" }
        check(!native { flags = FLAG_PRESSABLE; y = 740f; height = 48f }) { "The bar covered a button" }
        check(!native { bgColor = -1; height = 764f; motion = CanvasMotion(0, 0, 0, 0f, 0f, 1.2f, null) }) {
            "The bar covered an enlarged panel"
        }
        check(native { bgColor = -1; opacity = 0f }) { "An invisible panel hid the tabs" }
        check(!native { bgColor = -1; layoutSample = doubleArrayOf(0.0, 0.0, 393.0, 700.0) }) {
            "The bar covered a panel that grows over it"
        }
        check(native {})
        row.backdrop = MaterialBackdrop(20f, -1)
        check(!native {}) { "The bar replaced a blurred background" }
        row.backdrop = null
        check(native {})
        row.opacity = 0.5f
        root.sync()
        check(!row.nativeControl) { "The bar ignored the row's opacity" }
    }

    /** Send the row through the delta that the canvas and the bar both read. */
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE) fun theCanvasGivesUpTheRowAndTakesItBack() {
        val images = ImageStore(activity, activity.assets, HttpTransport({ error("no requests") }, false), { it }, {})
        val canvas = ExactCanvasView(
            activity, scene, TextMeasurer(1f), images, ExactVectorRenderer(activity.assets), ExactThemeState(),
            onPress = { _, _, _ -> }, onScrollReport = { _, _ -> }, onGestureCommit = { _, _, _, _, _ -> },
            onLocalScroll = {},
        )
        page.addView(canvas)
        shadowOf(activity.getSystemService(AccessibilityManager::class.java)).setEnabled(true)
        for (id in row.children) scene.nodes.getValue(id).bgColor = Color.RED
        row.bgColor = Color.GREEN
        for (id in listOf(2, 3)) {
            scene.nodes[id] = SceneNode(id).apply { width = 393f; height = 56f; bgColor = Color.BLUE }
        }
        scene.nodes.getValue(2).children = intArrayOf(3, row.id)
        scene.nodes.getValue(3).parentId = 2
        layout(0)
        val bitmap = Bitmap.createBitmap(393, 820, Bitmap.Config.ARGB_8888)
        for (marked in listOf(false, true, false)) {
            val delta = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
            delta.putLong(scene.revision + 1).putInt(scene.generation).put(0)
            delta.putInt(1).putInt(2).putInt(0).putInt(0).putInt(1)
            delta.putInt(row.id).put(MASK_GEOM.toByte()).putInt(row.generation).put(KIND_BOX.toByte())
            delta.put(ROLE_TABLIST.toByte()).putInt(if (marked) FLAG_TAB_BAR else 0).putInt(2)
            for (edge in listOf(0f, 0f, 393f, 56f)) delta.putFloat(edge)
            delta.put(0)
            repeat(4) { delta.putInt(0) }
            scene.applyDelta(delta.array().copyOf(delta.position()))
            root.sync()
            canvas.onSceneUpdated()
            layout(0)
            bitmap.eraseColor(Color.TRANSPARENT)
            canvas.draw(Canvas(bitmap))
            val drawn = listOf(
                bitmap.getPixel(100, 50) == Color.RED,
                hitTestScene(scene, 0, { null }, 100f, 20f).pressableId == 10,
                canvas.accessibilityNodeProvider.createAccessibilityNodeInfo(10) != null,
                CanvasAccessibility.hitVirtualAt(scene, 100f, 20f, 393f, 820f) == 10,
                scene.coveredByLaterSibling(3, 0f, 0f, 100f, 50f),
            )
            check(!marked || bitmap.getPixel(100, 50) == Color.BLUE) { "The page behind the bar was not painted" }
            check(drawn.all { it != marked }) { "Paint, touch and accessibility with the bar $marked: $drawn" }
            check((root.childCount == 2) == marked)
        }
    }

    @Test fun aKeyPressedOnATabDoesNotReachTheFieldThatTakesFocus() {
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val keys = mutableListOf<Int>()
        draft.setOnKeyListener { _, _, event -> keys.add(event.action) }
        check(root.getChildAt(1).findViewById<View>(20).requestFocusFromTouch())
        SystemClock.sleep(2)
        val queued = SystemClock.uptimeMillis()
        SystemClock.sleep(2)
        scene.tabBar = 0
        root.sync()
        draft.requestFocus()
        fun enter(down: Long) = root.dispatchKeyEvent(
            KeyEvent(down, SystemClock.uptimeMillis(), KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_ENTER, 0))
        enter(queued)
        check(keys.isEmpty()) { "The field got a key that was pressed on a tab" }
        SystemClock.sleep(2)
        enter(SystemClock.uptimeMillis())
        check(keys == listOf(KeyEvent.ACTION_DOWN)) { "The field lost its own key" }
    }

    @Test fun aHeldKeyKeepsEditingTheFocusedField() {
        scene.tabBar = row.id
        root.sync()
        layout(0)
        draft.setSelection(6)
        SystemClock.sleep(2)
        val start = SystemClock.uptimeMillis()
        for (repeat in 0..2) {
            root.dispatchKeyEvent(KeyEvent(start, SystemClock.uptimeMillis(), KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL, repeat))
            root.interrupt() // The activity retires presses when a field sends its text.
        }
        check(draft.text.toString() == "Sam") { "Held Delete left ${draft.text}" }
    }

    private var left = 40f
    private fun touch(action: Int, start: Long, vararg ys: Float) {
        val properties = Array(ys.size) { MotionEvent.PointerProperties().apply { id = it } }
        val points = Array(ys.size) { i -> MotionEvent.PointerCoords().apply { x = left + 40f * i; y = ys[i] } }
        val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, ys.size, properties, points,
            0, 0, 1f, 1f, 0, 0, 0, 0)
        root.dispatchTouchEvent(event)
        event.recycle()
    }

    @Test fun aTapPressesTheTabUnderIt() {
        val seen = mutableListOf<Int>()
        page.addView(View(activity).apply {
            setOnTouchListener { _, event ->
                seen.add(event.actionMasked)
                true
            }
        })
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val top = root.getChildAt(1).top
        fun tap(y: Float) {
            SystemClock.sleep(2)
            val down = SystemClock.uptimeMillis()
            touch(MotionEvent.ACTION_DOWN, down, y)
            touch(MotionEvent.ACTION_UP, down, y)
            while (posted.isNotEmpty()) posted.removeFirst()()
        }
        left = 196f
        tap(top + 20f)
        check(sent == listOf(20)) { "One tap sent $sent" }
        tap(top - 20f)
        check(seen == listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) { "The page lost a tap above the bar" }
        SystemClock.sleep(ViewConfiguration.getDoubleTapTimeout() + 50L)

        // The first tap can put another tab in the same place.
        tap(top + 20f)
        row.children = intArrayOf(10, 30, 20)
        for ((i, id) in row.children.withIndex()) scene.nodes.getValue(id).x = 131f * i
        root.sync()
        layout(0)
        tap(top + 20f)
        check(sent == listOf(20, 20)) { "A double tap pressed two tabs: $sent" }
        SystemClock.sleep(ViewConfiguration.getDoubleTapTimeout() + 50L)
        tap(top + 20f)
        check(sent == listOf(20, 20, 30))
        SystemClock.sleep(ViewConfiguration.getDoubleTapTimeout() + 50L)

        // A drag off a tab is no first tap.
        SystemClock.sleep(2)
        val down = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, down, top + 20f)
        left = 320f
        touch(MotionEvent.ACTION_MOVE, down, top + 20f)
        touch(MotionEvent.ACTION_UP, down, top + 20f)
        scene.tabBar = 0
        root.sync()
        layout(0)
        seen.clear()
        left = 196f
        tap(top + 20f)
        check(seen == listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) { "The page lost a tap after a drag" }
        check(sent == listOf(20, 20, 30))
    }

    @Test fun thePageKeepsItsOwnTouches() {
        val seen = mutableListOf<Int>()
        val content = View(activity).apply {
            setOnTouchListener { _, event ->
                seen.add(event.actionMasked)
                true
            }
        }
        page.addView(content)
        scene.tabBar = row.id
        root.sync()
        layout(0)
        val bar = root.getChildAt(1)
        val second = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
        val queued = SystemClock.uptimeMillis()
        SystemClock.sleep(2)
        root.interrupt()
        touch(MotionEvent.ACTION_DOWN, queued, 200f)
        check(seen == listOf(MotionEvent.ACTION_DOWN)) { "A field edit dropped a page touch" }
        touch(second, queued, 200f, 300f)
        check(seen.last() == MotionEvent.ACTION_POINTER_DOWN) { "The page lost its second finger" }
        touch(MotionEvent.ACTION_CANCEL, queued, 200f, 300f)
        SystemClock.sleep(2)
        val next = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, next, 200f)
        touch(second, next, 200f, bar.top + 20f)
        check(seen.last() == MotionEvent.ACTION_CANCEL && posted.isEmpty()) { "A finger on the bar joined a page gesture" }

        // A finger that landed on a tab cannot press what the page shows there later.
        SystemClock.sleep(2)
        val tapped = SystemClock.uptimeMillis()
        val y = bar.top + 20f
        left = 10f
        SystemClock.sleep(2)
        scene.tabBar = 0
        root.sync()
        layout(0)
        seen.clear()
        touch(MotionEvent.ACTION_DOWN, tapped, y)
        check(MotionEvent.ACTION_DOWN !in seen) { "A touch meant for a tab reached the page" }
        touch(MotionEvent.ACTION_UP, tapped, y)
        SystemClock.sleep(2)
        touch(MotionEvent.ACTION_DOWN, SystemClock.uptimeMillis(), y)
        check(MotionEvent.ACTION_DOWN !in seen) { "The second tap of a double tap reached the page" }
        touch(MotionEvent.ACTION_UP, SystemClock.uptimeMillis(), y)
        left += ViewConfiguration.get(activity).scaledDoubleTapSlop + 10f
        check(left < 131f)
        touch(MotionEvent.ACTION_DOWN, SystemClock.uptimeMillis(), y)
        check(seen.last() == MotionEvent.ACTION_DOWN) { "The page lost a tap away from the old one" }
        touch(MotionEvent.ACTION_CANCEL, SystemClock.uptimeMillis(), y)
        left = 40f
        SystemClock.sleep(2)
        val held = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, held, 200f)
        touch(second, held, 200f, y)
        check(seen.last() == MotionEvent.ACTION_POINTER_DOWN) { "An old tap ended a page gesture" }
        touch(MotionEvent.ACTION_CANCEL, held, 200f, y)
        SystemClock.sleep(ViewConfiguration.getDoubleTapTimeout() + 50L)
        val fresh = SystemClock.uptimeMillis()
        touch(MotionEvent.ACTION_DOWN, fresh, y)
        check(seen.last() == MotionEvent.ACTION_DOWN) { "The page lost the space the bar left" }
    }

    @Test fun lastRowMeetsTheBarOrKeyboardAfterRotation() {
        scene.tabBar = row.id
        root.sync()
        val bar = root.getChildAt(1) as BottomNavigationView
        for (slot in listOf(0, 56, 0)) {
            row.flags = FLAG_TAB_BAR or if (slot > 0) FLAG_TAB_SLOT else 0
            rest()
            root.sync()
            for ((w, h, ime) in listOf(Triple(393, 820, 0), Triple(393, 820, 328),
                                      Triple(820, 393, 194), Triple(820, 393, 0))) {
                layout(ime, w, h)
                check(root.childCount == 2 && root.getChildAt(1) === bar && bar.bottom == h)
                val window = samples.last()
                val last = window.height - maxOf(window.bottom, window.keyboard) - slot
                check(last == minOf(bar.top, h - ime).toFloat()) { "Last row ends at $last with $slot reserved, $window" }
            }
        }
    }

    @Test fun aRowTallerThanTheBarLeavesItAtTheEdge() {
        scene.tabBar = row.id
        row.flags = FLAG_TAB_BAR or FLAG_TAB_SLOT
        for (height in listOf(300f, 56f, 300f)) {
            rest()
            row.height = height
            root.sync()
            layout(0)
            val bar = root.getChildAt(1)
            check(bar.bottom == root.height) { "With a row of $height, the bar ends at ${bar.bottom}" }
            check(page.height == minOf(root.height, bar.top + height.toInt())) { "The page is ${page.height} high" }
        }
    }

    @Test fun theKeyboardAndPageResizeInOneSample() {
        scene.tabBar = row.id
        root.sync()
        val bar = root.getChildAt(1)
        bar.layoutParams = bar.layoutParams.apply { height = 62 }
        layout(328)
        fun WindowSample.usable() = height - top - maxOf(bottom, keyboard)
        check(page.height == 758 && samples.last().usable() == 468f) { samples.toString() }
        samples.clear()
        scene.tabBar = 0
        root.sync()
        layout(328)
        check(samples.map { it.usable() } == listOf(468f)) { samples.toString() }
        check(draft.isFocused && draft.selectionStart == 2 && draft.selectionEnd == 4)
    }
}
