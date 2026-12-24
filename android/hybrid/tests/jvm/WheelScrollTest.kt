package exact.android

internal fun testWheelScroll() {
    check(CANVAS_SCROLL)
    checkWheelHandoff()
    // Android counts a turn away from the user, which shows earlier content, as positive.
    requireHybridEquals(WheelStep(false, 64), wheelStep(0f, -64f, shift = false), "down")
    requireHybridEquals(WheelStep(false, -64), wheelStep(0f, 64f, shift = false), "up")
    requireHybridEquals(WheelStep(true, 64), wheelStep(64f, 0f, shift = false), "tilt right")
    requireHybridEquals(WheelStep(true, 64), wheelStep(0f, -64f, shift = true), "shift and down")
    requireHybridEquals(WheelStep(true, -64), wheelStep(-64f, 0f, shift = true), "shift and tilt left")
    requireHybridEquals(WheelStep(false, 30), wheelStep(10f, -30f, shift = false), "the longer axis wins")
    requireHybridEquals(null, wheelStep(0f, 0.4f, shift = false), "less than half a pixel")
    requireHybridEquals(null, wheelStep(0f, Float.NaN, shift = false), "invalid axis")

    val scene = SceneState()
    fun scroller(id: Int, parent: Int, top: Float, height: Float, contentWidth: Float, contentHeight: Float) =
        SceneNode(id).also {
            it.parentId = parent
            it.kind = KIND_SCROLL
            it.flags = FLAG_SCROLLS
            it.y = top
            it.width = 240f
            it.height = height
            it.contentWidth = contentWidth
            it.contentHeight = contentHeight
            scene.nodes[id] = it
        }
    val page = scroller(1, 0, 0f, 300f, 240f, 700f).apply { children = intArrayOf(2, 3) }
    val list = scroller(2, 1, 0f, 100f, 240f, 150f)
    val rail = scroller(3, 1, 100f, 100f, 720f, 100f)
    scene.roots = intArrayOf(1)

    fun wheel(y: Float, right: Float = 0f, up: Float = 0f): Int {
        val hit = hitTestScene(scene, 0, { null }, 20f, y, wheel = true)
        var moved = 0
        scene.scrollByWheel(hit, wheelStep(right, up, shift = false)!!, density = 2f) { node, offset ->
            moved = node.id
            if (node === rail) node.moveScroll(offset, node.scrollY) else node.moveScroll(node.scrollX, offset)
        }
        return moved
    }
    fun expect(moved: Int, y: Float, right: Float = 0f, up: Float = 0f, offset: Float) {
        requireHybridEquals(moved, wheel(y, right, up), "target at $y for ($right, $up)")
        val node = scene.nodes[moved] ?: return
        requireHybridEquals(offset, if (node === rail) node.scrollX else node.scrollY, "offset of $moved")
    }
    expect(2, 50f, up = -64f, offset = 32f)
    expect(2, 50f, up = -64f, offset = 50f) // The step ends with the list.
    expect(1, 50f, up = -64f, offset = 32f) // The next one moves the page.
    page.scrollY = 0f
    // A vertical wheel never moves a rail, and a sideways one never moves the page.
    expect(1, 150f, up = -64f, offset = 32f)
    expect(1, 150f, up = 64f, offset = 0f)
    expect(0, 150f, up = 64f, offset = 0f)
    expect(3, 150f, right = 64f, offset = 32f)
    expect(0, 250f, right = 64f, offset = 0f)

    // A finger may not pan this list. `touch-action` says nothing about a wheel.
    list.scrollY = 0f
    list.motion = CanvasMotion(0, 0, 1, 0f, 0f, 1f, timing = null)
    val hit = hitTestScene(scene, 0, { null }, 20f, 50f)
    requireHybridEquals(0, hit.scrollId, "no scroller for a finger")
    expect(2, 50f, up = -64f, offset = 32f)
    list.inert = true
    expect(1, 50f, up = -64f, offset = 32f)

    // A turn too small to scroll stays with the overlay instead of reaching the native view under it.
    fun taken(over: Boolean, native: Boolean) = scene.takeWheel(
        CanvasHitResult().apply { hitAny = over }, null, 2f, nativeFirst = true, { native },
    ) { _, _ -> error("nothing scrolls") }
    requireHybridEquals(true, taken(over = true, native = true), "small step over an overlay")
    requireHybridEquals(false, taken(over = false, native = true), "small step over a native view")
    requireHybridEquals(false, taken(over = true, native = false), "small step with no native view")
}

private fun checkWheelHandoff() {
    // The last inner offset must survive a wheel handoff while the first report is in flight.
    val nested = SceneState().apply { roots = intArrayOf(1) }
    val offsets = mutableListOf<Pair<Int, Float>>()
    val reports = CanvasScrollReports(nested) { id, offset -> offsets.add(id to offset) }
    fun step(id: Int, offset: Float) {
        val node = nested.nodes.getOrPut(id) {
            SceneNode(id).apply {
                parentId = id - 1
                flags = FLAG_SCROLLS
                width = 100f
                height = 100f
                contentHeight = 300f
            }
        }
        node.scrollY = offset
        reports.offer(node, force = false)
    }
    step(2, 100f)
    step(2, 200f)
    reports.finishWheel(0)
    step(1, 100f)
    reports.complete(2, true, 0f, 0f)
    reports.sendPending(0, moving = 1)
    reports.flush(0, settled = false)
    reports.complete(2, true, 0f, 0f)
    reports.sendPending(0)
    reports.flush(0)
    check(offsets == listOf(2 to 100f, 2 to 200f, 1 to 100f)) { "Wheel handoff lost a report: $offsets" }
}
