package exact.android

import android.app.Activity
import android.app.Instrumentation
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
import android.graphics.RenderNode
import android.graphics.drawable.ColorDrawable
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.widget.EditText
import exact.android.images.ImageStore
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.roundToInt

// Run in a separate process so the test reads the tree through Android's accessibility service.
class ProbeActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val scene = SceneState()
        fun node(id: Int, parent: Int, vararg children: Int) = SceneNode(id).apply {
            parentId = parent
            this.children = children
            width = 200f
            height = 100f
            scene.nodes[id] = this
        }
        scene.roots = intArrayOf(1, 8)
        node(1, 0, 2, 5, 6, 7).apply {
            testId = "products"
            flags = FLAG_SCROLLS
            contentWidth = 360f
            contentHeight = 180f
        }
        node(2, 1, 3).apply {
            flags = FLAG_PRESSABLE
            width = 120f
        }
        node(3, 2, 4) // Layout only. The label's accessible parent is the button.
        fun label(id: Int, parent: Int, name: String) = node(id, parent).apply {
            kind = KIND_TEXT
            text = name
            fontSize = 18f
            textColor = android.graphics.Color.BLACK
            width = 96f
            height = 32f
        }
        val add = label(4, 3, "Add")
        label(5, 1, "Details").x = 240f
        label(6, 1, "Shipping").y = 120f
        node(7, 1).apply {
            kind = KIND_FIELD
            text = "Quantity"
            fieldHints = FieldHints(0, 0)
            x = 160f
            y = 120f
            width = 64f
            height = 48f
        }
        scene.editableIds.add(7)
        label(8, 0, "Total").y = 160f
        lateinit var fields: ExactFieldHost
        val images = ImageStore(this, assets, HttpTransport({ error("no requests") }, false), { it }, {})
        lateinit var canvas: ExactCanvasView
        canvas = ExactCanvasView(
            this, scene, TextMeasurer(resources.displayMetrics.density), images,
            vectors = ExactVectorRenderer(assets),
            themeState = ExactThemeState(),
            onPress = { _, id, _ ->
                check(id == 2)
                add.text = "Added"
                scene.revision++
                canvas.onSceneUpdated()
            },
            onScrollReport = { _, _ -> },
            onGestureCommit = { _, _, _, _, _ -> },
            onLocalScroll = { fields.sync(false) },
        )
        val card = SheetCardLayout(
            this, null, canDrag = { false }, canDismiss = { false },
            isBlockedByPredictiveBack = { false }, resolveStopsPx = { intArrayOf() },
            availableHeightPx = { 0 }, onApplyHeightPx = {}, onDragDismiss = {},
        )
        card.mountCanvas(canvas, restoring = false)
        fields = ExactFieldHost(
            this, packageName, card.content, scene, canvas,
            onDispatchText = { _, _, _, _, _, _ -> error("unexpected edit") },
            onDispatchSubmit = { _, _, _, _, _, _ -> error("unexpected submit") },
            onDispatchFocus = { _, _, _, _ -> },
        )
        fields.sync(false)
        setContentView(card)
    }
}

class CanvasProbe : Instrumentation() {
    override fun onCreate(arguments: Bundle?) = start()

    override fun onStart() {
        val run = runCatching {
            var fields: Result<Unit>? = null
            runOnMainSync {
                fields = runCatching {
                    checkDefaultSheetDrag(targetContext)
                    checkFieldScrolling(targetContext)
                    checkFieldScrolling(targetContext, sheet = true)
                }
            }
            checkNotNull(fields).getOrThrow()
            uiAutomation.serviceInfo = uiAutomation.serviceInfo.apply {
                flags = flags or android.accessibilityservice.AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE
            }
            targetContext.startActivity(
                Intent(targetContext, ProbeActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            val button = checkNotNull(label("Add", focusedParent = true).parent) { "Missing virtual button parent" }
            check(button.isClickable && button.text.toString() == "Add")
            val products = checkNotNull(button.parent)
            val canvas = checkNotNull(label("Total").parent)
            check(products.isScrollable && products.parent == canvas)
            check(!canvas.isFocusable) { "A focusable canvas groups standalone labels into the host" }
            check(quantity()?.isVisibleToUser != true) { "Field below the viewport is visible" }
            check(button.performAction(AccessibilityNodeInfo.ACTION_CLICK))
            val start = checkNotNull(label("Added").parent?.parent)
            check(AccessibilityAction.ACTION_SCROLL_RIGHT in start.actionList)
            check(AccessibilityAction.ACTION_SCROLL_DOWN in start.actionList)
            check(AccessibilityAction.ACTION_SCROLL_LEFT !in start.actionList)
            check(start.performAction(AccessibilityAction.ACTION_SCROLL_RIGHT.id))
            val end = checkNotNull(label("Details").parent)
            check(!button.performAction(AccessibilityNodeInfo.ACTION_CLICK)) // Scrolled out of view.
            check(AccessibilityAction.ACTION_SCROLL_LEFT in end.actionList)
            check(AccessibilityAction.ACTION_SCROLL_RIGHT !in end.actionList)
            check(!end.performAction(AccessibilityAction.ACTION_SCROLL_RIGHT.id))
            check(end.performAction(AccessibilityAction.ACTION_SCROLL_LEFT.id))
            val restored = checkNotNull(label("Added").parent?.parent)
            check(restored.performAction(AccessibilityAction.ACTION_SCROLL_DOWN.id))
            val bottom = checkNotNull(label("Shipping").parent)
            val editor = checkNotNull(quantity())
            val visible = Rect().also { editor.getBoundsInScreen(it) }
            val viewport = Rect().also { bottom.getBoundsInScreen(it) }
            check(editor.isVisibleToUser && viewport.contains(visible) && visible.right == viewport.right) {
                "Expected field clipped to $viewport, got $visible"
            }
            check(AccessibilityAction.ACTION_SCROLL_UP in bottom.actionList)
            check(!bottom.performAction(AccessibilityAction.ACTION_SCROLL_DOWN.id))
            check(bottom.performAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD))
            label("Added")
        }
        val result = Bundle()
        result.putString("result", run.exceptionOrNull()?.stackTraceToString() ?: "passed")
        finish(if (run.isSuccess) Activity.RESULT_OK else Activity.RESULT_CANCELED, result)
    }

    private fun quantity() = uiAutomation.rootInActiveWindow
        ?.findAccessibilityNodeInfosByText("Quantity")?.singleOrNull { it.className == "android.widget.EditText" }

    private fun label(text: String, focusedParent: Boolean = false): AccessibilityNodeInfo {
        val deadline = SystemClock.uptimeMillis() + 5000
        do {
            uiAutomation.rootInActiveWindow?.let { root ->
                find(root, text)?.let { if (!focusedParent || it.parent?.isAccessibilityFocused == true) return it }
            }
            SystemClock.sleep(50)
        } while (SystemClock.uptimeMillis() < deadline)
        error("No visible label $text with focusedParent=$focusedParent")
    }

    private fun find(node: AccessibilityNodeInfo, text: String): AccessibilityNodeInfo? {
        if (node.className == "android.widget.TextView" && node.text?.toString() == text) return node
        for (i in 0 until node.childCount) {
            val child = node.getChild(i) ?: continue
            find(child, text)?.let { return it }
        }
        return null
    }
}

internal fun checkDefaultSheetDrag(context: Context) {
    val density = context.resources.displayMetrics.density
    fun px(dp: Int) = (dp * density).roundToInt()
    val state = SheetDetentState().apply { sync("", GRABBER_AUTO) }
    val available = px(800)
    val stops = state.resolveStopsPx(106f, available, density)
    var height = stops.single()
    var requests = 0
    val card = SheetCardLayout(
        context, state, canDrag = { state.canDrag }, canDismiss = { state.canDismiss },
        isBlockedByPredictiveBack = { false },
        resolveStopsPx = { stops },
        availableHeightPx = { available },
        onApplyHeightPx = { height = it },
        onDragDismiss = { requests++ },
    )
    card.syncGrabber(
        state.grabberVisible, android.graphics.Color.BLACK, false,
        state.handleInsetPx(106f, available, density),
    )
    fun exact(size: Int) = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)
    card.measure(exact(px(390)), exact(height))
    card.layout(0, 0, px(390), height)
    check(!card.isImportantForAccessibility) { "The card exposes an unnamed action around the sheet" }
    check(card.content.top == px(28) && card.content.height == ceil(106f * density).toInt())
    val start = SystemClock.uptimeMillis()
    fun send(action: Int, ms: Long, y: Int) {
        val event = MotionEvent.obtain(start, start + ms, action, card.width / 2f, px(y).toFloat(), 0)
        try {
            check(card.dispatchTouchEvent(event))
        } finally {
            event.recycle()
        }
    }
    send(MotionEvent.ACTION_DOWN, 0, 80)
    send(MotionEvent.ACTION_UP, 10, 80)
    check(requests == 0)
    send(MotionEvent.ACTION_DOWN, 20, 10)
    send(MotionEvent.ACTION_MOVE, 40, 50)
    check(abs(height - (stops.single() - px(40))) <= 1 && requests == 0)
    send(MotionEvent.ACTION_MOVE, 80, 100)
    send(MotionEvent.ACTION_UP, 100, 100)
    check(requests == 1)
}

internal fun checkFieldScrolling(context: Context, sheet: Boolean = false) {
    val density = context.resources.displayMetrics.density
    fun px(dp: Int) = (dp * density).roundToInt()
    val scene = SceneState()
    scene.roots = intArrayOf(1, 3)
    val port = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        width = 300f
        height = 320f
        contentHeight = 440f
        children = intArrayOf(2)
    }
    scene.nodes[1] = port
    scene.scrollableIds.add(1)
    scene.nodes[2] = SceneNode(2).apply {
        kind = KIND_FIELD
        parentId = 1
        text = "Editor"
        fieldHints = FieldHints(0, 0, scrollMarginBottom = 20f)
        y = if (sheet) 4f else 240f
        width = 280f
        height = 48f
    }
    scene.editableIds.add(2)
    val presses = mutableListOf<Int>()
    val holds = mutableListOf<Int>()
    val row = SceneNode(3).apply {
        width = 300f
        height = 96f
        y = port.height
        children = intArrayOf(4)
    }
    val footer = SceneNode(4).apply {
        parentId = row.id
        flags = FLAG_PRESSABLE
        kind = KIND_PRESSABLE
        width = row.width
        height = row.height
        bgColor = android.graphics.Color.BLACK
    }
    scene.nodes[row.id] = row
    scene.nodes[footer.id] = footer
    var dragged = 0
    var dismissals = 0
    val card = if (sheet) {
        val detents = SheetDetentState()
        detents.sync("medium large", GRABBER_AUTO)
        SheetCardLayout(
            context, detents, canDrag = { true }, canDismiss = { true },
            isBlockedByPredictiveBack = { false },
            resolveStopsPx = { intArrayOf(px(420), px(640)) },
            availableHeightPx = { px(640) },
            onApplyHeightPx = { dragged = it },
            onDragDismiss = { dismissals++ },
        )
    } else null
    val content = card?.content ?: FieldScrollLayout(context)
    val root = card ?: content
    lateinit var fields: ExactFieldHost
    val canvas = ExactCanvasView(
        context, scene, TextMeasurer(density),
        ImageStore(context, context.assets, HttpTransport({ error("no requests") }, false), { it }, {}),
        ExactVectorRenderer(context.assets), ExactThemeState(),
        onPress = { _, id, _ -> presses.add(id) },
        onScrollReport = { _, _ -> },
        onGestureCommit = { _, id, _, kind, _ ->
            check(kind == 15)
            holds.add(id)
        },
        onLocalScroll = { fields.sync(false) },
    )
    content.addView(canvas)
    fields = ExactFieldHost(
        context, context.packageName, content, scene, canvas,
        onDispatchText = { _, _, _, _, _, _ -> error("unexpected edit") },
        onDispatchSubmit = { _, _, _, _, _, _ -> error("unexpected submit") },
        onDispatchFocus = { _, _, _, _ -> },
    )
    fun layout() {
        val size = View.MeasureSpec.makeMeasureSpec(px(420), View.MeasureSpec.EXACTLY)
        root.measure(size, size)
        root.layout(0, 0, px(420), px(420))
    }
    fields.sync(false)
    val covered = content.getChildAt(1) as EditText
    check(covered.requestFocus())
    covered.setSelection(6, 3)
    port.flags = FLAG_SCROLLS or FLAG_COVERED
    fields.sync(false)
    check(covered.parent == null)
    port.flags = FLAG_SCROLLS
    fields.sync(false)
    layout()
    val edit = content.getChildAt(1) as EditText
    check(edit !== covered && edit.isFocused)
    check(edit.selectionStart == 6 && edit.selectionEnd == 3) {
        "Remount collapsed the backward selection"
    }
    check(edit.requestFocus())
    class Stroke(val y: Float) {
        private val start = SystemClock.uptimeMillis()
        fun send(action: Int, t: Long, dy: Int, dx: Int = 0, returnToStart: Boolean = false) {
            val event = MotionEvent.obtain(start, start + t, action, px(100 + dx).toFloat(), y + dy, 0)
            try {
                if (returnToStart) event.addBatch(start + t + 1, px(100).toFloat(), y, 1f, 1f, 0)
                event.source = InputDevice.SOURCE_TOUCHSCREEN
                check(root.dispatchTouchEvent(event))
            } finally {
                event.recycle()
            }
            layout()
        }
    }
    fun drag(
        distance: Int,
        delay: Long = 0,
        across: Int = 0,
        firstPx: Int = px(distance / 2),
        holdBeforeRelease: Long? = null,
    ): Int = with(Stroke((edit.top + edit.bottom) * 0.5f)) {
        send(MotionEvent.ACTION_DOWN, 0, 0)
        send(MotionEvent.ACTION_MOVE, delay + 20, firstPx, across / 2)
        send(MotionEvent.ACTION_MOVE, delay + 40, px(distance), across)
        val height = dragged
        val end = if (holdBeforeRelease == null) MotionEvent.ACTION_CANCEL else MotionEvent.ACTION_UP
        send(end, delay + 60 + (holdBeforeRelease ?: 0), px(distance), across)
        card?.cancelDetentAnimation()
        height
    }
    if (sheet) {
        // The sheet owns the top band even when a move lands exactly on the threshold.
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        for (first in listOf(slop, slop + px(8))) {
            dragged = 0
            val height = drag(-64, firstPx = -first)
            check(port.scrollY == 0f && abs(height - px(484)) <= 1) {
                "First move $first px scrolled the form by ${port.scrollY} and sized the sheet to $height"
            }
        }
        // A quick pull dismisses the sheet only if the finger lifts while still moving.
        check(abs(drag(48, holdBeforeRelease = 500) - px(372)) <= 1)
        check(dismissals == 0)
        drag(48, holdBeforeRelease = 0)
        check(dismissals == 1)
        scene.nodes[2]!!.y = 240f
        scene.revision++
        fields.sync(false)
        layout()
    }
    drag(-64, delay = ViewConfiguration.getLongPressTimeout().toLong())
    check(port.scrollY == 0f)
    drag(-64, across = 96)
    check(port.scrollY == 0f)
    drag(-64)
    check(abs(port.scrollY - 64f) < 1f) { "A drag from the field moved the form by ${port.scrollY}" }
    drag(64)
    check(abs(port.scrollY) < 1f)
    port.height = 200f
    row.y = port.height
    scene.revision++
    fields.sync(false)
    layout()
    check(edit.parent === content && edit.isFocused && abs(edit.bottom - px(180)) <= 1) {
        "Expected 20 dp below the editor at offset ${port.scrollY}"
    }
    drag(32)
    check(abs(port.scrollY - 76f) < 1f) { "Focus overrode a later drag" }
    fun tap(travel: Int, hold: SceneNode? = null) = with(Stroke(px(248).toFloat())) {
        send(MotionEvent.ACTION_DOWN, 0, 0)
        send(MotionEvent.ACTION_MOVE, 10, px(travel), returnToStart = true)
        if (hold != null) canvas.commitGesture(hold.id, 15, "")
        send(MotionEvent.ACTION_UP, 20, 0)
    }
    tap(32)
    check(presses.isEmpty()) { "A move out and back in one batch pressed the footer" }
    tap(1, hold = footer)
    tap(1, hold = row)
    check(holds == listOf(footer.id, row.id) && presses.isEmpty()) {
        "Holding the footer and its row delivered holds $holds and taps $presses"
    }
    tap(1)
    check(presses == listOf(footer.id))

    // Half of the editor crosses a fixed header. Only the native view paints green.
    port.y = 56f
    row.y = port.y + port.height
    scene.nodes.getValue(2).y = 16f
    port.scrollY = 40f
    fields.sync(false)
    layout()
    check(abs(edit.top - px(32)) <= 1 && edit.isFocused)
    edit.setBackgroundColor(Color.GREEN)
    val pixels = Bitmap.createBitmap(px(80), px(96), Bitmap.Config.ARGB_8888)
    val target = Canvas(pixels)
    pixels.eraseColor(Color.RED)
    content.draw(target)
    val headerClear = pixels.getPixel(px(64), px(48)) == Color.RED
    pixels.eraseColor(Color.RED)
    canvas.draw(target)
    val inContent = pixels.getPixel(px(64), px(64)) == Color.GREEN
    check(headerClear && inContent) { "Header clear: $headerClear, editor in scroll content: $inContent" }
    val down = MotionEvent.obtain(0, 0, MotionEvent.ACTION_DOWN, px(64).toFloat(), px(16).toFloat(), 0)
    try {
        check(!edit.dispatchTouchEvent(down)) { "Clipped editor took a header tap" }
    } finally {
        down.recycle()
    }
    port.scrollY = 0f
    fields.sync(false)
    layout()
    check(edit.clipBounds == null && edit.isFocused && abs(edit.top - px(72)) <= 1)

    if (Build.VERSION.SDK_INT >= 31 && android.animation.ValueAnimator.areAnimatorsEnabled()) {
        // The unattached editor draws directly into its parent's recording.
        // A screen-sized recording would stretch the fixed header too.
        for (bottom in listOf(false, true)) {
            port.scrollY = if (bottom) port.maxScrollY else 0f
            scene.nodes.getValue(2).y = if (bottom) 376f else 16f
            fields.sync(false)
            layout()
            val start = SystemClock.uptimeMillis()
            fun pull(action: Int, ms: Long, y: Int) {
                val event = MotionEvent.obtain(start, start + ms, action, px(290).toFloat(), px(y).toFloat(), 0)
                try {
                    check(canvas.onTouchEvent(event))
                } finally {
                    event.recycle()
                }
            }
            pull(MotionEvent.ACTION_DOWN, 0, 156)
            pull(MotionEvent.ACTION_MOVE, 20, if (bottom) 100 else 212)
            var draws = 0
            edit.background = object : ColorDrawable(Color.GREEN) {
                override fun draw(target: Canvas) {
                    check(target.width == px(300) && target.height == px(200)) {
                        "Editor drawn in ${target.width} by ${target.height} outside its viewport"
                    }
                    draws++
                    super.draw(target)
                }
            }
            val frame = RenderNode("frame")
            val recording = frame.beginRecording(content.width, content.height)
            try {
                content.draw(recording)
            } finally {
                frame.endRecording()
                pull(MotionEvent.ACTION_CANCEL, 40, 156)
            }
            check(draws == 1) { "Expected one editor in the stretched viewport, saw $draws" }
        }
    }
}
