package exact.android

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import com.sun.management.ThreadMXBean
import java.lang.management.ManagementFactory
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal fun testSiblingPaintOrder() {
    val scene = SceneState()
    val parent = SceneNode(1).apply {
        width = 240f
        height = 160f
        children = intArrayOf(2, 3)
    }
    scene.nodes[1] = parent
    for (id in parent.children) {
        scene.nodes[id] = SceneNode(id).apply {
            parentId = 1
            width = 160f
            height = 100f
            flags = FLAG_PRESSABLE
            label = if (id == 2) "Red" else "Blue"
        }
    }
    fun apply(raised: Boolean, top: Int) {
        val buf = ByteBuffer.allocate(80).order(ByteOrder.LITTLE_ENDIAN)
        buf.putLong(scene.revision + 1).putInt(1).put(0.toByte())
        buf.putInt(1).putInt(1).putInt(0).putInt(0)
        buf.putInt(1).putInt(1).put(MASK_CHILDREN.toByte())
        if (raised) {
            buf.putInt(Int.MIN_VALUE or 2).putInt(3).putInt(2).putInt(2).putInt(3)
        } else {
            buf.putInt(2).putInt(2).putInt(3)
        }
        repeat(4) { buf.putInt(0) }
        parent.renderDirty = false
        scene.applyDelta(buf.array().copyOf(buf.position()))
        check(parent.renderDirty)
        check(parent.readingChildren.contentEquals(intArrayOf(2, 3)))
        requireHybridEquals(top, parent.children.last(), "painted last")
        requireHybridEquals(top, hitTestScene(scene, 0, { null }, 100f, 60f).pressableId, "tap")
        requireHybridEquals(top, CanvasAccessibility.hitVirtualAt(scene, 100f, 60f, 240f, 160f), "explore by touch")
    }
    apply(true, 2)
    apply(false, 3)
    apply(true, 2)
    parent.reset(4)
    check(parent.readingChildren.isEmpty())
    val short = ByteBuffer.allocate(12)
    check(!short.hasBothOrders(Int.MIN_VALUE or 2))
    check(!short.hasBothOrders(Int.MIN_VALUE))
}

internal fun testRoundedBoxClips() {
    checkClippedTextButton()
    val primitives = CanvasPrimitives(
        1f, TextMeasurer(1f), ExactVectorRenderer(Resources.getSystem().assets), ExactThemeState(),
    )
    val canvas = object : Canvas() {
        var clips = 0
        var borders = 0

        override fun clipPath(path: Path): Boolean {
            clips++
            return true
        }

        override fun drawPath(path: Path, paint: Paint) {
            borders++
        }
    }
    val box = SceneNode(1).apply {
        radiusTL = 32f
        radiusBL = 32f
        clipH = 64f
        borderColorRight = 0xffff0000.toInt()
    }
    val heap = ManagementFactory.getPlatformMXBean(ThreadMXBean::class.java)
    check(heap.isThreadAllocatedMemoryEnabled)
    for (right in listOf(32f, 48f)) {
        box.borderRight = right
        box.clipW = 64f - right
        fun batch(): Long {
            canvas.clips = 0
            canvas.borders = 0
            val before = heap.currentThreadAllocatedBytes
            repeat(1000) {
                primitives.clipChildren(canvas, box, 64f, 64f, true)
                primitives.drawBorders(canvas, box, 64f, 64f, true)
            }
            return heap.currentThreadAllocatedBytes - before
        }
        batch()
        val bytes = minOf(batch(), batch(), batch())
        requireHybridEquals(if (right == 32f) 1000 else 2000, canvas.clips, "clip count for right border $right")
        requireHybridEquals(1000, canvas.borders, "draw count for right border $right")
        requireHybridEquals(0L, bytes, "bytes allocated by 1000 clips and borders with right width $right")
    }
}

private fun checkClippedTextButton() {
    val scene = SceneState()
    scene.roots = intArrayOf(1)
    val port = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        width = 100f
        height = 100f
        contentHeight = 160f
        scrollY = 40f
        clipEnabled = true
        clipW = width
        clipH = height
        children = intArrayOf(2)
    }
    scene.nodes[1] = port
    scene.nodes[2] = SceneNode(2).apply {
        parentId = 1
        y = 40f
        width = 100f
        height = 24f
        children = intArrayOf(3)
    }
    scene.nodes[3] = SceneNode(3).apply {
        kind = KIND_TEXT
        parentId = 2
        flags = FLAG_PRESSABLE
        role = ROLE_BUTTON
        text = "Go"
        width = 24f
        height = 24f
    }
    val transform = GestureController.TransformState().apply { tx = 10f }
    val sample: (Int) -> GestureController.TransformState? = { if (it == 1) transform else null }
    fun expect(x: Float, y: Float, visible: Boolean) {
        val hit = hitTestScene(scene, 0, sample, x, y)
        requireHybridEquals(visible, hit.pressableId == 3, "text button at ($x, $y)")
        for (native in listOf(false, true)) {
            val id = CanvasAccessibility.hitVirtualAt(scene, x, y, 120f, 120f, sample, nativeViewsEnabled = native)
            requireHybridEquals(visible, id == 3, "exploration at ($x, $y) with native views $native")
        }
    }
    expect(15f, 5f, true)
    port.radiusTL = 50f
    expect(15f, 5f, false)
    expect(30f, 20f, true)
    transform.rotateDeg = 90f
    transform.scale = 0.5f
    expect(82.5f, 27.5f, false)
    expect(75f, 35f, true)
    port.clipEnabled = false
    expect(82.5f, 27.5f, true)
}

internal fun SceneState.applyTextMetadata(tag: Int, traits: Int = 0, right: Float = 7f, id: Int = 1, caret: Int? = null) {
    val buf = ByteBuffer.allocate(112).order(ByteOrder.LITTLE_ENDIAN)
    buf.putLong(revision + 1).putInt(1).put(0.toByte())
    buf.putInt(1).putInt(1).putInt(0).putInt(0)
    buf.putInt(1).putInt(id).put(MASK_META_STR.toByte())
    repeat(4) { buf.putInt(0) }
    buf.put(tag.toByte())
    if (tag == 1 || tag == 3 || tag == 5 || tag == 6) {
        buf.putInt(if (caret == null) traits else traits or (1 shl 20)).putInt(0)
        if (caret != null) buf.putInt(caret)
    }
    if (tag == 5 || tag == 6) buf.putFloat(4f).putFloat(20f)
    if (tag == 3 || tag == 4 || tag == 6) buf.putFloat(3f).putFloat(right).putFloat(5f).putFloat(19f)
    repeat(4) { buf.putInt(0) }
    applyDelta(buf.array().copyOf(buf.position()))
}

internal fun testWrappedLineSpacing() {
    // Poppins at 32 dp and 460 dpi. Paint counts the 9 px gap in its return value.
    val paint = object : android.text.TextPaint() {
        var gap = 9

        override fun getFontMetricsInt(out: android.graphics.Paint.FontMetricsInt?): Int {
            out?.ascent = -97
            out?.descent = 32
            out?.leading = gap
            return 129 + gap
        }
    }
    val measurer = TextMeasurer(2.875f)
    fun spacing(height: Float) = measurer.layout("One two three four", paint, 317, height, 0).spacingAdd
    requireHybridEquals(9f, spacing(48f), "request 9 px extra for a 129 px advance")
    requireHybridEquals(-11f, spacing(44f), "tight lines keep the gap in the spacing calculation")
    requireHybridEquals(0f, spacing(0f), "normal spacing stays with the platform")
    requireHybridEquals(0f, spacing(45f), "a rounded 129 px pitch needs no extra spacing")
    val out = FloatArray(3)
    multilineMetrics(90f, 1055, 5f, 20, 36, -36f, 12f, 20f, false, 2.625f, out)
    requireHybridEquals(1055f / 2.625f, out[1], "keep the physical layout height")
    multilineMetrics(90f, 446, 5f, 11, 27, -27f, 9f, 20.25f, false, 2f, out)
    requireHybridEquals(223f, out[1], "eleven lines fit the requested frame")
    paint.gap = 0
    requireHybridEquals(9f, spacing(48f), "removing the gap preserves the requested line height")
}

internal fun testDrawPaintDecorations() {
    val measurer = TextMeasurer(1f)
    val label = SceneNode(1).apply { kind = KIND_TEXT }
    fun paint(flags: Int): Paint {
        label.textFlags = flags
        return measurer.drawPaintFor(label, -1)
    }
    val plain = paint(0)
    val strike = paint(8)
    val under = paint(4)
    val both = paint(12)
    // A cached layout retains its paint while other labels draw in the same face and ink.
    check(!plain.isUnderlineText && !plain.isStrikeThruText)
    check(!strike.isUnderlineText && strike.isStrikeThruText)
    check(under.isUnderlineText && !under.isStrikeThruText)
    check(both.isUnderlineText && both.isStrikeThruText)
    check(paint(0) === plain)
}

internal fun testLabelInsets() {
    val scene = SceneState()
    val label = SceneNode(1).apply {
        kind = KIND_TEXT
        text = "Ready for pickup"
        width = 134f
        height = 52f
    }
    scene.nodes[1] = label
    fun change(right: Float?, repaint: Boolean) {
        label.renderDirty = false
        label.singleLineState = 1
        if (right == null) scene.applyTextMetadata(0) else scene.applyTextMetadata(4, right = right)
        requireHybridEquals(repaint, label.renderDirty, "repaint after right inset becomes $right")
        requireHybridEquals(if (repaint) 0 else 1, label.singleLineState, "wrap decision after inset update")
    }
    change(7f, true)
    val edges = checkNotNull(label.fieldHints)
    check(edges.top == 3f && edges.right == 7f && edges.bottom == 5f && edges.left == 19f)
    // At 2 px per dp the content starts at (38, 6). Both painters draw the same 66 px run.
    val paint = Paint().apply { color = -1 }
    fun checkRun(glyphs: Boolean, end: Int) {
        val pixels = Bitmap.createBitmap(104, 24, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(pixels)
        canvas.drawLabel(label, 2f, label.shownWidth * 2f, label.shownHeight * 2f, drawGlyphs = {
            if (glyphs) canvas.drawRect(38f, 6f, 104f, 8f, paint)
            glyphs
        }) { width ->
            check(!glyphs)
            requireHybridEquals(216f, width, "wrap at the committed content width")
            canvas.drawRect(0f, 0f, 66f, 2f, paint)
        }
        val ink = (0 until pixels.width).filter { pixels.getPixel(it, 6) != 0 }
        check(ink == (38 until end).toList()) { "Expected ink from 38 to ${end - 1} at y=6, got $ink" }
        canvas.drawRect(0f, 0f, 2f, 2f, paint)
        requireHybridEquals(-1, pixels.getPixel(0, 0), "canvas restored after label")
    }
    checkRun(glyphs = true, end = 104)
    checkRun(glyphs = false, end = 104)
    label.layoutSample = doubleArrayOf(0.0, 0.0, 50.0, 12.0)
    checkRun(glyphs = true, end = 100)
    checkRun(glyphs = false, end = 100)
    label.layoutSample = null
    change(7f, false)
    change(24f, true)
    change(null, true)
    check(label.fieldHints == null)
}

internal fun testNativeViewAndVideoGeometryProjectionParity() {
    fun buildScene(leafKind: Int): SceneState {
        val s = SceneState()
        s.roots = intArrayOf(1)
        s.nodes[1] = SceneNode(1).apply {
            width = 400f
            height = 800f
            children = intArrayOf(2, 5, 6)
        }
        s.nodes[2] = SceneNode(2).apply {
            parentId = 1
            x = 12f
            y = 20f
            width = 240f
            height = 180f
            opacity = 0.85f
            flags = FLAG_SCROLLS
            scrollX = 15f
            scrollY = 25f
            children = intArrayOf(3, 4)
        }
        s.nodes[3] = SceneNode(3).apply {
            parentId = 2
            kind = leafKind
            x = 30f
            y = 40f
            width = 160f
            height = 120f
            opacity = 0.9f
        }
        s.nodes[4] = SceneNode(4).apply {
            parentId = 2
            kind = leafKind
            x = 30f
            y = 500f
            width = 100f
            height = 60f
        }
        s.nodes[5] = SceneNode(5).apply {
            parentId = 1
            kind = leafKind
            x = 10f
            y = 260f
            width = 120f
            height = 80f
            flags = FLAG_COVERED
        }
        s.nodes[6] = SceneNode(6).apply {
            parentId = 1
            kind = leafKind
            x = 10f
            y = 360f
            width = 120f
            height = 80f
        }
        return s
    }

    val transforms = HashMap<Int, GestureController.TransformState>()
    transforms[2] = GestureController.TransformState().apply {
        tx = 8f
        ty = -4f
        scale = 1.1f
        opacity = 0.95f
    }
    transforms[3] = GestureController.TransformState().apply {
        tx = 5f
        ty = 10f
        scale = 0.8f
    }
    transforms[6] = GestureController.TransformState().apply {
        heightOverride = 0f
    }
    val tf: (Int) -> GestureController.TransformState? = { transforms[it] }

    val videoScene = buildScene(KIND_VIDEO)
    val nvScene = buildScene(KIND_NATIVE_VIEW)
    val ids = setOf(3, 4, 5, 6)
    val ancestors = computeNativeViewAncestorsGeometry(nvScene, ids)

    val videoOrder = ArrayList<Int>()
    ExactVideoHost.collectVideoPaintOrder(videoScene, ids, ancestors, videoOrder)
    val nvOrder = ArrayList<Int>()
    collectNativeViewPaintOrderGeometry(nvScene, ids, ancestors, nvOrder)
    requireHybridEquals(videoOrder, nvOrder, "video and native-view paint order match")

    fun assertClose(expected: Float, actual: Float, label: String) {
        requireHybridTrue(kotlin.math.abs(expected - actual) <= 1e-4f) {
            "$label: expected <$expected>, got <$actual>"
        }
    }
    val vp3 = requireNotNull(ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes[3]!!, transformFor = tf))
    val np3 = requireNotNull(projectNativeViewGeometryCore(nvScene, nvScene.nodes[3]!!, transformFor = tf))
    assertClose(vp3.leftDp, np3.leftDp, "leftDp parity")
    assertClose(vp3.topDp, np3.topDp, "topDp parity")
    assertClose(vp3.widthDp, np3.widthDp, "widthDp parity")
    assertClose(vp3.heightDp, np3.heightDp, "heightDp parity")
    assertClose(vp3.visLeft, np3.visLeft, "visLeft parity")
    assertClose(vp3.visTop, np3.visTop, "visTop parity")
    assertClose(vp3.visRight, np3.visRight, "visRight parity")
    assertClose(vp3.visBottom, np3.visBottom, "visBottom parity")
    assertClose(vp3.localClipLeftDp, np3.localClipLeftDp, "localClipLeftDp parity")
    assertClose(vp3.localClipTopDp, np3.localClipTopDp, "localClipTopDp parity")
    assertClose(vp3.localClipRightDp, np3.localClipRightDp, "localClipRightDp parity")
    assertClose(vp3.localClipBottomDp, np3.localClipBottomDp, "localClipBottomDp parity")
    assertClose(vp3.alpha, np3.alpha, "alpha parity")
    assertClose(vp3.scale, np3.scale, "scale parity")
    assertClose(vp3.rotationDeg, np3.rotationDeg, "rotationDeg parity")

    for (culledId in intArrayOf(4, 5, 6)) {
        requireHybridEquals(
            null,
            ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes[culledId]!!, transformFor = tf),
            "video culled node $culledId",
        )
        requireHybridEquals(
            null,
            projectNativeViewGeometryCore(nvScene, nvScene.nodes[culledId]!!, transformFor = tf),
            "native-view culled node $culledId",
        )
    }

    for (scene in listOf(videoScene, nvScene)) {
        scene.nodes.getValue(2).layoutSample = doubleArrayOf(20.0, 30.0, 220.0, 170.0)
        scene.nodes.getValue(3).layoutSample = doubleArrayOf(45.0, 55.0, 130.0, 100.0)
    }
    val shown = requireNotNull(projectNativeViewGeometryCore(nvScene, nvScene.nodes.getValue(3), transformFor = { null }))
    val video = requireNotNull(ExactVideoHost.projectVideoGeometry(videoScene, videoScene.nodes.getValue(3), transformFor = { null }))
    assertClose(50f, shown.leftDp, "native view uses the displayed position through a scrolling parent")
    assertClose(60f, shown.topDp, "displayed top")
    assertClose(130f, shown.widthDp, "displayed width")
    assertClose(100f, shown.heightDp, "displayed height")
    assertClose(shown.leftDp, video.leftDp, "video follows the displayed frame")
    assertClose(shown.widthDp, video.widthDp, "video follows the displayed width")

    // A poster can occupy a painted box without mounting a video player.
    val boxScene = buildScene(KIND_BOX)
    val box = boxScene.nodes.getValue(3)
    val scroller = boxScene.nodes.getValue(2)
    scroller.scrollY = 65f
    requireHybridEquals(null, ExactVideoHost.projectVideoGeometry(boxScene, box), "a box cannot play video")
    val poster = requireNotNull(projectMediaGeometry(boxScene, box))
    assertClose(-5f, poster.topDp, "poster tracks the scroll")
    assertClose(25f, poster.localClipTopDp, "poster clips at the scroll edge")
    scroller.scrollY = 160f
    requireHybridEquals(null, projectMediaGeometry(boxScene, box), "fully clipped poster")

    // At 420 dpi this top is exactly halfway between two pixels.
    scroller.y = 212f
    scroller.scrollY = box.y
    box.height = 88.1f
    requireHybridEquals(212f, projectMediaGeometry(boxScene, box)?.topDp, "preserve the unscaled origin")

    // A poster is content of the box. Its own clip can be tighter than the scroll port.
    box.clipEnabled = true
    box.clipX = 4f
    box.clipY = 7f
    box.clipW = 116f
    box.clipH = 60f
    val inset = requireNotNull(projectMediaGeometry(boxScene, box))
    assertClose(4f, inset.localClipLeftDp, "poster follows the box clip")
    assertClose(67f, inset.localClipBottomDp, "poster respects the clipped bottom")

    scroller.scrollY = 0f
    val turn = GestureController.TransformState().apply { rotateDeg = 45f }
    fun turnedPoster() = projectMediaGeometry(boxScene, box) { if (it == box.id) turn else null }
    val turned = requireNotNull(turnedPoster())
    assertClose(4f, turned.localClipLeftDp, "rotation preserves the poster's left inset")
    assertClose(7f, turned.localClipTopDp, "rotation preserves the poster's top inset")
    assertClose(120f, turned.localClipRightDp, "rotation preserves the poster's right edge")
    assertClose(67f, turned.localClipBottomDp, "rotation preserves the poster's bottom edge")
    box.clipW = 0f
    requireHybridEquals(null, turnedPoster(), "an empty clip stays empty after rotation")
    box.flags = FLAG_SCROLLS
    box.scrollY = 12f
    assertClose(12f, requireNotNull(turnedPoster()).localClipTopDp, "poster scrolls with box content")

    scroller.scrollY = box.y
    box.kind = KIND_VIDEO
    val player = requireNotNull(ExactVideoHost.projectVideoGeometry(boxScene, box))
    assertClose(0f, player.localClipTopDp, "the player ignores its own content clip")
    requireHybridEquals(212f, player.topDp, "the player keeps the same fractional edge as the poster")

    // Incoming route native-view conflict detection matches outgoing conflict fencing.
    val pbScene = SceneState().apply {
        roots = intArrayOf(1)
        nodes[1] = SceneNode(1).apply {
            width = 400f
            height = 800f
            children = intArrayOf(2, 3)
        }
        nodes[2] = SceneNode(2).apply {
            parentId = 1
            width = 400f
            height = 800f
            flags = FLAG_COVERED
            children = intArrayOf(4)
        }
        nodes[3] = SceneNode(3).apply {
            parentId = 1
            width = 400f
            height = 800f
        }
        nodes[4] = SceneNode(4).apply {
            parentId = 2
            kind = KIND_NATIVE_VIEW
            width = 200f
            height = 100f
        }
        val e1 = SceneEntry(1L, 2, 1, 0f, 0f, 0, 0, 0, 0, true, false, false, isBackTop = false, isBackIncoming = true)
        val e2 = SceneEntry(2L, 3, 1, 0f, 0f, 1, 0, 0, 0, true, false, false, isBackTop = true)
        entries.add(e1)
        entries.add(e2)
        entryByNode[2] = e1
        entryByNode[3] = e2
    }
    val pbAncestors = computeNativeViewAncestorsGeometry(pbScene, setOf(4))
    val pb = PredictiveBackController()
    requireHybridEquals(true, pb.onStarted(pbScene, ExactPredictiveBack.EDGE_LEFT, 100f, false, false), "pb started")
    requireHybridEquals(true, pb.anyIncomingMatches { pbAncestors.contains(it) }, "incoming native-view ancestor detected")
    requireHybridEquals(false, pb.anyIncomingMatches { it == 3 }, "outgoing node is not incoming")

    // Strict native-view occlusion ignores rounded or translucent overlays and honours opaque unrounded ones.
    val occScene = SceneState().apply {
        trackNativeViews = true
        roots = intArrayOf(1)
        nodes[1] = SceneNode(1).apply {
            width = 300f
            height = 300f
            children = intArrayOf(2, 3)
        }
        nodes[2] = SceneNode(2).apply {
            parentId = 1
            kind = KIND_NATIVE_VIEW
            width = 100f
            height = 100f
        }
        nodes[3] = SceneNode(3).apply {
            parentId = 1
            width = 100f
            height = 100f
            bgColor = 0xFF000000.toInt()
            radiusTL = 12f
        }
    }
    val cover = occScene.nodes[3]!!
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "rounded overlay must not hide native view behind punched canvas",
    )
    cover.radiusTL = 0f
    cover.bgColor = 0xF5000000.toInt()
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "translucent alpha-245 overlay must not hide native view",
    )
    cover.bgColor = 0xFF000000.toInt()
    cover.width = 99f
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
        "99dp overlay must not hide 100dp native view under strict containment tolerance",
    )
    cover.width = 100f
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "fully opaque unrounded pointer-auto overlay hides covered native view",
    )
    val panel = occScene.nodes[1]!!
    occScene.nodes[2]!!.kind = KIND_VIDEO
    fun checkCover(node: SceneNode, alpha: Float, phase: String, plain: Boolean, strict: Boolean = plain) {
        val fade = GestureController.TransformState().apply { opacityOverride = alpha }
        for (cache in listOf(null, OcclusionSyncCache())) {
            val label = "$phase at $alpha toward ${node.opacity}, cached=${cache != null}"
            fun covered(strict: Boolean, ax: Boolean = false) = occScene.coveredByLaterSibling(
                2, 0f, 0f, 100f, 100f, { if (it == node.id) fade else null },
                forAccessibility = ax, strictOpaqueUnrounded = strict, cache = cache,
            )
            requireHybridEquals(plain, covered(false), "plain $label")
            requireHybridEquals(strict, covered(true), "strict $label")
            if (node === cover) requireHybridEquals(cover.opacity == 1f, covered(false, true), "accessibility $label")
        }
    }
    for (target in listOf(1f, 0f)) {
        panel.opacity = target
        checkCover(panel, 1f - target, "panel first frame", true)
        checkCover(panel, 1f - target, "panel delay", true)
        checkCover(panel, 0.5f, "panel midpoint", true)
        checkCover(panel, target, "panel end", target > 0f)
        checkCover(panel, Float.NaN, "panel settled", target > 0f)
        panel.opacity = 1f
        cover.opacity = target
        for (alpha in listOf(0f, 0.5f, 0.995f, 1f)) {
            checkCover(cover, alpha, "sibling", alpha == 1f)
        }
        cover.opacity = 1f
    }
    panel.opacity = 0.5f
    checkCover(panel, Float.NaN, "static panel", plain = false, strict = true)
    panel.opacity = 1f
    occScene.nodes[2]!!.kind = KIND_NATIVE_VIEW
    cover.textFlags = 32 // pointer-events: none
    requireHybridEquals(
        false,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "fully opaque pointer-events:none overlay must not hide interactive native view",
    )
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = false),
        "visual-only occlusion still recognises opaque pointer-events:none overlay",
    )
    occScene.nodes[4] = SceneNode(4).apply {
        parentId = 3
        width = 100f
        height = 100f
        bgColor = 0xFF000000.toInt()
    }
    cover.children = intArrayOf(4)
    requireHybridEquals(
        true,
        occScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true),
        "opaque pointer-events:auto child inside pointer-events:none parent still occludes",
    )
}

private class NestedField {
    val scene = SceneState()
    private fun node(id: Int, parent: Int = 0) = SceneNode(id).also {
        it.parentId = parent
        scene.nodes[id] = it
    }

    val outer = node(1).apply { flags = FLAG_SCROLLS }
    val inner = node(2, outer.id).apply { flags = FLAG_SCROLLS }
    val field = node(3, inner.id).apply { kind = KIND_FIELD }
}

internal fun testFieldPlacement() = with(NestedField()) {
    outer.y = 56f
    outer.width = 160f
    outer.height = 96f
    outer.scrollY = 32f

    inner.x = 80f
    inner.y = 16f
    inner.width = 100f
    inner.height = 100f
    inner.scrollX = 20.1f

    field.x = 12f
    field.y = 4f
    field.width = 120f
    field.height = 48f
    with(FieldPlacement()) {
        check(resolve(scene, field, 0, 2.5f))
        check(port == inner.id && portX == 12f && portY == 4f)
        check(x == 72f && y == 44f)
        check(left == 8f && top == 12f && right == 88f && bottom == 48f)
        check(resolve(scene, field, inner.id, 2.5f))
        check(x == -8f && y == 4f && left == 8f && top == 0f && right == 108f)
        outer.scrollY = 96f
        check(resolve(scene, field, 0, 2.5f) && top >= bottom)
        field.parentId = 0
        check(resolve(scene, field, 0, 2.5f))
        check(port == 0 && left == 0f && top == 0f && right == field.width && bottom == field.height)
    }
}

internal fun testSlidingField() = with(NestedField()) {
    outer.flags = 0
    inner.flags = 0
    val target = ByteBuffer.allocate(37).order(ByteOrder.LITTLE_ENDIAN).apply {
        putInt(0x45585446).put(0).putInt(0).putInt(1)
        putInt(inner.id).putFloat(20f).putFloat(40f).putFloat(100f).putFloat(0f).putFloat(0f)
        flip()
    }
    scene.transforms.applyTail(target, scene)
    inner.width = 100f
    inner.height = 60f
    field.x = 12f
    field.y = 8f
    field.width = 32f
    field.height = 20f
    val sample = GestureController.TransformState()
    with(FieldPlacement()) {
        for (progress in listOf(0f, 0.5f, 1f)) {
            sample.tx = (progress - 1f) * 120f
            sample.ty = (progress - 1f) * 40f
            check(resolve(scene, field, 0, 2f) { if (it == inner.id) sample else null })
            requireHybridEquals(12f + progress * 120f, x, "field x at $progress")
            requireHybridEquals(8f + progress * 40f, y, "field y at $progress")
        }
        outer.flags = FLAG_SCROLLS
        outer.width = 160f
        outer.height = 64f
        sample.scale = 0.5f
        check(resolve(scene, field, 0, 2f) { if (it == inner.id) sample else null })
        check(x == 151f && y == 59f && scale == 0.5f)
        check(port == outer.id && portScale == scale && right == 18f && bottom == 10f)
    }
}

internal fun testKeyboardInsets() {
    fun keyboard(bottom: Int, height: Float = 844f) = keyboardHeight(bottom, 144, height, 28f, 3f)
    requireHybridEquals(0f, keyboard(2448), "only the status bar remains")
    requireHybridEquals(816f, keyboard(2448, height = 845f), "a taller window leaves room for content")
    requireHybridEquals(0f, keyboard(144), "hardware keyboard leaves the navigation bar")
    requireHybridEquals(800 / 3f, keyboard(800), "keep the full software keyboard inset")
}

internal fun testFieldReveal() = with(NestedField()) {
    outer.height = 700f
    outer.contentHeight = 700f
    inner.height = 560f
    inner.contentHeight = 700f
    inner.y = 100f
    field.width = 240f
    field.y = 540f
    field.height = 20f

    val focus = FieldFocus(field.id, field.generation)
    fun reveal(): Boolean {
        scene.revision++
        return focus.reveal(scene, 0) { node, y -> node.moveScroll(node.scrollX, y) }
    }
    field.height = 40f
    check(!reveal() && inner.scrollY == 0f && outer.scrollY == 0f)
    scene.roots = intArrayOf(outer.id)
    field.height = 20f
    check(!reveal())
    field.height = 40f
    check(reveal())
    requireHybridEquals(20f, inner.scrollY, "a new line stays visible in the same viewport")
    inner.height = 300f
    outer.height = 380f
    check(reveal())
    requireHybridEquals(280f, inner.scrollY, "inner viewport reveals the bottom edge")
    requireHybridEquals(20f, outer.scrollY, "outer viewport uses the new inner offset")

    scene.applyTextMetadata(5, id = field.id)
    check(reveal())
    val errorBottom = field.y + field.height + 20f - inner.scrollY
    requireHybridEquals(inner.height, errorBottom, "the error fits inside the form")
    requireHybridEquals(outer.height, inner.y + errorBottom - outer.scrollY, "the error clears the keyboard")
    inner.scrollY = 32f
    check(!reveal() && inner.scrollY == 32f)
    inner.height = 280f
    check(reveal() && inner.scrollY == 320f)

    inner.contentHeight = 900f
    inner.scrollY = 560f
    inner.height = 250f
    check(reveal() && inner.scrollY == 536f)
    inner.height = 50f
    check(reveal() && inner.scrollY == field.y)
    inner.height = 30f
    check(!reveal() && inner.scrollY == field.y)
    inner.contentHeight = 585f
    inner.height = 280f
    check(reveal() && inner.scrollY == inner.maxScrollY)
    scene.applyTextMetadata(6, id = field.id, caret = 0)
    val padded = checkNotNull(field.fieldHints)
    check(padded.caretColor == 0 && padded.traits == 0)
    check(padded.scrollMarginBottom == 20f && padded.top == 3f && padded.left == 19f)
    scene.applyTextMetadata(1, id = field.id)
    check(checkNotNull(field.fieldHints).caretColor == null)
    inner.scrollY = 0f
    check(reveal() && inner.scrollY == 300f)

    field.height = 20f
    field.fieldHints = FieldHints(0, 0, scrollMarginBottom = 20f)
    inner.height = 260f
    check(reveal() && inner.scrollY == 320f)
    inner.scrollY = 300f
    field.height = 40f
    field.fieldHints = FieldHints(0, 0, scrollMarginBottom = -10f)
    reveal()
    requireHybridEquals(320f, inner.scrollY, "a new line replaces the validation message")
    field.generation++
    inner.height = 240f
    check(!reveal() && inner.scrollY == 320f)
}

internal fun testKeyboardMotion() {
    val scene = SceneState()
    val motion = scene.keyboardMotion
    fun node(id: Int, parent: Int) = SceneNode(id).apply {
        parentId = parent
        scene.nodes[id] = this
    }
    val root = node(1, 0).apply { clipEnabled = true }
    scene.roots = intArrayOf(root.id)
    val bar = node(2, 1)
    val list = node(3, 1).apply { flags = FLAG_SCROLLS }
    val composer = node(4, 1)
    // `height: 50%; aspect-ratio: 1`, centered.
    val square = node(6, 1)
    val field = node(5, 3).apply {
        kind = KIND_FIELD
        y = 640f
        width = 300f
        height = 40f
    }
    val focus = FieldFocus(field.id, field.generation)
    var reveals = 0
    var rows = 1000f
    motion.pad(WindowSample(400f, 800f, 16f, 0f, 0f, 24f, 0f, 0f), 24f) {}
    // Above a 24dp system bar until the keyboard is taller. A covering page passes its own inset.
    fun layOut(keyboard: Float, extra: Float = 0f, width: Float = 400f, inset: Float = maxOf(24f, keyboard)) {
        val height = 800f - inset
        motion.hold(WindowSample(width, 800f, 16f, 0f, 0f, 24f, 0f, keyboard))
        scene.revision++
        root.height = height
        root.clipH = height
        bar.height = 50f
        list.y = 50f
        list.height = height - 110f - extra
        // Rust reports content that fits as tall as its viewport.
        list.contentHeight = maxOf(rows, list.height)
        list.scrollY = list.scrollY.coerceAtMost(list.maxScrollY)
        composer.y = height - 60f - extra
        composer.height = 60f + extra
        square.width = height / 2
        square.height = height / 2
        square.x = (400f - square.width) / 2
        square.y = height / 4
        focus.reveal(scene, 0) { node, y ->
            node.moveScroll(0f, y)
            reveals++
        }
        motion.release()
    }
    fun close(expected: Float, actual: Float, message: String) =
        requireHybridTrue(kotlin.math.abs(expected - actual) < 0.01f) { "$message: expected $expected, got $actual" }
    fun shows(inset: Float, message: String) {
        close(800f - inset, composer.y + composer.height, "$message: composer bottom")
        close(composer.y, list.y + list.height, "$message: no gap above the composer")
        close(800f - inset, root.height, "$message: root")
        close(800f - inset, root.clipH, "$message: root clip")
        requireHybridTrue(bar.y == 0f && bar.height == 50f && bar.contentHeight == 0f) { "$message: the top bar stays" }
        close(root.height / 2, square.height, "$message: square height")
        close(root.height / 2, square.width, "$message: square width")
        close(root.height / 4, square.y, "$message: square top")
        close((400f - square.width) / 2, square.x, "$message: square left")
    }
    fun offset(expected: Float, message: String) = close(expected, scene.shownScrollY(list), message)
    fun stop(animation: Any) {
        motion.end(animation)
        motion.settle()
    }
    layOut(0f)
    layOut(300f)
    shows(300f, "no animation")
    offset(290f, "the field is revealed")
    layOut(0f)
    list.scrollY = 14f
    reveals = 0

    val show = Any()
    val hide = Any()
    motion.begin(show)
    layOut(300f)
    shows(24f, "before the first frame")
    offset(14f, "the reveal starts with the keyboard")
    requireHybridEquals(1, reveals, "one reveal")
    motion.move(10f)
    shows(24f, "behind the system bar")
    motion.move(162f)
    shows(162f, "opening")
    offset(152f, "the reveal follows the keyboard")
    close(290f, list.scrollY, "gestures and reports read the final offset")
    close(610f, list.maxScrollY, "gestures are limited by the final viewport")
    close(500f, motion.settled { root.height }, "a read between frames sees the final layout")
    shows(162f, "after that read")
    layOut(300f, extra = 20f)
    shows(162f, "an edit while opening")
    layOut(300f)

    val shown = scene.shownScrollY(list)
    motion.end(show)
    motion.begin(hide)
    motion.settle()
    shows(162f, "reversed")
    layOut(0f)
    shows(162f, "reversed layout")
    offset(shown, "a reversal leaves the rows in place")
    // Halfway from 162 to the system bar.
    motion.move(93f)
    offset((shown + list.scrollY) / 2f, "a reversal ends at the final offset")
    stop(hide)
    shows(24f, "hidden")

    // Android starts a reversed opening from the bottom, below where the closing stopped.
    motion.begin(show)
    layOut(300f)
    stop(show)
    shows(300f, "shown")
    motion.begin(hide)
    layOut(0f)
    list.scrollY = 14f
    motion.move(280f)
    motion.end(hide)
    motion.begin(show)
    layOut(300f, extra = 40f)
    motion.move(0f)
    shows(24f, "opening again")
    offset(14f, "the second reveal starts again too")
    close(60f, composer.height, "a composer that grew keeps its height")
    motion.move(162f)
    shows(162f, "opening again halfway")
    close(80f, composer.height, "a composer grows with the keyboard")
    stop(show)
    layOut(300f)

    list.scrollY = list.maxScrollY
    motion.begin(hide)
    layOut(0f)
    motion.move(150f)
    shows(150f, "closing")
    offset(rows - list.height, "closing: the end of the rows stays at the end")
    stop(hide)
    shows(24f, "closed")

    // The rows fit until the keyboard is half open, so nothing scrolls before that.
    rows = 580f
    field.y = 500f
    layOut(0f)
    list.scrollY = 0f
    motion.begin(show)
    layOut(300f)
    motion.move(80f)
    offset(0f, "the rows still fit")
    motion.move(200f)
    val before = scene.shownScrollY(list)
    list.scrollY -= 10f
    offset(before - 10f, "a drag moves the rows at once")
    stop(show)
    offset(140f, "the reveal and the drag both remain")

    // Rows that always fit never leave their place.
    rows = 100f
    layOut(300f)
    motion.begin(hide)
    layOut(0f)
    motion.move(150f)
    list.scrollY = 50f
    offset(0f, "no blank above rows that fit")
    requireHybridEquals(0f, list.maxScrollY, "rows that fit do not scroll")
    list.scrollY = 0f
    motion.move(140f)
    layOut(0f, width = 700f)
    shows(24f, "another window size while closing")
    stop(hide)

    // A page behind the system bar rests under it, so the keyboard moves it from the first frame.
    motion.unpad()
    layOut(0f, inset = 0f)
    motion.begin(show)
    layOut(300f, inset = 300f)
    for (keyboard in listOf(0f, 12f, 162f)) {
        motion.move(keyboard)
        shows(keyboard, "a covering page at $keyboard")
    }
    stop(show)

    // The canvas continues behind a moving keyboard and ends at a still one.
    val window = WindowSample(400f, 800f, 16f, 0f, 0f, 24f, 0f, 300f)
    val edges = ArrayList<Float>()
    motion.begin(show)
    motion.pad(window, 300f) { edges.add(it.bottom) }
    stop(show)
    motion.begin(hide)
    motion.pad(window.copy(keyboard = 0f), 24f) { edges.add(it.bottom) }
    stop(hide)
    motion.pad(window, 300f) { edges.add(it.bottom) }
    motion.begin(show)
    motion.pad(window, 300f) { edges.add(it.bottom) }
    motion.unpad()
    stop(show)
    requireHybridEquals(listOf(24f, 300f, 24f, 300f, 24f), edges, "the canvas edge")
}

internal fun testPhotoRelease() {
    val scene = SceneState()
    val card = SceneNode(4).apply {
        gestureSpec = "photo-transform(min-scale=1, max-scale=4)"
        gestureStyleMask = 7
    }
    scene.nodes[card.id] = card
    val binding = checkNotNull(scene.motionBinding(card, 0))
    val live = mutableMapOf(card.id to binding)
    val sample = GestureController.TransformState()
    fun captureRelease() = checkNotNull(scene.photoSettlement(card.id, live) { node ->
        node.observeTransform { property, x, y ->
            when (property) {
                0 -> {
                    sample.tx = x
                    sample.ty = y
                }
                1 -> sample.scale = x
                2 -> sample.rotateDeg = x
                else -> error("Unexpected photo property $property")
            }
            true
        }
    })

    for (dx in listOf(-236f, 261f)) {
        sample.tx += dx
        val settle = captureRelease()
        scene.revision++
        settle()
        requireHybridEquals(0f, sample.tx, "unchanged translation after release")
    }

    // An action that keeps the whole scene unchanged still settles a pinch.
    sample.scale = 2f
    sample.rotateDeg = 30f
    captureRelease().invoke()
    check(sample.scale == 1f && sample.rotateDeg == 0f)

    val zoom = captureRelease()
    card.gestureAuthoredTx = 15f
    card.gestureAuthoredTy = -8f
    card.gestureAuthoredScale = 2f
    zoom()
    check(sample.tx == 15f && sample.ty == -8f && sample.scale == 2f)
    card.gestureStyleMask = 1
    sample.scale = 3f
    captureRelease().invoke()
    check(sample.scale == 3f)

    val old = captureRelease()
    binding.contactSequence++
    sample.tx = 42f
    old()
    check(sample.tx == 42f)
    val retired = captureRelease()
    live[card.id] = binding.copy()
    retired()
    check(sample.tx == 42f)

    val recycled = captureRelease()
    card.generation++
    recycled()
    check(sample.tx == 42f)
}
