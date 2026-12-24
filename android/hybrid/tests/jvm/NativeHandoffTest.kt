package exact.android

import android.content.Context
import android.view.InputDevice
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.VelocityTracker.Sample
import android.view.View
import android.widget.EditText
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal object NativeHandoffTest {
    private class Fixture(val context: Context) {
        val scene = SceneState().apply { roots = intArrayOf(1) }
        val canvas = ExactCanvasView(context)
        val pane = SceneNode(1).apply {
            generation = 1
            width = 200f
            height = 200f
            contentHeight = 600f
            flags = FLAG_SCROLLS
            children = intArrayOf(2)
            motion = CanvasMotion(0, 0, 15, 0f, 0f, 1f, null)
            scene.nodes[id] = this
        }
        val child = SceneNode(2).apply {
            kind = KIND_NATIVE_VIEW
            generation = 1
            parentId = pane.id
            width = 60f
            height = 60f
            scene.nodes[id] = this
        }
        val route = NativeHandoff(scene, canvas, child.id)

        fun drag(
            dx: Float = 45f,
            dy: Float = 0f,
            secondPointer: Boolean = false,
            afterDown: () -> Unit = {},
            onMove: (ExactNativeContainer) -> Unit = {},
        ): List<String> {
            val calls = ArrayList<String>()
            val container = ExactNativeContainer(context)
            container.handoff = route
            container.setSizeForTest(60, 60)
            container.addView(object : View(context) {
                override fun onTouchEvent(ev: MotionEvent): Boolean {
                    calls.add("child:" + ev.actionMasked)
                    if (ev.actionMasked == MotionEvent.ACTION_MOVE) onMove(container)
                    return true
                }
            })
            container.forwardTouchToCanvas = {
                calls.add("canvas:" + it.actionMasked)
                true
            }
            fun send(action: Int, x: Float, y: Float) {
                val event = MotionEvent.obtain(1L, 10L, action, x, y, 0)
                check(container.dispatchTouchEvent(event))
                event.recycle()
            }
            send(MotionEvent.ACTION_DOWN, 10f, 10f)
            afterDown()
            if (secondPointer) send(MotionEvent.ACTION_POINTER_DOWN, 11f, 10f)
            send(MotionEvent.ACTION_MOVE, 10f + dx, 10f + dy)
            send(MotionEvent.ACTION_UP, 10f + dx, 10f + dy)
            return calls
        }
    }

    fun vertical(context: Context): NativeHandoff = Fixture(context).route

    fun runAll() {
        val retained = listOf("child:0", "child:2", "child:1")
        val transferred = listOf("child:0", "child:2", "canvas:0", "child:3", "canvas:2", "canvas:1")
        with(Fixture(Context())) {
            check(drag(secondPointer = true) == listOf("child:0", "child:5", "child:2", "child:1"))
            check(drag() == transferred)
            check(drag(13f, 12f) == transferred) { "A pan crosses radial slop" }
            check(drag(12f, 13f) == retained) { "A list waits for vertical slop" }
            check(drag(12f, 10f) == retained)
        }
        val scrolled = listOf("child:0", "canvas:0", "child:3", "canvas:2", "canvas:1")
        check(Fixture(Context()).drag(0f, -45f) == scrolled)
        // Identity transforms are omitted from the scene. Their presence alone must never
        // change which mounted ancestor can take the original contact.
        with(Fixture(Context())) {
            val shifted = CanvasMotion(0, 0, 0, 1f, 0f, 1f, null)
            check(drag(afterDown = { child.motion = shifted }) == transferred)
            check(drag(afterDown = { child.motion = null }) == transferred)
            check(drag(0f, -45f, afterDown = { child.motion = shifted }) == scrolled)
            check(drag(0f, -45f, afterDown = { child.motion = null }) == scrolled)
        }
        check(Fixture(Context()).drag(3f) == retained)
        check(Fixture(Context()).drag { it.requestDisallowInterceptTouchEvent(true) } == retained)
        with(Fixture(Context())) {
            check(drag(afterDown = { pane.generation++ }) == retained)
            check(drag(afterDown = { child.mountedAt++ }) == retained)
            check(drag(afterDown = { scene.generation++ }) == retained)
            check(drag(afterDown = { canvas.renderRootOverride = pane.id }) == retained)
            check(drag { pane.mountedAt++ } == retained)
            check(drag(0f, 45f, afterDown = { pane.mountedAt++ }) == retained)
            val listener = pane.motion
            pane.motion = null
            check(drag(afterDown = { pane.motion = listener }) == retained)
            pane.flags = FLAG_SCROLLS or FLAG_DISABLED
            check(drag(afterDown = { pane.flags = FLAG_SCROLLS }) == retained)
            pane.textFlags = 32
            check(drag(afterDown = { pane.textFlags = 0 }) == retained)
            pane.inert = true
            check(drag(afterDown = { pane.inert = false }) == retained)
            check(drag(afterDown = { scene.revision++ }) == transferred)
        }
        with(Fixture(Context())) {
            check(drag(afterDown = { scene.roots = intArrayOf(3) }) == retained)
            scene.roots = intArrayOf(1)
            check(drag(afterDown = { child.parentId = 3 }) == retained)
        }
        with(Fixture(Context())) {
            val wrapper = SceneNode(3).apply {
                parentId = pane.id
                children = intArrayOf(child.id)
                width = pane.width
                height = pane.height
                scene.nodes[id] = this
            }
            child.parentId = wrapper.id
            pane.children = intArrayOf(wrapper.id)
            check(drag() == transferred)
            check(drag(afterDown = { wrapper.gestureSpec = "pan" }) == retained)
            check(drag(afterDown = { wrapper.gestureSpec = "" }) == retained)
            val handle = CanvasMotion(HEIGHT_HANDLE, 1, 0, 0f, 0f, 1f, null)
            check(drag(afterDown = { wrapper.motion = handle }) == retained)
            check(drag(afterDown = { wrapper.motion = handle.copy(kind = PHOTO_HANDLE) }) == retained)
            wrapper.motion = null
            check(drag(afterDown = { wrapper.isReorderHandle = true }) == retained)
            check(drag(afterDown = { wrapper.reorderHandleDisabled = true }) == retained)
            check(drag(afterDown = { wrapper.reorderRowNode = 4 }) == retained)
            check(drag(afterDown = { wrapper.reorderListNode = 5 }) == retained)
        }
        splitStreams()
        wholeSnapshotDuringContact()
        failedPublicationDuringContact()
        stationaryReleaseAfterRelocation()
        panVelocityAfterHandoff()
        clippedFieldEdge()
        fieldUnderAButton()
        scrolledFieldEdge()
        fieldInOffsetSheet()
        fieldInOffsetSheet(overCoveredPage = true)
        fieldInPanOnlySheet()
        nativeInMovingSheet()
        nativeContactEnds()
        detachedField()
        pendingFieldContact()
    }

    private fun splitStreams() {
        for ((first, other) in listOf(0 to 2, 2 to 0, 2 to 3)) {
            var owner = -1
            var delivered = 0
            fun send(from: Int, action: Int, accept: Boolean = true) =
                routeCanvasTouch(owner, from, action, { owner = it }) {
                    delivered++
                    accept
                }
            check(!send(first, MotionEvent.ACTION_DOWN, false))
            check(!send(first, MotionEvent.ACTION_MOVE))
            check(send(first, MotionEvent.ACTION_DOWN))
            check(!send(other, MotionEvent.ACTION_DOWN))
            check(!send(other, MotionEvent.ACTION_MOVE))
            check(!send(other, MotionEvent.ACTION_CANCEL))
            check(!send(other, MotionEvent.ACTION_UP))
            check(send(first, MotionEvent.ACTION_MOVE))
            check(send(first, MotionEvent.ACTION_UP))
            check(owner == -1 && delivered == 4)
            check(send(other, MotionEvent.ACTION_DOWN))
            check(send(other, MotionEvent.ACTION_CANCEL))
            check(!send(other, MotionEvent.ACTION_UP))
            check(owner == -1 && delivered == 6)
        }
    }

    private fun wholeSnapshotDuringContact() {
        val scene = SceneState().apply {
            trackNativeViews = true
            nativeViewIds = HashSet()
        }
        val route = NativeHandoff(scene, ExactCanvasView(Context()), 3)
        fun publish(revision: Long, whole: Boolean, renewed: Int = 0, removed: Int = 0) {
            val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(revision).putInt(1).put(if (whole) 1 else 0)
            buf.putInt(1).putInt(1)
            for (id in listOf(removed, renewed)) {
                buf.putInt(if (id == 0) 0 else 1)
                if (id != 0) buf.putInt(id)
            }
            buf.putInt(if (whole) 3 else 1)
            for (id in 1..(if (whole) 3 else 1)) {
                val kind = if (id == 3) KIND_NATIVE_VIEW else KIND_BOX
                buf.putInt(id).put(MASK_GEOM.toByte())
                buf.putInt(1).put(kind.toByte()).put(0).putInt(0).putInt(id - 1)
                buf.putFloat(0f).putFloat(0f).putFloat(60f).putFloat(60f).put(0)
            }
            repeat(4) { buf.putInt(0) }
            scene.applyDelta(buf.array().copyOf(buf.position()))
        }
        publish(1, true)
        publish(2, false)
        route.begin()
        check(route.current())
        publish(2, true)
        check(route.current()) { "A theme snapshot replaced the native handoff path" }
        publish(3, true, renewed = 2)
        check(!route.current())
        route.begin()
        check(route.current())
        publish(4, true, removed = 3)
        check(!route.current())
    }

    private fun failedPublicationDuringContact() {
        for (policy in listOf(15, 31)) {
            for (change in listOf("none", "lift", "renew", "remove", "node", "document")) {
                val f = Fixture(Context())
                val scene = f.scene
                scene.generation = 1
                scene.revision = 1
                f.pane.mountedAt = 1
                f.pane.motion = f.pane.motion!!.copy(policy = policy)
                val events = ArrayList<Pair<Int, String>>()
                val drag = LayoutPan(PanTarget(f.pane, policy, 0), scene, 0, 1f, 0f, 0f) { id, kind, value ->
                    check(id == 1)
                    events.add(kind to value)
                }
                drag.move(32f, 0f)
                val truncated = ByteBuffer.allocate(13).order(ByteOrder.LITTLE_ENDIAN)
                    .putLong(2).putInt(1).put(0).array()
                check(runCatching { scene.applyDelta(truncated) }.isFailure)
                scene.resetOnDecodeFailure()
                if (change == "lift") drag.release(62f, 0f, 100f, 0f)
                val buf = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
                buf.putLong(3).putInt(if (change == "document") 2 else 1).put(1)
                buf.putInt(1).putInt(1)
                for (edit in listOf("remove", "renew")) {
                    buf.putInt(if (change == edit) 1 else 0)
                    if (change == edit) buf.putInt(1)
                }
                buf.putInt(1).putInt(1).put(MASK_GEOM.toByte())
                buf.putInt(if (change == "node") 2 else 1).put(KIND_BOX.toByte()).put(0).putInt(0).putInt(0)
                buf.putFloat(0f).putFloat(0f).putFloat(60f).putFloat(60f).put(0)
                repeat(4) { buf.putInt(0) }
                scene.applyDelta(buf.array().copyOf(buf.position()))
                scene.nodes.getValue(1).motion = CanvasMotion(0, 0, policy, 0f, 0f, 1f, null)
                drag.refresh()
                check(events == listOf(29 to "32.0,0.0"))
                scene.finishInterruptedPan()
                drag.release(92f, 0f, 100f, 0f)
                scene.finishInterruptedPan()
                val expected = if (policy == 31) 37 to "" else 16 to "0,0"
                val tail = if (change == "none" || change == "lift") listOf(expected) else emptyList()
                check(events.drop(1) == tail) { "Recovery ($change, $policy) sent $events" }
            }
        }
    }

    private fun nativeInMovingSheet() {
        val source = InputDevice.SOURCE_TOUCHSCREEN or InputDevice.SOURCE_STYLUS
        for ((dx, dy) in listOf(0f to 0f, 45f to 0f, 0f to -45f)) with(Fixture(Context())) {
            val delayed = dx != 0f || dy != 0f
            val host = ExactNativeContainer(context)
            host.handoff = route
            host.forwardTouchToCanvas = route::forward
            if (delayed) host.addView(object : View(context) {
                override fun onTouchEvent(ev: MotionEvent) = true
            })
            val controller = GestureController()
            val received = ArrayList<Pair<Float, Float>>()
            canvas.nativeTouch = { origin, event ->
                val down = event.actionMasked == MotionEvent.ACTION_DOWN
                val x = if (down) 0f else dx
                val y = if (down) 0f else dy
                check(origin == child.id && event.rawX == 110f + x && event.rawY == 620f + y)
                check(event.getPointerId(0) == 7 && event.source == source && event.downTime == 1L &&
                    event.eventTime == (if (down) 20L else 40L) && !event.recycled
                ) { "split DOWN received pointer ${event.getPointerId(0)} at ${event.eventTime}" }
                if (down) controller.rememberTouchOrigin(event)
                check(controller.touchX(event) == 10f + x && controller.touchY(event) == 20f + y)
                received.add(event.x to event.y)
            }
            fun dispatch(action: Int, x: Float, y: Float, time: Long): MotionEvent {
                val event = MotionEvent.obtain(1L, time, action, x, y, 0)
                event.setRawForTest(100f + x, 600f + y)
                event.source = source
                event.setPointerIdForTest(7)
                check(host.dispatchTouchEvent(event))
                check(!event.recycled && event.x == x && event.y == y)
                event.recycle()
                return event
            }
            canvas.setScreenLocForTest(100, 600)
            val saved = dispatch(MotionEvent.ACTION_DOWN, 10f, 20f, 20L)
            canvas.setScreenLocForTest(80, 530)
            if (delayed) {
                dispatch(MotionEvent.ACTION_MOVE, 10f, 20f, 30L)
                check(received.isEmpty())
            }
            dispatch(MotionEvent.ACTION_MOVE, 10f + dx, 20f + dy, 40L)
            check(received == listOf(10f to 20f, 30f + dx to 90f + dy)) { received }
            check(saved.liveCopies == 0)
            dispatch(MotionEvent.ACTION_UP, 10f + dx, 20f + dy, 40L)
        }
    }

    private fun nativeContactEnds() {
        for (exit in listOf("up", "cancel", "blocked", "detach", "replace", "throw", "refused", "forward")) {
            with(Fixture(Context())) {
                val host = ExactNativeContainer(context)
                host.handoff = route
                host.forwardTouchToCanvas = { false }
                host.addView(object : View(context) {
                    override fun onTouchEvent(ev: MotionEvent): Boolean {
                        if (ev.actionMasked == MotionEvent.ACTION_MOVE && exit == "throw") error("move")
                        return true
                    }
                })
                fun send(action: Int, dx: Float = 0f): MotionEvent {
                    val event = MotionEvent.obtain(1L, 20L, action, 10f + dx, 10f, 0)
                    try {
                        host.dispatchTouchEvent(event)
                    } finally {
                        event.recycle()
                    }
                    return event
                }
                val down = send(MotionEvent.ACTION_DOWN)
                check(down.liveCopies == 1)
                when (exit) {
                    "up" -> send(MotionEvent.ACTION_UP)
                    "cancel" -> send(MotionEvent.ACTION_CANCEL)
                    "blocked" -> {
                        host.blockPointer = true
                        send(MotionEvent.ACTION_MOVE)
                    }
                    "detach" -> host.detachForTest()
                    "replace" -> {
                        val next = send(MotionEvent.ACTION_DOWN)
                        check(down.liveCopies == 0 && next.liveCopies == 1)
                        host.cancelActiveTouch()
                        check(next.liveCopies == 0)
                    }
                    "throw" -> send(MotionEvent.ACTION_MOVE)
                    "forward" -> {
                        host.forwardTouchToCanvas = { error("forward") }
                        check(runCatching { send(MotionEvent.ACTION_MOVE, 45f) }.exceptionOrNull()?.message == "forward")
                    }
                    "refused" -> {
                        send(MotionEvent.ACTION_MOVE, 45f)
                        send(MotionEvent.ACTION_UP)
                    }
                }
                check(down.liveCopies == 0) { "Native contact survived $exit" }
            }
        }
    }

    private fun clippedFieldEdge() = with(Fixture(Context())) {
        pane.flags = 0
        pane.x = 10f
        pane.clipEnabled = true
        pane.clipW = pane.width
        pane.clipH = pane.height
        child.kind = KIND_FIELD
        // At 420 dpi Android rounds the left edge from 26.25 px to 26 px.
        val x = 26f / 2.625f
        fun tap(id: Int) = hitTestScene(scene, 0, { null }, x, 20f, editorId = id).fieldId
        check(tap(0) == 0)
        check(tap(child.id) == child.id) { "The hidden overflow clip rejected the editor's first pixel" }
        pane.radiusTL = 8f
        check(tap(child.id) == child.id) { "The rounded clip rejected the editor's first pixel" }
        pane.x = 0f
        pane.clipEnabled = false
        scene.entryByNode[pane.id] = SceneEntry(1, pane.id, 1, 10f, pane.width, 0, 0, 0, 0, true, false, false)
        check(tap(child.id) == child.id) { "The split column rejected the editor's first pixel" }
    }

    private fun fieldUnderAButton() = with(Fixture(Context())) {
        pane.flags = 0
        pane.x = 10f
        child.kind = KIND_FIELD
        val button = SceneNode(3).apply {
            parentId = pane.id
            kind = KIND_BUTTON
            flags = FLAG_PRESSABLE
            x = -5f
            width = child.width
            height = child.height
        }
        scene.nodes[button.id] = button
        pane.children = intArrayOf(child.id, button.id)
        fun tap(x: Float) = hitTestScene(scene, 0, { null }, x, 20f, editorId = child.id)
        scene.gestureAncestors.add(pane.id)
        check(tap(9.9f).pressableId == button.id) { "The field took a tap on the button over it" }
        pane.clipEnabled = true
        pane.clipX = 2f
        pane.clipW = pane.width
        pane.clipH = pane.height
        val hit = tap(11f)
        check(hit.fieldId == child.id && hit.pressableId == 0) { "A clipped button took the field's tap" }
        check(tap(13f).pressableId == button.id) { "The visible button lost its tap" }
    }

    private fun scrolledFieldEdge() = with(Fixture(Context())) {
        pane.y = 10f
        pane.scrollY = 48f
        child.kind = KIND_FIELD
        child.y = pane.scrollY
        val button = SceneNode(3).apply {
            parentId = pane.id
            kind = KIND_BUTTON
            flags = FLAG_PRESSABLE
            width = child.width
            height = pane.scrollY
        }
        scene.nodes[button.id] = button
        pane.children = intArrayOf(child.id, button.id)
        fun tap(y: Float) = hitTestScene(scene, 0, { null }, 20f, y, editorId = child.id)
        val edge = tap(26f / 2.625f)
        check(edge.fieldId == child.id && edge.scrollId == pane.id) {
            "The scrolled-out button took the first pixel of the editor (press ${edge.pressableId})"
        }
        button.y = 12f
        check(tap(15f).pressableId == button.id) { "The visible button lost its tap" }
    }

    private fun FieldScrollLayout.watch(edit: EditText, id: Int, scene: SceneState, canvas: ExactCanvasView) {
        edit.setOnTouchListener { _, event ->
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                val hit = hitTestScene(
                    scene, canvas.renderRootOverride, { null },
                    event.x + edit.left - canvas.left, event.y + edit.top - canvas.top, editorId = id,
                )
                check(hit.fieldId == id)
                captureDown(edit, scene, canvas, event, hit)
            }
            false
        }
    }

    private enum class FieldChange {
        BOTH, INNER, COVER, INERT, FADE, PAN, VISIBLE, MODAL, AXIS, HANDOFF, REPARENT,
        DISABLED, POINTER_NONE, HEIGHT, DEPTH, REORDER, HANDLE_DISABLED, ROW, LIST,
    }

    private fun pendingFieldContact() {
        for (change in FieldChange.entries) with(Fixture(Context())) {
            child.kind = KIND_FIELD
            // Effective inertness ends at a modal boundary. The editor and inner list stay live.
            pane.inert = change == FieldChange.MODAL
            val pan = change == FieldChange.PAN
            pane.motion = if (pan) CanvasMotion(0, 0, 12, 0f, 0f, 1f, null) else null
            if (pan) pane.flags = 0
            val inner = SceneNode(3).apply {
                parentId = pane.id
                flags = pane.flags
                width = 200f
                height = 200f
                contentHeight = 600f
                children = intArrayOf(child.id)
            }
            scene.nodes[inner.id] = inner
            if (pane.inert) scene.entries.add(SceneEntry(1, inner.id, 1, 0f, 0f, 0, 1, 0, 0, true, false, false))
            child.parentId = inner.id
            pane.children = intArrayOf(inner.id)
            if (!pan) scene.scrollableIds.addAll(listOf(pane.id, inner.id))

            if (change == FieldChange.DEPTH) child.motion = CanvasMotion(HEIGHT_HANDLE, 1, 0, 0f, 0f, 1f, null)
            val initialMotion = child.motion
            val reorder = change in listOf(FieldChange.HANDLE_DISABLED, FieldChange.ROW, FieldChange.LIST)
            inner.isReorderHandle = reorder
            if (reorder) {
                inner.reorderRowNode = 4
                inner.reorderListNode = 5
            }
            val initialFlags = child.flags
            val initialText = child.textFlags

            val calls = ArrayList<String>()
            val host = FieldScrollLayout(context)
            val edit = object : EditText(context) {
                override fun onTouchEvent(event: MotionEvent): Boolean {
                    calls.add("field:" + event.actionMasked)
                    return true
                }
            }
            host.addView(edit)
            edit.setPositionForTest(2, 10)
            edit.scaleX = 2f
            edit.scaleY = 0.5f
            host.watch(edit, child.id, scene, canvas)
            canvas.fieldTouch = { event, hit ->
                calls.add("canvas:" + event.actionMasked)
                if (hit != null) {
                    check(event.x == 18f && event.y == 35f) { "Scaled field handed off at ${event.x},${event.y}" }
                    val expected = if (change == FieldChange.INNER) pane.id else inner.id
                    check(hit.choose(scene, 0f, 40f).nodeId == expected) { "revived owner after $change" }
                    check(hit.live(scene, expected, 0, captured = true)) { "lost captured modal scroll after $change" }
                }
                true
            }
            fun send(action: Int, y: Float, time: Long): MotionEvent {
                val event = MotionEvent.obtain(1, time, action, 10f, y, 0)
                check(host.dispatchTouchEvent(event)) { "lost event $action after $change" }
                event.recycle()
                return event
            }
            val down = send(MotionEvent.ACTION_DOWN, 60f, 1)
            check(down.liveCopies == 1)
            val originalMotion = pane.motion
            when (change) {
                FieldChange.BOTH -> {
                    inner.flags = 0
                    pane.flags = 0
                }
                FieldChange.INNER -> inner.flags = 0
                FieldChange.COVER -> pane.flags = pane.flags or FLAG_COVERED
                FieldChange.INERT -> child.inert = true
                FieldChange.FADE -> pane.opacity = 0f
                FieldChange.PAN -> pane.motion = null
                FieldChange.AXIS -> child.motion = CanvasMotion(0, 0, 1, 0f, 0f, 1f, null)
                FieldChange.HANDOFF -> inner.gestureSpec = "pan scroll=handoff"
                FieldChange.REPARENT -> child.parentId = pane.id
                FieldChange.DISABLED -> child.flags = child.flags or FLAG_DISABLED
                FieldChange.POINTER_NONE -> child.textFlags = child.textFlags or 32
                FieldChange.HEIGHT, FieldChange.DEPTH -> child.motion = CanvasMotion(HEIGHT_HANDLE, 2, 0, 0f, 0f, 1f, null)
                FieldChange.REORDER -> inner.isReorderHandle = true
                FieldChange.HANDLE_DISABLED -> inner.reorderHandleDisabled = true
                FieldChange.ROW -> inner.reorderRowNode++
                FieldChange.LIST -> inner.reorderListNode++
                FieldChange.VISIBLE, FieldChange.MODAL -> pane.opacity = 0.5f
            }
            host.refreshPendingContact()
            pane.flags = if (pan) 0 else FLAG_SCROLLS
            inner.flags = pane.flags
            child.inert = false
            child.flags = initialFlags
            child.textFlags = initialText
            child.motion = initialMotion
            inner.isReorderHandle = reorder
            inner.reorderHandleDisabled = false
            if (reorder) {
                inner.reorderRowNode = 4
                inner.reorderListNode = 5
            }
            child.parentId = inner.id
            inner.gestureSpec = ""
            pane.opacity = 1f
            pane.motion = originalMotion
            host.refreshPendingContact()

            send(MotionEvent.ACTION_MOVE, 20f, 21)
            val transferred = change in listOf(FieldChange.INNER, FieldChange.VISIBLE, FieldChange.MODAL)
            if (transferred) {
                host.removeView(edit)
                host.refreshPendingContact()
                send(MotionEvent.ACTION_MOVE, 10f, 31)
            }
            send(MotionEvent.ACTION_UP, 10f, 41)
            val expected = if (transferred) listOf("field:0", "field:3", "canvas:0", "canvas:2", "canvas:2", "canvas:1")
                else listOf("field:0", "field:2", "field:1")
            check(calls == expected && down.liveCopies == 0) { "field after $change got $calls" }
        }
    }

    private fun detachedField() = with(Fixture(Context())) {
        child.kind = KIND_FIELD
        scene.scrollableIds.add(pane.id)
        val host = FieldScrollLayout(context)
        val edit = EditText(context)
        host.addView(edit)
        host.watch(edit, child.id, scene, canvas)
        val down = MotionEvent.obtain(1L, 1L, MotionEvent.ACTION_DOWN, 10f, 10f, 0)
        check(host.dispatchTouchEvent(down))
        check(down.liveCopies == 1)
        host.detachForTest()
        check(down.liveCopies == 0 && !down.recycled) { "detached field retained its contact" }
        down.recycle()
    }

    private fun fieldInOffsetSheet(overCoveredPage: Boolean = false) {
        val moves = if (overCoveredPage) listOf(0f to -40f)
            else listOf(0f to 40f, 0f to -40f, 12f to 13f, 13f to 12f)
        for ((dx, dy) in moves) with(Fixture(Context())) {
            pane.motion = CanvasMotion(0, 0, 12, 0f, 0f, 1f, null)
            if (overCoveredPage) {
                scene.nodes[3] = SceneNode(3).apply {
                    flags = FLAG_COVERED
                    children = intArrayOf(pane.id)
                }
                scene.roots = intArrayOf(3)
                pane.parentId = 3
                pane.flags = pane.flags or FLAG_DIALOG_ROOT
                canvas.renderRootOverride = pane.id
                check(hasLayoutPan(scene, child.id, pane.id, 0f, 40f))
                check(!hasLayoutPan(scene, child.id, pane.id, 0f, -40f)) { "Sheet stole the native list drag" }
            }
            child.kind = KIND_FIELD
            scene.scrollableIds.add(pane.id)
            val sheet = FieldScrollLayout(context)
            val field = EditText(context)
            sheet.addView(field)
            field.setPositionForTest(7, 13)
            canvas.setPositionForTest(5, 8)
            sheet.watch(field, child.id, scene, canvas)
            val controller = GestureController()
            controller.scene = scene
            val sent = ArrayList<Pair<Int, String>>()
            controller.canvasRoot = canvas.renderRootOverride
            controller.onCommit = { id, kind, payload ->
                check(id == pane.id)
                sent.add(kind to payload)
            }
            var hit: CanvasHitResult? = null
            canvas.fieldTouch = { event, initial ->
                if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                    hit = checkNotNull(initial)
                    check(event.x == 15f && event.y == 42f)
                    check(event.rawX == 120f && event.rawY == 650f)
                    controller.rememberTouchOrigin(event)
                } else {
                    check(event.actionMasked == MotionEvent.ACTION_MOVE)
                    check(event.x == 15f + dx && event.y == 102f + dy)
                    check(event.rawX == 120f + dx && event.rawY == 650f + dy)
                    check(controller.touchX(event) - 15f == dx && controller.touchY(event) - 42f == dy)
                    controller.beginLayoutPan(hit, event, 15f, 42f) {}
                }
                true
            }
            fun send(x: Float, y: Float, elapsed: Long) {
                val action = if (elapsed == 0L) MotionEvent.ACTION_DOWN else MotionEvent.ACTION_MOVE
                val startY = if (elapsed == 0L) 50f else 110f
                val event = MotionEvent.obtain(1L, 1L + elapsed, action, 20f + x, startY + y, 0)
                event.setRawForTest(120f + x, 650f + y)
                check(sheet.dispatchTouchEvent(event))
                event.recycle()
            }
            send(0f, 0f, 0)
            // The sheet moves up 60 px under a stationary finger.
            send(0f, 0f, 10)
            if (dy < 0) send(12f, -13f, 15)
            check(hit == null && sent.isEmpty())
            send(dx, dy, 20)
            check((hit != null) == (kotlin.math.abs(dy) > dx)) { "Field handoff $dx,$dy" }
            val expected = if (dy > dx) listOf(29 to "$dx,$dy") else emptyList()
            check(sent == expected) { "Field drag $dx,$dy sent $sent" }
        }
    }

    private fun fieldInPanOnlySheet() {
        val source = InputDevice.SOURCE_TOUCHSCREEN or InputDevice.SOURCE_STYLUS
        fun drag(
            policy: Int = 12,
            dx: Float = 0f,
            dy: Float = 40f,
            diagonal: Boolean = false,
            editorScroll: Boolean = false,
            secondPointer: Boolean = false,
            elapsed: Long = 20L,
            started: Long = 1L,
            afterDown: Fixture.() -> Unit = {},
        ): List<String> = with(Fixture(Context())) {
            child.kind = KIND_FIELD
            pane.flags = FLAG_DIALOG_ROOT
            pane.motion = CanvasMotion(0, 0, policy, 0f, 0f, 1f, null)
            canvas.renderRootOverride = pane.id
            check(scene.scrollableIds.isEmpty() && !pane.isScrollable)
            val sheet = FieldScrollLayout(context)
            val calls = ArrayList<String>()
            val field = object : EditText(context) {
                override fun canScrollVertically(direction: Int) = editorScroll
                override fun onTouchEvent(event: MotionEvent): Boolean {
                    calls.add("field:" + event.actionMasked)
                    return true
                }
            }
            sheet.addView(field)
            sheet.watch(field, child.id, scene, canvas)
            val controller = GestureController()
            controller.scene = scene
            controller.canvasRoot = pane.id
            controller.onCommit = { id, kind, payload ->
                check(id == pane.id && kind == 29 && payload == "$dx,$dy")
                calls.add("pan")
            }
            var hit: CanvasHitResult? = null
            var origin: MotionEvent? = null
            canvas.fieldTouch = { event, initial ->
                calls.add("canvas:" + event.actionMasked)
                check(event.getPointerId(0) == 7 && event.source == source && !event.recycled)
                when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        origin = event
                        hit = checkNotNull(initial)
                        check(initial.scrollId == 0 && initial.hasPan)
                        controller.rememberTouchOrigin(event)
                    }
                    MotionEvent.ACTION_MOVE -> check(controller.beginLayoutPan(hit, event, 10f, 10f) {})
                }
                true
            }
            fun send(action: Int, x: Float, y: Float, time: Long) {
                val event = MotionEvent.obtain(1L, started + time, action, 10f + x, 10f + y, 0)
                event.setPointerIdForTest(7)
                event.source = source
                check(sheet.dispatchTouchEvent(event))
                check(!event.recycled)
                event.recycle()
            }
            send(MotionEvent.ACTION_DOWN, 0f, 0f, 0L)
            afterDown()
            if (secondPointer) send(MotionEvent.ACTION_POINTER_DOWN, 0f, 0f, 5L)
            if (diagonal) send(MotionEvent.ACTION_MOVE, 13f, 12f, 10L)
            send(MotionEvent.ACTION_MOVE, dx, dy, elapsed)
            send(MotionEvent.ACTION_UP, dx, dy, elapsed + 1)
            check(origin?.recycled != false)
            calls
        }
        val transferred = listOf("field:0", "field:3", "canvas:0", "canvas:2", "pan", "canvas:1")
        val retained = listOf("field:0", "field:2", "field:1")
        val vertical = drag()
        check(vertical == transferred) { "Pan-only sheet got $vertical" }
        check(drag(started = 601L) == transferred) { "an earlier finger aged the new field contact" }
        check(drag(started = 601L, elapsed = 500L) == retained)
        check(drag(diagonal = true) == listOf("field:0", "field:2") + transferred.drop(1))
        check(drag(dx = 12f, dy = 13f) == transferred)
        check(drag(dx = 12f, dy = 12f) == transferred) { "equal axes favor the vertical pan" }
        check(drag(dx = -40f, dy = 40f) == transferred)
        check(drag(policy = 14, dy = -40f) == transferred)
        check(drag(policy = 15) == retained)
        check(drag(dx = 40f, dy = 1f) == retained)
        check(drag(dy = 2f) == retained)
        check(drag(elapsed = 500L) == retained)
        check(drag(editorScroll = true) == retained)
        check(drag(secondPointer = true) == listOf("field:0", "field:5", "field:2", "field:1"))
        check(drag { pane.flags = pane.flags or FLAG_DISABLED } == retained)
        check(drag { pane.flags = pane.flags or FLAG_COVERED } == retained)
        check(drag { pane.opacity = 0f } == retained)
        check(drag { pane.mountedAt++ } == retained)
        check(drag { pane.inert = true } == retained)
        check(drag { pane.motion = null } == retained)
        check(drag { pane.textFlags = 32 } == retained)
        check(drag { child.mountedAt++ } == retained)
        check(drag { scene.generation++ } == retained)
        check(drag { canvas.renderRootOverride = 0 } == retained)
    }

    private fun panVelocityAfterHandoff() {
        for ((direct, pointer) in listOf(true to 0, false to 0, true to 7, false to 7)) {
            val started = if (pointer == 0) 7L else 19L
            val hit = CanvasHitResult()
            val controller = GestureController()
            val tracker = VelocityTracker.obtain()
            fun sample(time: Long, dx: Float, sheetX: Float): MotionEvent {
                val action = if (time == 0L) MotionEvent.ACTION_DOWN else MotionEvent.ACTION_MOVE
                val event = MotionEvent.obtain(7L, started + time, action, 110f + dx, 220f, 0)
                event.setPointerIdForTest(pointer)
                event.setLocation(10f + dx - sheetX, 20f)
                if (time == 0L) {
                    controller.rememberTouchOrigin(event)
                    hit.rememberPanDown(event)
                }
                controller.addTouchSample(tracker, event, controller.touchX(event), controller.touchY(event))
                return event
            }
            sample(0, 0f, 0f).recycle()
            // Until recognition the child keeps these moves. The canvas sees them directly.
            if (direct) sample(10, 1f, -45f).recycle()
            val deciding = sample(25, 40f, -45f)
            val saved = checkNotNull(hit.panDown)
            check(!saved.recycled)
            controller.startPanVelocity(tracker, deciding, hit)
            check(saved.recycled && hit.panDown == null)
            check(deciding.x == 95f && !deciding.recycled)
            deciding.recycle()
            val flick = listOf(
                Sample(MotionEvent.ACTION_DOWN, started, 10f, 20f, pointer),
                Sample(MotionEvent.ACTION_MOVE, started + 25, 50f, 20f, pointer),
            )
            check(tracker.samples == flick) { tracker.samples }
            sample(38, 53f, 11f).recycle()
            check(tracker.samples == flick + Sample(MotionEvent.ACTION_MOVE, started + 38, 63f, 20f, pointer)) { tracker.samples }
            tracker.recycle()
        }
        with(Fixture(Context())) {
            for (retire in listOf(false, true)) {
                val hit = CanvasHitResult().apply { include(pane) }
                val down = MotionEvent.obtain(1L, 1L, MotionEvent.ACTION_DOWN, 10f, 20f, 0)
                hit.rememberPanDown(down)
                val saved = checkNotNull(hit.panDown)
                hit.refreshPans(scene, 0)
                check(!saved.recycled)
                if (retire) {
                    pane.generation++
                    hit.refreshPans(scene, 0)
                } else {
                    GestureController().cancelLayoutPan(hit)
                }
                check(saved.recycled && hit.panDown == null && !down.recycled)
                hit.discardPans()
                down.recycle()
            }
        }
        movingSheetDragIntent()
    }

    private fun movingSheetDragIntent() {
        val controller = GestureController()
        val down = MotionEvent.obtain(1L, 1L, MotionEvent.ACTION_DOWN, 110f, 220f, 0)
        down.setLocation(10f, 20f)
        controller.rememberTouchOrigin(down)
        down.recycle()
        fun move(dx: Float, dy: Float, shiftX: Float, shiftY: Float, vertical: Boolean) {
            val event = MotionEvent.obtain(1L, 30L, MotionEvent.ACTION_MOVE, 110f + dx, 220f + dy, 0)
            event.setLocation(10f + dx - shiftX, 20f + dy - shiftY)
            check(controller.reservesDrag(HEIGHT_HANDLE, event, 10f, 20f) == vertical) {
                "A move of ($dx, $dy) changed axis when the sheet moved ($shiftX, $shiftY)"
            }
            check(controller.reservesDrag(PHOTO_HANDLE, event, 10f, 20f))
            check(event.x == 10f + dx - shiftX && event.y == 20f + dy - shiftY)
            event.recycle()
        }
        move(40f, 2f, 0f, -75f, false)
        move(2f, -40f, 80f, 0f, true)
        move(-30f, 30f, 20f, 10f, true)
    }

    private fun stationaryReleaseAfterRelocation() {
        val f = Fixture(Context())
        val controller = GestureController()
        val sent = ArrayList<Pair<Int, String>>()
        controller.scene = f.scene
        controller.onCommit = { id, kind, payload ->
            check(id == f.pane.id)
            sent.add(kind to payload)
        }
        val hit = CanvasHitResult().apply { include(f.child); include(f.pane) }
        val down = MotionEvent.obtain(0L, 0L, MotionEvent.ACTION_DOWN, 110f, 220f, 0)
        val move = MotionEvent.obtain(0L, 30L, MotionEvent.ACTION_MOVE, 150f, 220f, 0)
        val up = MotionEvent.obtain(0L, 50L, MotionEvent.ACTION_UP, 150f, 220f, 0)
        down.setLocation(10f, 20f)
        move.setLocation(50f, 20f)
        up.setLocation(70f, 35f)
        controller.rememberTouchOrigin(down)
        check(controller.beginLayoutPan(hit, move, down.x, down.y) {})
        check(controller.continueLayoutPan(up, null))
        check(sent == listOf(29 to "40.0,0.0", 16 to "0.0,0.0")) { sent }
        check(!controller.hasActivePan)
        down.recycle()
        move.recycle()
        up.recycle()
    }
}
