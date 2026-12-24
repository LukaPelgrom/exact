package exact.android

import android.view.MotionEvent
import java.nio.ByteBuffer
import java.nio.ByteOrder

private fun touchStream(canvas: ExactCanvasView): (Int, Int) -> Unit {
    var time = 0L
    return { action, y ->
        time += 20
        val event = MotionEvent.obtain(1L, time, action, 80f, y.toFloat(), 0)
        try {
            check(canvas.onTouchEvent(event))
        } finally {
            event.recycle()
        }
    }
}

internal fun testScrollReportRetirement(
    canvas: ExactCanvasView, list: SceneNode, reports: List<Float>, lifted: Boolean,
) {
    val touch = touchStream(canvas)
    list.quietHi = 30f
    touch(MotionEvent.ACTION_DOWN, 316)
    touch(MotionEvent.ACTION_MOVE, 260)
    touch(MotionEvent.ACTION_MOVE, 240)
    check(list.scrollY == 60f && reports == listOf(40f)) { "need one outstanding and one deferred offset" }
    if (lifted) touch(MotionEvent.ACTION_UP, 240)
    list.flags = FLAG_PRESSABLE
    canvas.onSceneUpdated()
    list.flags = FLAG_PRESSABLE or FLAG_SCROLLS
    canvas.onSceneUpdated()
    if (!lifted) touch(MotionEvent.ACTION_UP, 240)
    canvas.onScrollReportComplete(list.id, false, 0f, 300f)
    check(reports == listOf(40f)) { "retired offset replayed after lift=$lifted $reports" }
    touch(MotionEvent.ACTION_DOWN, 316)
    touch(MotionEvent.ACTION_MOVE, 260)
    check(reports == listOf(40f, 100f)) { "old quiet interval silenced a new drag $reports" }
    touch(MotionEvent.ACTION_UP, 260)
}

internal fun testCanvasMotion() {
    val scene = SceneState()
    fun node(id: Int, w: Float, h: Float, parent: Int = 0) = SceneNode(id).apply {
        generation = 1
        width = w
        height = h
        parentId = parent
        scene.nodes[id] = this
    }
    val clip = node(1, 280f, 140f)
    val photo = node(2, 230f, 110f, 1)
    val handle = node(3, 170f, 75f, 2)
    clip.children = intArrayOf(2)
    photo.children = intArrayOf(3)
    fun apply(id: Int, kind: Int = 0, depth: Int = 0, touch: Int = 0, scale: Float = 1f,
              bezier: List<Float>? = null, tx: Float = 0f, timed: Int = 1, truncate: Boolean = false) {
        val buf = ByteBuffer.allocate(200).order(ByteOrder.LITTLE_ENDIAN)
        buf.putLong(1).putInt(1).put(0.toByte()).put(ByteArray(16))
        buf.putInt(0x4e544f4d).putInt(1)
        buf.putInt(id).putInt(kind).putInt(depth).putInt(touch)
        buf.putFloat(tx).putFloat(0f).putFloat(scale)
        buf.putInt(if (bezier == null) 0 else timed)
        if (bezier == null) buf.put(ByteArray(24)) else repeat(timed.countOneBits()) {
            buf.putInt(6).putFloat(1f).putFloat(0f)
            for (value in bezier) buf.putFloat(value)
        }
        if (!truncate) {
            if (timed and 8 != 0) buf.putFloat(25f).putFloat(-10f)
            repeat(4) { buf.putInt(0) }
        }
        scene.applyDelta(buf.array().copyOf(buf.position()))
    }
    requireThrows("negative depth") { apply(3, 12, -1) }
    scene.enableAccessibilityTracking()
    for (policy in listOf(4, 7, 13, 22, 31)) {
        apply(3, touch = policy, tx = 1f)
        check(handle.motion?.policy == policy)
        check(handle.motion?.touch == (policy and 3))
        handle.renderDirty = false
        photo.renderDirty = false
        apply(3, touch = policy, tx = 1f)
        check(!scene.gesturesChanged && !scene.axTopologyChanged && !photo.renderDirty)
        apply(3, touch = policy, tx = 2f)
        check(handle.motion?.tx == 2f && !handle.renderDirty && photo.renderDirty)
        check(!scene.gesturesChanged && !scene.axTopologyChanged)
        apply(3, touch = policy and 3, tx = 2f)
        check(handle.motion?.policy == (policy and 3))
        check(scene.gesturesChanged && scene.axTopologyChanged && handle.renderDirty)
    }
    for (policy in listOf(8, 16, 36, -1)) {
        requireThrows("invalid pan policy $policy") { apply(3, touch = policy) }
    }
    requireThrows("layout pan on a named handle") { apply(3, 12, 1, 7) }
    requireThrows("bad scale") { apply(3, scale = Float.NaN) }
    val cubic = listOf(0.25f, -1f, 0.75f, 2f)
    requireThrows("missing translate percentages") {
        apply(3, bezier = cubic, timed = 1 or 8, truncate = true)
    }
    for (tx in listOf(1f, 2f)) {
        apply(3, touch = 4, bezier = cubic, tx = tx, timed = 1 or 4 or 8)
        check(scene.gesturesChanged) { "A timed pan update must reach the motion engine" }
    }
    check(handle.motion!!.run { listOf(timing, opacityTiming, translateTiming) }.all { it?.curve == 6 })
    check(handle.motion!!.run { txPct == 25f && tyPct == -10f })
    requireThrows("cubic x out of range") { apply(3, bezier = listOf(-1f, 0f, 1f, 0f)) }
    requireThrows("nonfinite cubic y") { apply(3, bezier = listOf(0f, 0f, 1f, Float.NaN)) }
    apply(3, 24, 1)
    val route = checkNotNull(scene.motionBinding(handle, 0))
    check(route.target == photo.id)
    check(scene.geometry(route) == PhotoSize(280f, 140f, 230f, 110f))
    photo.generation++
    check(route != scene.motionBinding(handle, 0))
    check(scene.motionBinding(handle, photo.id) == null)
    apply(3, 12, 1)
    check(handle.hasGesture)
    apply(3)
    check(!handle.hasGesture)

    clip.flags = FLAG_SCROLLS
    photo.flags = FLAG_SCROLLS
    clip.contentHeight = 240f
    photo.contentWidth = 330f
    fun hit() = hitTestScene(scene, clip.id, { null }, 12f, 12f)
    apply(3, touch = 1)
    val blocked = hit()
    check(blocked.scrollChain().isEmpty())
    apply(3, touch = 2)
    apply(1, touch = 3)
    val horizontal = hit()
    check(horizontal.scrollChain().contentEquals(intArrayOf(2)))
    check(blocked.scrollChain().isEmpty())
    apply(3, touch = 3)
    val vertical = hit()
    check(vertical.scrollChain().contentEquals(intArrayOf(1)))
    check(horizontal.scrollChain().contentEquals(intArrayOf(2)))
    check(vertical.choose(scene, 20f, 60f).nodeId == clip.id)
    check(vertical.choose(scene, 60f, 20f).nodeId == 0)
    clip.generation++
    check(vertical.choose(scene, 20f, 60f).nodeId == 0)
    handle.inert = true
    check(hit().scrollChain().contentEquals(intArrayOf(2, 1)))

    // A scaled child can outgrow an unclipped ancestor and still receive input.
    clip.flags = 0
    photo.flags = FLAG_PRESSABLE
    clip.width = photo.width
    apply(2, scale = 1.25f)
    val sample = GestureController.TransformState().apply { scale = 1.25f }
    fun outer() = hitTestScene(scene, clip.id, { if (it == 2) sample else null }, 246f, 10f)
    check(outer().pressableId == 2)
    clip.clipEnabled = true
    check(outer().pressableId == 0)

    clip.clipEnabled = false
    photo.layoutSample = doubleArrayOf(20.0, 5.0, 40.0, 20.0)
    fun shownHit(x: Float) = hitTestScene(scene, clip.id, { null }, x, 12f).pressableId
    check(shownHit(30f) == photo.id && shownHit(90f) == 0)
    check(photo.x == 0f && photo.width == 230f)
    val timed = CanvasTiming(4, 1f, 0f, 0f, 0f, 0f, 0f)
    val updates = ArrayList<CanvasTiming?>()
    timed.updateLayout(true, false, true, updates::add)
    timed.updateLayout(false, true, true, updates::add)
    timed.copy(duration = 0f).updateLayout(false, true, true, updates::add)
    timed.updateLayout(false, true, false, updates::add)
    timed.updateLayout(false, false, false, updates::add)
    check(updates == listOf(timed, null, null))
    photo.layoutSample = null
    check(shownHit(90f) == photo.id)
}

internal enum class BeforeSlop {
    COVERED, INERT, TRANSPARENT, HIDDEN_PARENT, SCROLL_LOSS, VISIBLE;

    fun interrupt(canvas: ExactCanvasView, list: SceneNode, route: SceneNode = list) {
        val flags = list.flags
        when (this) {
            COVERED -> route.flags = route.flags or FLAG_COVERED
            INERT -> list.inert = true
            TRANSPARENT -> list.opacity = 0f
            HIDDEN_PARENT -> route.opacity = 0f
            SCROLL_LOSS -> list.flags = flags and FLAG_SCROLLS.inv()
            VISIBLE -> route.opacity = 0.5f
        }
        canvas.onSceneUpdated()
        if (this == VISIBLE) return
        route.flags = route.flags and FLAG_COVERED.inv()
        route.opacity = 1f
        list.inert = false
        list.opacity = 1f
        list.flags = flags
        canvas.onSceneUpdated()
    }
}

internal fun testScrollFlagBeforeSlop(canvas: ExactCanvasView, scene: SceneState) {
    val touch = touchStream(canvas)
    val list = scene.nodes.getValue(3)
    val outer = scene.nodes.getValue(1)
    fun begin(retireInner: Boolean = true) {
        list.flags = FLAG_SCROLLS or FLAG_PRESSABLE
        canvas.onSceneUpdated()
        touch(MotionEvent.ACTION_DOWN, 316)
        touch(MotionEvent.ACTION_MOVE, 312)
        if (!retireInner) return
        list.flags = FLAG_PRESSABLE
        canvas.onSceneUpdated()
    }
    fun drag() {
        touch(MotionEvent.ACTION_MOVE, 260)
        touch(MotionEvent.ACTION_UP, 260)
    }
    begin()
    touch(MotionEvent.ACTION_UP, 312)

    outer.kind = KIND_SCROLL
    outer.flags = FLAG_SCROLLS
    outer.contentHeight = 1000f
    fun rejectRestoredOuter(change: BeforeSlop, retireInner: Boolean = true) {
        begin(retireInner)
        change.interrupt(canvas, outer)
        list.flags = FLAG_SCROLLS or FLAG_PRESSABLE
        canvas.onSceneUpdated()
        drag()
        check(list.scrollY == 0f && outer.scrollY == 0f) { "old contact resumed after $change" }
    }
    for (change in listOf(BeforeSlop.COVERED, BeforeSlop.INERT, BeforeSlop.TRANSPARENT, BeforeSlop.SCROLL_LOSS)) {
        rejectRestoredOuter(change)
    }
    list.contentHeight = list.height
    list.contentWidth = 700f
    rejectRestoredOuter(BeforeSlop.SCROLL_LOSS, retireInner = false)

    list.contentWidth = list.width
    list.contentHeight = 1000f
    begin()
    list.flags = FLAG_SCROLLS or FLAG_PRESSABLE
    canvas.onSceneUpdated()
    drag()
    check(list.scrollY == 0f && outer.scrollY == 40f) { "the original outer list must take the drag" }

    outer.flags = 0
    outer.motion = CanvasMotion(0, 0, 28, 0f, 0f, 1f, null)
    begin()
    touch(MotionEvent.ACTION_MOVE, 260)
    check(scene.activePan != null)
    canvas.onSurfaceActivityChanged(false)
    touch(MotionEvent.ACTION_MOVE, 210)
    val dragging = ExactCanvasView::class.java.getDeclaredField("dragging").apply { isAccessible = true }
    check(!dragging.getBoolean(canvas)) { "An interrupted pan started a canvas drag" }
    touch(MotionEvent.ACTION_CANCEL, 210)
    canvas.onSurfaceActivityChanged(true)
    begin()
    drag()
}

internal fun testLayoutPan(pan: Int, release: Int, cancel: Int) {
    val scene = SceneState().apply { roots = intArrayOf(1) }
    fun motion(policy: Int) = CanvasMotion(0, 0, policy, 0f, 0f, 1f, null)
    fun node(id: Int, parent: Int) = SceneNode(id).apply {
        generation = 1
        width = 200f
        height = 200f
        parentId = parent
        scene.nodes[id] = this
        scene.nodes[parent]?.children = intArrayOf(id)
    }
    val sheet = node(1, 0).apply { motion = motion(12) }
    val list = node(2, 1).apply {
        flags = FLAG_SCROLLS
        contentHeight = 400f
        contentWidth = 400f
    }
    val chart = node(3, 2).apply { motion = motion(31) }
    fun hit() = hitTestScene(scene, 0, { null }, 40f, 40f)
    fun target(x: Float, y: Float) = hit().choosePan(scene, 0, x, y)

    val control = node(4, chart.id).apply { kind = KIND_NATIVE_VIEW }
    check(hasLayoutPan(scene, control.id, 0, 30f, 2f))
    check(!hasLayoutPan(scene, control.id, 0, 2f, -30f))
    check(!hasLayoutPan(scene, control.id, control.id, 30f, 2f))
    chart.children = SceneNode.EMPTY_INTS
    scene.nodes.remove(control.id)

    val horizontal = checkNotNull(target(30f, 2f))
    check(horizontal.id == chart.id && hit().choose(scene, 30f, 2f).nodeId == 0)
    check(target(2f, -30f) == null && hit().choose(scene, 2f, 30f).nodeId == list.id)
    val held = hit()
    list.opacity = 0f
    check(held.choose(scene, 2f, 30f).nodeId == 0) { "transparent list claimed a pending move" }
    list.opacity = 1f
    val belowSheet = hit()
    sheet.opacity = 0f
    check(belowSheet.choose(scene, 2f, 30f).nodeId == 0) { "transparent parent let the list claim a move" }
    sheet.opacity = 1f
    list.scrollY = 10f
    check(target(2f, 30f) == null)
    list.scrollY = 0f
    val downward = checkNotNull(target(2f, 30f))
    check(downward.id == sheet.id)

    val events = ArrayList<Triple<Int, Int, String>>()
    fun begin(t: PanTarget) = LayoutPan(t, scene, 0, 2f, 10f, 20f) { id, kind, payload ->
        events.add(Triple(id, kind, payload))
    }
    val drag = begin(horizontal)
    drag.move(70f, 24f)
    chart.x = 8f
    scene.revision++
    drag.move(70f, 24f)
    drag.release(65f, 28f, -1300f, 32f)
    drag.cancel()
    check(events == listOf(
        Triple(3, pan, "30.0,2.0"), Triple(3, pan, "-2.5,2.0"), Triple(3, release, "-650.0,16.0"),
    ))
    events.clear()
    val interrupted = begin(horizontal)
    interrupted.move(60f, 20f)
    interrupted.cancel()
    interrupted.cancel()
    begin(downward).cancel()
    check(events == listOf(Triple(3, pan, "25.0,0.0"), Triple(3, cancel, ""), Triple(1, release, "0,0")))

    events.clear()
    val fading = begin(horizontal)
    fading.move(50f, 20f)
    chart.opacity = 0f
    fading.refresh()
    check(target(30f, 2f) == null)
    fading.release(50f, 20f, 60f, 0f)
    check(events == listOf(Triple(3, pan, "20.0,0.0"), Triple(3, release, "30.0,0.0")))
    chart.opacity = 1f

    events.clear()
    val covered = begin(horizontal)
    covered.move(50f, 20f)
    sheet.flags = FLAG_COVERED
    covered.refresh()
    covered.release(55f, 20f, 60f, 0f)
    check(events == listOf(Triple(3, pan, "20.0,0.0"), Triple(3, cancel, "")))
    sheet.flags = 0

    for (block in 0..6) {
        events.clear()
        val active = begin(horizontal)
        active.move(50f, 20f)
        when (block) {
            0 -> chart.flags = FLAG_COVERED
            1 -> chart.flags = FLAG_DISABLED
            2 -> chart.inert = true
            3 -> chart.textFlags = 32
            4 -> chart.motion = motion(30)
            5 -> chart.motion = motion(23)
            6 -> chart.motion = motion(15)
        }
        active.refresh()
        active.release(55f, 20f, 80f, 0f)
        val end = if (block == 6) Triple(3, release, "0,0") else Triple(3, cancel, "")
        check(events == listOf(Triple(3, pan, "20.0,0.0"), end)) { "Interruption $block sent $events" }
        chart.flags = 0
        chart.inert = false
        chart.textFlags = 0
        chart.motion = motion(31)
    }

    events.clear()
    val replaced = begin(horizontal)
    chart.mountedAt++
    replaced.release(40f, 20f, 0f, 0f)
    check(events.isEmpty())
    chart.mountedAt--

    events.clear()
    val stale = begin(horizontal)
    chart.generation++
    stale.release(80f, 20f, 300f, 0f)
    check(events.isEmpty())
    chart.motion = null
    check(target(30f, 2f) == null)
    for (policy in listOf(4, 20)) {
        events.clear()
        chart.motion = motion(policy)
        val moving = begin(checkNotNull(target(30f, 2f)))
        moving.move(50f, 20f)
        moving.release(50f, 20f, 80f, 0f)
        moving.cancel()
        check(events == listOf(Triple(3, pan, "20.0,0.0"), Triple(3, release, "40.0,0.0")))
    }
    chart.motion = motion(6)
    check(target(2f, 30f)?.id == chart.id && target(30f, 2f) == null)

    sheet.motion = motion(31)
    list.motion = motion(3)
    list.contentWidth = list.width
    val shelf = node(4, list.id).apply {
        flags = FLAG_SCROLLS
        contentWidth = width * 2f
    }
    check(target(30f, 2f) == null && hit().choose(scene, 30f, 2f).nodeId == shelf.id)
    check(target(2f, 30f) == null && hit().choose(scene, 2f, 30f).nodeId == list.id)
    sheet.motion = motion(12)
    list.motion = null
    for (dx in listOf(-20f, 20f)) {
        check(hit().choose(scene, dx, -20f).nodeId == list.id)
        check(target(dx, -20f) == null) { "The vertical list owns a diagonal tie" }
    }
    list.contentHeight = list.height
    check(target(20f, -20f)?.id == sheet.id) { "A horizontal shelf cannot claim a vertical tie" }
    sheet.motion = motion(31)
    list.motion = motion(3)
    list.contentHeight = 400f
    shelf.contentWidth = shelf.width
    check(target(30f, 2f)?.id == sheet.id)

    val button = node(5, list.id).apply { flags = FLAG_PRESSABLE }
    list.children = intArrayOf(button.id, chart.id)
    chart.flags = FLAG_DISABLED
    chart.motion = motion(4)
    check(hit().pressableId == button.id) { "A disabled pan blocked the button underneath" }
    chart.motion = motion(7)
    check(hit().pressableId == 0) { "The explicit scroll axis must still participate in the hit" }
}
