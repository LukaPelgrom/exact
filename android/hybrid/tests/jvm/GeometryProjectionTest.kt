package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

internal fun SceneState.applyTextMetadata(tag: Int, traits: Int = 0, right: Float = 7f, id: Int = 1) {
    val buf = ByteBuffer.allocate(112).order(ByteOrder.LITTLE_ENDIAN)
    buf.putLong(revision + 1).putInt(1).put(0.toByte())
    buf.putInt(1).putInt(1).putInt(0).putInt(0)
    buf.putInt(1).putInt(id).put(MASK_META_STR.toByte())
    repeat(4) { buf.putInt(0) }
    buf.put(tag.toByte())
    if (tag == 1 || tag == 3 || tag == 5 || tag == 6) buf.putInt(traits).putInt(0)
    if (tag == 5 || tag == 6) buf.putFloat(4f).putFloat(20f)
    if (tag == 3 || tag == 4 || tag == 6) buf.putFloat(3f).putFloat(right).putFloat(5f).putFloat(19f)
    repeat(4) { buf.putInt(0) }
    applyDelta(buf.array().copyOf(buf.position()))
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

internal fun testFieldPlacement() {
    val scene = SceneState()
    val outer = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        y = 56f
        width = 160f
        height = 96f
        scrollY = 32f
    }
    val inner = SceneNode(2).apply {
        parentId = outer.id
        flags = FLAG_SCROLLS
        x = 80f
        y = 16f
        width = 100f
        height = 100f
        scrollX = 20.1f
    }
    val field = SceneNode(3).apply {
        parentId = inner.id
        kind = KIND_FIELD
        x = 12f
        y = 4f
        width = 120f
        height = 48f
    }
    for (node in listOf(outer, inner, field)) scene.nodes[node.id] = node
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

internal fun testFieldReveal() {
    val scene = SceneState()
    fun port(id: Int, height: Float) = SceneNode(id).also {
        it.flags = FLAG_SCROLLS
        it.height = height
        it.contentHeight = 700f
        scene.nodes[id] = it
    }
    val outer = port(1, 700f)
    val inner = port(2, 600f).apply {
        parentId = 1
        y = 100f
    }
    val field = SceneNode(3).apply {
        kind = KIND_FIELD
        parentId = 2
        width = 240f
        y = 540f
        height = 40f
    }
    scene.nodes[3] = field
    val focus = FieldFocus(3, field.generation)
    fun reveal(): Boolean {
        scene.revision++
        return focus.reveal(scene, 0) { node, y -> node.moveScroll(node.scrollX, y) }
    }
    check(!reveal())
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
    scene.applyTextMetadata(6, id = field.id)
    val padded = checkNotNull(field.fieldHints)
    check(padded.scrollMarginBottom == 20f && padded.top == 3f && padded.left == 19f)
    scene.applyTextMetadata(1, id = field.id)
    inner.scrollY = 0f
    check(reveal() && inner.scrollY == 300f)
    field.fieldHints = FieldHints(0, 0, scrollMarginBottom = -10f)
    inner.height = 260f
    check(reveal() && inner.scrollY == 320f)
    field.generation++
    inner.height = 240f
    check(!reveal() && inner.scrollY == 320f)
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
