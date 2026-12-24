package exact.android

import java.nio.ByteBuffer

// NativeEvent tags from scene/tables/scene.json, carried by the Rust projection.
internal const val HEIGHT_HANDLE = 12
internal const val TRANSFORM_RELEASE = 13
internal const val PHOTO_HANDLE = 24

internal data class CanvasMotion(
    val kind: Int, val depth: Int, val policy: Int,
    val tx: Float, val ty: Float, val scale: Float,
    val timing: CanvasTiming?,
    val opacityTiming: CanvasTiming? = null,
    val translateTiming: CanvasTiming? = null, val txPct: Float = 0f, val tyPct: Float = 0f,
    val immediate: Int = 0,
) {
    // Only the low two bits restrict scrolling. Layout pan listeners occupy bits 2–4.
    val touch get() = policy and 3
    val hasScale get() = scale != 1f || timing != null
    val observesOpacity get() = opacityTiming != null || immediate and 16 != 0
    val observesTranslate get() = translateTiming != null || immediate and 32 != 0
    val hasTransform get() = hasScale || tx != 0f || ty != 0f || observesOpacity || observesTranslate
    val empty get() = kind == 0 && policy == 0 && !hasTransform
}

internal data class CanvasTiming(val curve: Int, val duration: Float, val delay: Float,
    val p1: Float, val p2: Float, val p3: Float, val p4: Float)

internal fun ByteBuffer.readTiming(): CanvasTiming {
    val curve = int
    check(curve in 0..6 && remaining() >= if (curve == 6) 24 else 20) { "Invalid motion timing" }
    val timing = CanvasTiming(curve, float, float, float, float, float, if (curve == 6) float else 0f)
    with(timing) {
        check(duration.isFinite() && duration >= 0 && delay.isFinite())
        check(p1.isFinite() && p2.isFinite() && p3.isFinite() && p4.isFinite())
        check(curve != 5 || (p1 > 0 && p2 >= 0 && p3 > 0 && delay >= 0))
        check(curve != 6 || (p1 in 0f..1f && p3 in 0f..1f))
    }
    return timing
}

private fun ByteBuffer.skipTiming() {
    val curve = int
    check(curve in 0..6 && remaining() >= if (curve == 6) 24 else 20) { "Invalid motion timing" }
    val duration = float
    val delay = float
    val p1 = float
    val p2 = float
    val p3 = float
    val p4 = if (curve == 6) float else 0f
    check(duration.isFinite() && duration >= 0 && delay.isFinite())
    check(p1.isFinite() && p2.isFinite() && p3.isFinite() && p4.isFinite())
    check(curve != 5 || (p1 > 0 && p2 >= 0 && p3 > 0 && delay >= 0))
    check(curve != 6 || (p1 in 0f..1f && p3 in 0f..1f))
}

internal val SceneNode.hasGesture get() = gestureSpec.isNotEmpty() || motion?.kind == HEIGHT_HANDLE

// LLP 1215.005.000 D1. A missing key retains its value. An identity record clears it.
internal fun SceneState.readMotion(buf: ByteBuffer) {
    if (buf.remaining() < 4 || buf.getInt(buf.position()) != 0x4e544f4d) return
    buf.int
    check(buf.remaining() >= 4) { "Missing motion count" }
    val count = buf.int
    check(count in 1..buf.remaining() / 56) { "Invalid motion count" }
    var lastDirtyParent = 0
    repeat(count) {
        val id = buf.int
        val node = checkNotNull(nodeById(id)) { "Missing motion node" }
        val kind = buf.int
        val depth = buf.int
        val policy = buf.int
        check((kind == 0 && depth == 0) ||
            ((kind == HEIGHT_HANDLE || kind == PHOTO_HANDLE) && depth in 1..MAX_SCENE_DEPTH))
        check(policy in 0..3 || (kind == 0 && policy in 4..31 && policy and 4 != 0)) {
            "Invalid touch policy $policy for motion kind $kind"
        }
        val tx = buf.float
        val ty = buf.float
        val scale = buf.float
        val timed = buf.int
        check(tx.isFinite() && ty.isFinite() && scale.isFinite() && timed in 0..63)
        // Only layout timing is valid without the gesture controller.
        if (!GESTURE_TRANSFORMS) check(timed == 0 || timed == 2) { "Rebuild with the gesture controller for transitions" }
        val style = if (GESTURE_TRANSFORMS) timed else 0
        val immediate = style and (16 or 32)
        check(style and (immediate shr 2) == 0)
        val timing = if (style and 1 != 0) buf.readTiming() else {
            buf.skipTiming()
            null
        }
        layoutMotion.read(node, buf, timed and 2 != 0)
        val opacity = if (style and 4 != 0) buf.readTiming() else null
        val translate = if (style and 8 != 0) buf.readTiming() else null
        val percentages = style and (8 or 32) != 0
        check(!percentages || buf.remaining() >= 8) { "Missing translation percentages" }
        val txPct = if (percentages) buf.float else 0f
        val tyPct = if (percentages) buf.float else 0f
        check(txPct.isFinite() && tyPct.isFinite())
        val empty = kind == 0 && policy == 0 && scale == 1f && timing == null && tx == 0f && ty == 0f &&
            opacity == null && translate == null && immediate == 0
        val prev = node.motion
        val sameBinding = prev != null && prev.kind == kind && prev.depth == depth &&
            prev.policy == policy && prev.scale == scale && prev.timing == timing &&
            prev.opacityTiming == opacity && prev.translateTiming == translate && prev.immediate == immediate
        if (empty && prev == null) return@repeat
        if (sameBinding && prev.tx == tx && prev.ty == ty && prev.txPct == txPct && prev.tyPct == tyPct) return@repeat

        val next = if (empty) null else CanvasMotion(
            kind, depth, policy, tx, ty, scale, timing, opacity, translate, txPct, tyPct, immediate,
        )
        node.motion = next
        if (next == null) motionIds.remove(id) else motionIds.add(id)
        val pureTranslate = sameBinding && next != null
        // EXTF updates the displayed bounds. Adding or removing a transform still changes ownership.
        val movingPan = LAYOUT_PANS && !percentages && pureTranslate && policy and 4 != 0 &&
            prev.hasTransform && (tx != 0f || ty != 0f)
        if (!movingPan) {
            gesturesChanged = true
            axTopologyChanged = true
        }
        if (pureTranslate) {
            val pid = node.parentId
            if (pid != 0 && pid != lastDirtyParent) {
                lastDirtyParent = pid
                val parent = nodeById(pid)
                if (parent != null && !parent.isScrollable) markEnclosingRowDirty(pid)
            }
        } else {
            node.renderDirty = true
            markEnclosingRowDirty(id)
        }
    }
}

internal data class MotionBinding(
    val generation: Int, val spec: String, val kind: Int, val target: Int,
    val path: List<Pair<Int, Int>>, val clip: Int,
) {
    // A new touch supersedes an outstanding release without changing the registration.
    var contactSequence = 0L
}

internal inline fun SceneNode.observeTransform(observe: (Int, Float, Float) -> Boolean): Boolean {
    val translated = gestureStyleMask and 1 != 0 && observe(0, gestureAuthoredTx, gestureAuthoredTy)
    val scaled = gestureStyleMask and 2 != 0 && observe(1, gestureAuthoredScale, 0f)
    val rotated = gestureStyleMask and 4 != 0 && observe(2, gestureAuthoredRot, 0f)
    return translated || scaled || rotated
}

internal inline fun SceneState.photoSettlement(
    id: Int,
    registrations: Map<Int, MotionBinding>,
    crossinline sync: (SceneNode) -> Unit,
): (() -> Unit)? {
    val binding = registrations[id] ?: return null
    val mask = nodes[id]?.gestureStyleMask ?: return null
    if (binding.kind != 0 || mask and 7 == 0) return null
    val contact = binding.contactSequence
    return {
        val node = nodes[id]
        if (registrations[id] === binding && binding.contactSequence == contact && node?.generation == binding.generation) {
            sync(node)
        }
    }
}

internal fun SceneState.motionBinding(handle: SceneNode, root: Int): MotionBinding? {
    val spec = handle.gestureSpec
    val m = handle.motion
    val kind = m?.kind ?: 0
    if (kind == 0) return MotionBinding(handle.generation, spec, 0, handle.id, emptyList(), 0)
    if (handle.inert || handle.isDisabled || handle.isCovered) return null
    val path = ArrayList<Pair<Int, Int>>()
    var node = handle
    repeat(m!!.depth) {
        if (node.id == root || node.isDialogRoot) return null
        node = nodes[node.parentId] ?: return null
        if (node.inert || node.isCovered || node.id == handle.id) return null
        path.add(node.id to node.generation)
    }
    val target = node.id
    var clip = 0
    if (kind == PHOTO_HANDLE) {
        if (node.id == root || node.isDialogRoot) return null
        node = nodes[node.parentId] ?: return null
        clip = node.id
        path.add(node.id to node.generation)
    }
    // A dialog has its own canvas, even though it shares the scene.
    repeat(MAX_SCENE_DEPTH) {
        if (node.id == root || (root == 0 && node.parentId == 0 && !node.isDialogRoot)) {
            return MotionBinding(handle.generation, spec, kind, target, path, clip)
        }
        if (node.isDialogRoot || node.isCovered) return null
        node = nodes[node.parentId] ?: return null
    }
    return null
}

internal data class PhotoSize(val cw: Float, val ch: Float, val width: Float, val height: Float) {
    fun payload() = "$cw,$ch,$width,$height"
}

internal fun SceneState.geometry(binding: MotionBinding): PhotoSize? {
    val clip = nodes[binding.clip] ?: return null
    val photo = nodes[binding.target] ?: return null
    return PhotoSize(clip.width, clip.height, photo.width, photo.height)
}

internal fun SceneState.readGestureStyles(buf: ByteBuffer) {
    check(buf.remaining() >= 4) { "truncated gesture style count" }
    val styleCount = buf.int
    check(styleCount >= 0 && styleCount <= buf.remaining() / 29) {
        "invalid gesture style count $styleCount (remaining=${buf.remaining()})"
    }
    for (i in 0 until styleCount) {
        val gid = buf.int
        val smask = buf.get().toInt() and 0xFF
        val tx = buf.float
        val ty = buf.float
        val sc = buf.float
        val rot = buf.float
        val op = buf.float
        val h = buf.float
        val node = nodes[gid]
        if (node != null) {
            node.gestureStyleMask = smask
            node.gestureAuthoredTx = tx
            node.gestureAuthoredTy = ty
            node.gestureAuthoredScale = sc
            node.gestureAuthoredRot = rot
            node.gestureAuthoredOpacity = op
            node.gestureAuthoredHeight = h
            gesturesChanged = true
        }
    }
}

internal fun SceneNode.canCull(scene: SceneState, sample: GestureController.TransformState?) =
    (sample == null || (sample.scale <= 1f && sample.rotateDeg == 0f)) &&
        (scene.gestureAncestors.isEmpty() || id !in scene.gestureAncestors) &&
        !scene.isOverflowAncestor(id)
