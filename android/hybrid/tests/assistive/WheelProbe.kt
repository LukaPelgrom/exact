package exact.android

import android.app.Activity
import android.content.Intent
import android.graphics.Rect
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.EditText
import android.widget.FrameLayout
import exact.android.images.ImageStore
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt

internal fun CanvasProbe.checkWheel() {
    val activity = startActivitySync(
        Intent(targetContext, Activity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
    val density = activity.resources.displayMetrics.density
    val notch = ViewConfiguration.get(activity).scaledVerticalScrollFactor.roundToInt() / density
    val scene = SceneState()
    fun scroller(id: Int, high: Float, content: Float) = SceneNode(id).apply {
        flags = FLAG_SCROLLS
        width = 200f
        height = high
        contentHeight = content
        quietLo = 0f
        quietHi = content
        scene.nodes[id] = this
    }
    val page = scroller(1, 300f, 900f).apply { children = intArrayOf(2) }
    val list = scroller(2, 100f, 100f + notch).apply { parentId = 1 }
    scene.roots = intArrayOf(1)
    val reports = mutableListOf<Pair<Int, Float>>()
    val firstReport = CountDownLatch(1)
    val snapped = CountDownLatch(1)
    lateinit var view: ExactCanvasView
    fun wheel(axis: Float, target: View = view, top: Float = 20f) = turnWheel(target, axis, top)
    fun reveal(id: Int, kind: Int = 1) {
        view.revealRows(ByteBuffer.allocate(24).apply {
            putInt(id).putInt(kind).putInt(0).putInt(0).putInt(0).putInt(0).flip()
        }, true)
        view.onSceneUpdated()
    }
    try {
        onMain {
            view = ExactCanvasView(
                activity, scene, TextMeasurer(density),
                ImageStore(activity, activity.assets, HttpTransport({ error("no requests") }, false), { it }, {}),
                ExactVectorRenderer(activity.assets), ExactThemeState(),
                onPress = { _, _, _ -> },
                onScrollReport = { id, offset ->
                    reports.add(id to offset)
                    if (id == list.id) firstReport.countDown()
                    if (page.reportsScrollX) snapped.countDown()
                },
                onGestureCommit = { _, _, _, _, _ -> }, onLocalScroll = {},
            )
            activity.setContentView(FrameLayout(activity).apply { addView(view) })
        }
        waitForIdleSync()
        onMain {
            list.y = 3 * notch
            list.contentWidth = 500f
            list.children = intArrayOf(5)
            scene.nodes[5] = SceneNode(5).apply {
                parentId = list.id
                width = 100f
                height = 20f
                x = 150f
            }
            // A nested reveal replaces the page offset even when the rail moves first.
            for (handoff in listOf(false, true)) {
                page.scrollY = 0f
                list.scrollX = 0f
                if (handoff) {
                    page.quietHi = 1f
                    check(wheel(-1f) && wheel(-1f))
                    check(turnWheel(view, -1f, notch + 10f, KeyEvent.META_SHIFT_ON) && list.scrollX == notch)
                    view.onScrollReportComplete(page.id, false, 0f, page.contentHeight)
                } else {
                    check(wheel(-1f) && reports.isEmpty())
                }
                reveal(5)
                check(list.scrollX == 150f && page.scrollY == 3 * notch)
                val expected = if (handoff) listOf(1 to notch, 1 to page.scrollY) else listOf(1 to page.scrollY)
                check(reports == expected) { "Reported during reveal with handoff=$handoff: $reports" }
                view.onScrollReportComplete(page.id, true, 0f, 0f)
                reports.clear()
            }
            page.scrollY = 0f
            list.y = 0f
            list.scrollX = 0f
            check(!wheel(1f)) { "Took a wheel turned up at the top" }
            check(wheel(-1f) && list.scrollY == notch) { "Expected $notch, got ${list.scrollY}" }
            check(reports.isEmpty()) { "Reported before the wheel stopped: $reports" }
        }
        check(firstReport.await(5, TimeUnit.SECONDS)) { "Missing final list offset" }
        onMain {
            check(reports == listOf(2 to notch)) { "After the wheel stopped: $reports" }
            check(wheel(-1f) && wheel(-1f) && page.scrollY == 2 * notch) { "The page did not take over" }
            view.onScrollReportComplete(2, true, 0f, 0f)
            check(reports.size == 1) { "Reported while the wheel was turning: $reports" }
            // A finger that lands before the pause ends the wheel's scroll.
            touch(view, MotionEvent.ACTION_DOWN)
            check(reports.last() == 1 to 2 * notch) { "On contact: $reports" }
            check(wheel(-1f) && page.scrollY == 2 * notch) { "The wheel moved the page under a finger" }
            touch(view, MotionEvent.ACTION_UP)
            check(wheel(1f) && page.scrollY == notch) { "The wheel stayed off after the finger lifted" }

            // Back can own a visit before its route has a drawable node.
            scene.entries.add(SceneEntry(
                1L, 0, 1, 0f, 0f, 1, 0, 0, 0,
                selected = true, backGuarded = false, isPlaceholder = false, isBackTop = true,
            ))
            view.onPredictiveBackStarted(ExactPredictiveBack.EDGE_LEFT, 20f, false)
            check(wheel(-1f) && page.scrollY == notch) { "Wheel moved the page during Back without a preview" }
            view.onPredictiveBackCancelled()
            view.onScrollReportComplete(1, true, 0f, 0f)
            check(reports.last() == 1 to notch) { "Back left the wheel report pending" }
            view.onScrollReportComplete(1, true, 0f, 0f)

            // An offset reveal moves just the list. The page must finish reporting first.
            reports.clear()
            check(wheel(-1f) && page.scrollY == 2 * notch)
            reveal(5, kind = 2)
            check(list.scrollY == 0f && reports == listOf(page.id to 2 * notch)) { "List interrupted page: $reports" }
            view.onScrollReportComplete(page.id, true, 0f, 0f)
            check(reports.last() == list.id to 0f) { "Missing list report: $reports" }
            view.onScrollReportComplete(list.id, true, 0f, 0f)

            check(wheel(1f) && page.scrollY == notch)
            val direct = view.onPredictiveBackInvoked()
            check(direct > 0 && !view.isScrolling) { "Direct Back left the wheel running" }
            view.onPredictiveBackCommitSettled(direct, false)
            view.onScrollReportComplete(page.id, true, 0f, 0f)

            view.onPredictiveBackStarted(ExactPredictiveBack.EDGE_LEFT, 20f, false)
            val swipe = view.onPredictiveBackInvoked()
            check(swipe > 0 && wheel(-1f) && page.scrollY == notch) { "Wheel moved during Back commit to ${page.scrollY}" }
            view.onPredictiveBackCommitSettled(swipe, false)

            val edit = ExactFieldHost.ExactEditText(activity)
            edit.setText("line\n".repeat(40))
            val size = View.MeasureSpec.makeMeasureSpec((120 * density).roundToInt(), View.MeasureSpec.EXACTLY)
            edit.measure(size, size)
            edit.layout(0, 0, edit.measuredWidth, edit.measuredHeight)
            edit.viewportClip = Rect(0, 0, edit.width, edit.height / 2)
            check(!wheel(-1f, edit, top = 100f) && edit.scrollY == 0) { "Scrolled a field from outside its viewport" }
            check(wheel(-1f, edit) && edit.scrollY > 0) { "The field did not scroll" }

            page.contentWidth = page.width + 4 * notch
            page.scrollFlags = 2
            val port = ByteBuffer.allocate(18).put(1).put(1)
            scene.readSnap(page.id, 32, port.apply { rewind() })
            val card = ByteBuffer.allocate(23)
                .putInt(page.id).put(1).put(0).put(0).putFloat(2 * notch)
            scene.readSnap(3, 64, card.apply { rewind() })
            check(turnWheel(view, -1f, 150f, KeyEvent.META_SHIFT_ON) && page.scrollX == notch)
        }
        check(snapped.await(5, TimeUnit.SECONDS)) { "Missing report after wheel snap" }
        onMain {
            check(page.scrollX == 2 * notch && reports.last() == page.id to page.scrollX) { "After snap: $reports" }
            view.onScrollReportComplete(page.id, true, 0f, 0f)
            check(turnWheel(view, -1f, 150f, KeyEvent.META_SHIFT_ON))
            // The list is already aligned away from the snap point. The timer must not pull it back.
            list.x = page.scrollX
            list.y = page.scrollY
            reveal(list.id)
            check(!view.isScrolling && page.scrollX == 3 * notch) { "An aligned reveal left the wheel running" }
            view.onScrollReportComplete(page.id, true, 0f, 0f)
            check(turnWheel(view, -1f, 150f, KeyEvent.META_SHIFT_ON))
            val request = ScrollRequest(page.generation, notch, null, scene.applyStamp, true, null)
            scene.scrollRequests = hashMapOf(page.id to request)
            page.applyScrollBounds(null, request, false)
            view.applyAuthoredScroll()
            check(!view.isScrolling && page.scrollX == notch) { "Wheel still owns the offset after an app write" }
        }
        checkNativeWheel(activity, scene, view, page, notch)
        onMain {
            page.children = intArrayOf()
            page.scrollY = 0f
            checkSheetWheel(activity, view, page, notch, null)
            checkSheetWheel(activity, view, page, notch, SheetDetentState())
        }
    } finally {
        onMain(activity::finish)
    }
}

private fun checkSheetWheel(
    activity: Activity, view: ExactCanvasView, page: SceneNode, notch: Float, detents: SheetDetentState?,
) {
    val back = SheetPredictiveBackState()
    val card = SheetCardLayout(
        activity, detents, canDrag = { false }, canDismiss = { true },
        isBlockedByPredictiveBack = { back.blocksInteraction },
        resolveStopsPx = { intArrayOf() }, availableHeightPx = { 800 },
        onApplyHeightPx = {}, onDragDismiss = {},
    )
    card.mountCanvas(view, restoring = true)
    activity.setContentView(card)
    val size = View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY)
    card.measure(size, size)
    card.layout(0, 0, 800, 800)
    for (reduced in listOf(false, true)) {
        check(turnWheel(card, -1f, 50f) && view.isScrolling && page.scrollY == notch)
        back.startOnCanvas(view, 0, reduced, dismissable = true)
        check(!view.isScrolling) { "Sheet Back left a wheel step pending with reduced motion $reduced" }
        check(turnWheel(card, -1f, 50f) && page.scrollY == notch) { "The sheet moved during Back" }
        back.onCancelled(SystemClock.uptimeMillis())
        check(turnWheel(card, 1f, 50f) && page.scrollY == 0f)
    }
    card.content.removeView(view)
}

private fun CanvasProbe.checkNativeWheel(activity: Activity, scene: SceneState, canvas: ExactCanvasView, page: SceneNode, notch: Float) {
    lateinit var host: ExactNativeViewHost
    lateinit var root: FrameLayout
    var takes = true
    var offered = 0
    var held = false
    onMain {
        root = canvas.parent as FrameLayout
        page.children = intArrayOf(4)
        scene.nodes[4] = SceneNode(4).apply {
            parentId = page.id
            kind = KIND_NATIVE_VIEW
            x = page.scrollX
            y = page.scrollY
            width = 120f
            height = 120f
        }
        scene.nativeViewIds = hashSetOf(4)
        host = ExactNativeViewHost(
            activity, activity.packageName, root, scene, canvas, onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { context ->
                object : ExactModule(context) {
                    override val views = mapOf("test-view" to ExactNativeFactory { _, _, events ->
                        object : ExactNativeInstance(events) {
                            override val view = View(activity).apply {
                                setOnTouchListener { _, event ->
                                    held = event.actionMasked == MotionEvent.ACTION_DOWN
                                    true
                                }
                                setOnGenericMotionListener { _, _ ->
                                    offered++
                                    takes
                                }
                            }
                            override fun setProps(props: Map<String, String>) {}
                        }
                    })
                }
            },
        )
        host.shared.specs[4] = NativeViewSpec("test-view", "{}")
        host.sync(failClosed = true)
    }
    try {
        waitForIdleSync()
        onMain {
            check(turnWheel(root, -1f, 50f) && offered == 1 && page.scrollY == notch) { "Native view missed the wheel" }
            takes = false
            check(turnWheel(root, -1f, 50f) && offered == 2 && page.scrollY == 2 * notch) { "Native handoff failed" }
            touch(root, MotionEvent.ACTION_DOWN)
            check(held && turnWheel(root, -1f, 200f) && page.scrollY == 3 * notch) { "A native contact blocked the page" }
            touch(root, MotionEvent.ACTION_UP)
            check(!held)
            page.scrollY = page.maxScrollY
            check(!turnWheel(root, -1f, 200f)) { "Native host took a wheel at the page edge" }
            root.removeView(canvas)
            check(!canvas.isScrolling) { "A detached canvas kept its wheel timer" }
        }
    } finally {
        onMain(host::onDestroy)
    }
}

private fun touch(target: View, action: Int) {
    val now = SystemClock.uptimeMillis()
    val at = 20f * target.resources.displayMetrics.density
    val event = MotionEvent.obtain(now, now, action, at, at, 0)
    event.source = InputDevice.SOURCE_TOUCHSCREEN
    target.dispatchTouchEvent(event)
    event.recycle()
}

private fun turnWheel(target: View, axis: Float, top: Float, modifiers: Int = 0): Boolean {
    val density = target.resources.displayMetrics.density
    val now = SystemClock.uptimeMillis()
    val pointer = MotionEvent.PointerProperties().apply { toolType = MotionEvent.TOOL_TYPE_MOUSE }
    val at = MotionEvent.PointerCoords().apply {
        x = 20f * density
        y = top * density
        setAxisValue(MotionEvent.AXIS_VSCROLL, axis)
    }
    val event = MotionEvent.obtain(
        now, now, MotionEvent.ACTION_SCROLL, 1, arrayOf(pointer), arrayOf(at),
        modifiers, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_MOUSE, 0,
    )
    return target.dispatchGenericMotionEvent(event).also { event.recycle() }
}

// The text scrolls first, then the page. Neither may leave the editor stale or move its text back.
internal fun CanvasProbe.checkFieldWheel() {
    val activity = startActivitySync(
        Intent(targetContext, Activity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
    val scene = SceneState()
    val page = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        width = 300f
        height = 400f
        contentHeight = 1200f
        children = intArrayOf(2)
    }
    scene.nodes[1] = page
    scene.nodes[2] = SceneNode(2).apply {
        kind = KIND_FIELD
        parentId = 1
        flags = FLAG_FIELD_MULTILINE
        text = List(20) { "line $it" }.joinToString("\n")
        fieldHints = FieldHints(0, 0)
        width = 280f
        height = 300f
    }
    scene.roots = intArrayOf(1)
    scene.scrollableIds.add(1)
    scene.editableIds.add(2)
    lateinit var content: FieldScrollLayout
    lateinit var fields: ExactFieldHost
    lateinit var edit: EditText
    fun frame(block: () -> Unit) {
        val drawn = CountDownLatch(1)
        onMain {
            block()
            content.viewTreeObserver.registerFrameCommitCallback { drawn.countDown() }
        }
        check(drawn.await(5, TimeUnit.SECONDS)) { "Missing editor frame" }
    }
    try {
        frame {
            content = FieldScrollLayout(activity)
            val canvas = ExactCanvasView(
                activity, scene, TextMeasurer(activity.resources.displayMetrics.density),
                ImageStore(activity, activity.assets, HttpTransport({ error("no requests") }, false), { it }, {}),
                ExactVectorRenderer(activity.assets), ExactThemeState(),
                onPress = { _, _, _ -> }, onScrollReport = { _, _ -> },
                onGestureCommit = { _, _, _, _, _ -> }, onLocalScroll = { fields.sync(false) },
            )
            content.addView(canvas)
            fields = ExactFieldHost(
                activity, activity.packageName, content, scene, canvas,
                onDispatchText = { _, _, _, _, _, _ -> error("unexpected edit") },
                onDispatchSubmit = { _, _, _, _, _, _ -> error("unexpected submit") },
                onDispatchFocus = { _, _, _, _ -> },
            )
            fields.sync(false)
            activity.setContentView(content)
            edit = content.getChildAt(1) as EditText
        }
        frame { check(turnWheel(content, -1f, 100f) && edit.scrollY > 0 && page.scrollY == 0f) }
        var end = 0
        frame {
            check(!edit.isDirty) { "The scrolled text was not drawn" }
            repeat(40) { if (page.scrollY == 0f) turnWheel(content, -1f, 100f) }
            check(page.scrollY > 0f && !edit.canScrollVertically(1)) { "The page did not follow the text" }
            end = edit.scrollY
        }
        onMain { check(edit.scrollY == end) { "Moving the page scrolled the text from $end to ${edit.scrollY}" } }
    } finally {
        onMain(activity::finish)
    }
}
