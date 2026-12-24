package exact.android

import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import java.nio.ByteBuffer

const val VECTOR_TAIL_MAGIC = 0x45585643
const val ENTRIES_TAIL_MAGIC = 0x454E5452

class ReorderSlotMeta(
    val rowNode: Int,
    val logicalIndex: Int,
    val key: String,
)

class ReorderListMeta(
    val node: Int,
    val listId: String,
    val group: String,
    val totalCount: Int,
    val slots: ArrayList<ReorderSlotMeta> = ArrayList(16),
)

class ReorderHandleMeta(
    val handleNode: Int,
    val rowNode: Int,
    val listNode: Int,
    val disabled: Boolean,
)

data class SceneEntry(
    val visit: Long,
    val nodeId: Int,
    val outlet: Int,
    val colX: Float,
    val colW: Float,
    val order: Int,
    val modalGroup: Int,
    val column: Int,
    val presentation: Int,
    val selected: Boolean,
    val backGuarded: Boolean,
    val isPlaceholder: Boolean,
    val isBackTop: Boolean = false,
    val isBackIncoming: Boolean = false,
)

const val FIT_FILL = 0
const val FIT_CONTAIN = 1
const val FIT_COVER = 2
const val FIT_NONE = 3
const val FIT_SCALE_DOWN = 4

internal fun SceneNode.readTextStyle(buf: ByteBuffer) {
    textColor = buf.int
    fontSize = buf.float
    fontWeight = buf.short.toInt() and 0xFFFF
    lineHeight = buf.float
    val alignment = buf.get().toInt()
    textAlign = alignment and 0x7F
    textFlags = buf.get().toInt() and 0xFF
    opacity = buf.float
    objectFit = buf.get().toInt() and 0xFF
    fontFamily = buf.short.toInt() and 0xFFFF
    maxLines = when {
        singleLine -> 1
        ellipsize -> buf.int.also { require(it > 1) }
        else -> 0
    }
    letterSpacing = if (alignment and 0x80 != 0) buf.float else 0f
}

internal fun accessibilityClassNameOf(node: SceneNode): String = when (node.role) {
    ROLE_BUTTON, ROLE_MENUITEM -> "android.widget.Button"
    ROLE_TEXTBOX, ROLE_SEARCHBOX -> "android.widget.EditText"
    ROLE_CHECKBOX, ROLE_MENUITEM_CHECKBOX -> "android.widget.CheckBox"
    ROLE_SWITCH -> "android.widget.Switch"
    ROLE_RADIO, ROLE_MENUITEM_RADIO -> "android.widget.RadioButton"
    ROLE_SLIDER -> "android.widget.SeekBar"
    ROLE_PROGRESSBAR -> "android.widget.ProgressBar"
    ROLE_COMBOBOX, ROLE_SPINBUTTON -> "android.widget.Spinner"
    ROLE_TAB -> "android.widget.TabWidget"
    ROLE_LIST, ROLE_LISTBOX, ROLE_MENU -> "android.widget.ListView"
    ROLE_IMAGE -> "android.widget.ImageView"
    ROLE_HEADING, ROLE_LINK, ROLE_TEXT -> "android.widget.TextView"
    else -> when {
        node.isEditable -> "android.widget.EditText"
        node.isPressable -> "android.widget.Button"
        node.isScrollable && node.maxScrollX > 0.5f && node.maxScrollY <= 0.5f ->
            "android.widget.HorizontalScrollView"
        node.isScrollable -> "android.widget.ScrollView"
        node.kind == KIND_TEXT -> "android.widget.TextView"
        node.kind == KIND_IMAGE -> "android.widget.ImageView"
        else -> "android.view.ViewGroup"
    }
}

internal fun isCheckableAccessibilityRole(role: Int): Boolean = when (role) {
    ROLE_CHECKBOX,
    ROLE_SWITCH,
    ROLE_RADIO,
    ROLE_MENUITEM_CHECKBOX,
    ROLE_MENUITEM_RADIO,
    -> true
    else -> false
}

internal fun applyAccessibilityNodeRoleAndRange(info: AccessibilityNodeInfo, node: SceneNode) {
    info.className = accessibilityClassNameOf(node)
    info.isHeading = node.role == ROLE_HEADING
    info.isSelected = node.isAxSelected || node.isAxPressed
    val checkable = isCheckableAccessibilityRole(node.role) || node.isAxChecked
    info.isCheckable = checkable
    if (checkable) {
        @Suppress("DEPRECATION")
        info.isChecked = node.isAxChecked
    }
    info.liveRegion = CanvasAccessibility.liveRegionModeOf(node)
    info.isContentInvalid = node.isAxInvalid
    if (Build.VERSION.SDK_INT >= 36) {
        info.expandedState = CanvasAccessibility.expandedStateOf(node)
    }
    if (node.isAxValued) {
        val pct = CanvasAccessibility.rangePercentOf(node)
        info.rangeInfo = if (Build.VERSION.SDK_INT >= 30) {
            AccessibilityNodeInfo.RangeInfo(
                AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_PERCENT,
                0f,
                100f,
                pct,
            )
        } else {
            @Suppress("DEPRECATION")
            AccessibilityNodeInfo.RangeInfo.obtain(
                AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_PERCENT,
                0f,
                100f,
                pct,
            )
        }
    } else if (node.role == ROLE_PROGRESSBAR && Build.VERSION.SDK_INT >= 36) {
        info.rangeInfo = AccessibilityNodeInfo.RangeInfo.INDETERMINATE
    }
}

internal data class FieldHints(
    val traits: Int,
    val placeholderColor: Int,
    val top: Float = 0f,
    val right: Float = 0f,
    val bottom: Float = 0f,
    val left: Float = 0f,
    val scrollMarginTop: Float = 0f,
    val scrollMarginBottom: Float = 0f,
) : FieldLengthHints()

internal fun ByteBuffer.readFieldHints(tag: Int): FieldHints {
    if (tag == 7) {
        val traits = int
        val imagePadding = float
        return FieldHints(traits, 0, float, float, float, float, scrollMarginTop = imagePadding)
    }
    val packed = int
    val color = int
    val caretBit = 1 shl 20
    val caret = if (CARET_COLOR && packed and caretBit != 0) int else null
    val traits = if (caret == null) packed else packed and caretBit.inv()
    val above = if (tag >= 5) float else 0f
    val below = if (tag >= 5) float else 0f
    val hints = if (tag == 3 || tag == 6) {
        FieldHints(traits, color, float, float, float, float, above, below)
    } else {
        FieldHints(traits, color, scrollMarginTop = above, scrollMarginBottom = below)
    }
    if (CARET_COLOR) hints.caretColor = caret
    return hints
}

internal fun SceneState.beginFieldMounts(whole: Boolean): Map<Int, Int>? {
    autofocusRequests = null
    // A theme refresh replaces the scene objects without remounting the editors.
    if (!whole || editableIds.isEmpty()) return null
    return editableIds.associateWith { nodes.getValue(it).generation }
}

internal fun SceneState.takeAutofocus(live: Set<Int>): Int? {
    val requests = autofocusRequests ?: return null
    autofocusRequests = null
    return requests.firstOrNull { id ->
        val node = nodes.getValue(id)
        id in live && !node.isDisabled && !node.isReadonlyField && !isEffectivelyAxHidden(id)
    }
}

internal class SavedScroll(
    val gen: Int,
    val x: Float,
    val y: Float,
)

// Only nodes with an authored position need a record. The requested value
// stays independent of the clamped offset and any subsequent user swipe.
internal class ScrollRequest(
    val generation: Int,
    val left: Float?,
    val top: Float?,
    val stamp: Long,
    val across: Boolean,
    previous: ScrollRequest?,
) {
    val writeX = left != null && left != previous?.left
    var writeY = top != null && top != previous?.top
    var reportDue: Boolean = previous != null && previous.across == across && previous.reportDue
}

internal fun SceneState.wroteScroll(id: Int, across: Boolean): Boolean {
    val request = scrollRequests?.get(id) ?: return false
    return request.stamp == applyStamp && (if (across) request.writeX else request.writeY)
}

// A pending owner still needs a report if the new value clamps to the
// same offset. Resample at delivery, just as for owners already queued.
internal fun SceneState.replaceDeferredScroll(id: Int, generation: Int, across: Boolean): Boolean {
    if (!wroteScroll(id, across)) return false
    scrollRequests?.get(id)?.takeIf { it.generation == generation && it.across == across }?.reportDue = true
    return true
}

// A glide owns both axes. Preserve the final report if the app wrote only the other one.
internal inline fun SceneState.interruptScroll(id: Int, across: Boolean, glide: Boolean, stop: (Boolean) -> Unit) {
    if (wroteScroll(id, across) || (glide && wroteScroll(id, !across))) {
        val written = wroteScroll(id, nodes[id]?.reportsScrollX == true)
        if (written) scrollRequests?.get(id)?.reportDue = true
        stop(glide && !written)
    }
}

internal fun SceneState.readScrollRequest(node: SceneNode, geometry: Int, buf: ByteBuffer): ScrollRequest? {
    if (geometry and 12 == 0) {
        scrollRequests?.remove(node.id)
        return null
    }
    val left = if (geometry and 4 != 0) buf.float else null
    val top = if (geometry and 8 != 0) buf.float else null
    check(node.isScrollable && left?.isFinite() != false && top?.isFinite() != false)
    val requests = scrollRequests ?: HashMap<Int, ScrollRequest>().also { scrollRequests = it }
    val previous = requests[node.id]?.takeIf { it.generation == node.generation }
    return ScrollRequest(node.generation, left, top, applyStamp, node.reportsScrollX, previous).also {
        if (SCROLL_SNAP) cancelSnapSettle(node, it.writeX, it.writeY)
        requests[node.id] = it
    }
}

internal fun SceneNode.applyScrollBounds(saved: SavedScroll?, request: ScrollRequest?, deferY: Boolean): Boolean {
    if (saved != null && saved.gen == generation) {
        scrollX = saved.x
        scrollY = saved.y
    }
    val beforeX = scrollX
    val beforeY = scrollY
    if (request?.writeX == true) scrollX = checkNotNull(request.left)
    if (request?.writeY == true) scrollY = checkNotNull(request.top)
    scrollX = scrollX.coerceIn(0f, maxScrollX)
    if (!deferY || request?.writeY == true) scrollY = scrollY.coerceIn(0f, maxScrollY)
    if (request != null) {
        if (reportsScrollX && request.writeX && scrollX != beforeX) request.reportDue = true
        if (!reportsScrollX && request.writeY && scrollY != beforeY) request.reportDue = true
    }
    return scrollX != beforeX || scrollY != beforeY
}

// A document change can reuse both the numeric ID and the generation.
internal class ScrollOwner(node: SceneNode, val throughFade: Boolean = false, val settled: Boolean = false) {
    val id = node.id
    val generation = node.generation
    val across = node.reportsScrollX
    private val token = node.inputIdentity()

    fun matches(node: SceneNode) = node.id == id && node.generation == generation &&
        node.inputToken === token && node.reportsScrollX == across
}

// A distant write can leave all mounted rows outside the viewport. Queue
// the owner so a reveal in this publication can still change its offset.
internal fun SceneState.queueScrollWrites(
    pending: LinkedHashMap<Int, ScrollOwner>?, root: Int,
): LinkedHashMap<Int, ScrollOwner>? {
    var reports = pending
    for ((id, request) in scrollRequests ?: return reports) {
        if (!request.reportDue) continue
        val node = nodes[id] ?: continue
        if (node.generation != request.generation || !canReplayScroll(node, root)) continue
        request.reportDue = false
        // Placement reports authored vertical writes when it commits the mount.
        if (LIST_PLACEMENT && !node.reportsScrollX && placements.owns(node)) continue
        if (reports == null) reports = LinkedHashMap()
        reports[id] = ScrollOwner(node, settled = true)
    }
    return reports
}

// Only the canvas that presents the entire chain can settle a scroll.
internal inline fun SceneState.walkScrollChain(
    start: SceneNode, root: Int, captured: Boolean = false, visit: (SceneNode) -> Unit,
): Boolean {
    var node = start
    var depth = 0
    // The captured target already carries effective inertness up to its modal boundary.
    var aboveModal = false
    while (true) {
        if (node.isCovered || ++depth > nodes.size || (node === start && node.inert)) return false
        if (!captured && (node.opacity <= 0f || (node.inert && !aboveModal))) return false
        if (node.isDialogRoot && node.id != root) return false
        visit(node)
        if (root != 0 && node.id == root) return true
        if (!captured && !aboveModal && entryByNode.isNotEmpty()) {
            val entry = entryByNode[node.id]
            aboveModal = entry != null && (entry.modalGroup != 0 || entry.presentation == PRESENTATION_SHEET)
        }
        if (node.parentId == 0) return root == 0 && node.id in roots
        node = nodes[node.parentId] ?: return false
    }
}

// An immediate send for another owner leaves the quiet drag deferred until it settles.
internal fun MutableMap<Int, ScrollOwner>.nextDeferred(
    current: ScrollOwner?, incoming: ScrollOwner, defer: Boolean,
): ScrollOwner? {
    remove(incoming.id)
    if (!defer) return current?.takeUnless { it.id == incoming.id }
    if (current != null && current.id != incoming.id) put(current.id, current)
    return incoming
}

// A captured drag may finish through a fade. Its fling requires a visible owner.
internal fun SceneState.canReplayScroll(node: SceneNode, root: Int, captured: Boolean = false): Boolean =
    node.isScrollable && node.width > 0f && node.height > 0f && walkScrollChain(node, root, captured) {}

internal fun SceneState.takePendingScroll(pending: MutableMap<Int, ScrollOwner>, root: Int, captured: Int = 0): SceneNode? {
    val entries = pending.entries.iterator()
    while (entries.hasNext()) {
        val (id, report) = entries.next()
        entries.remove()
        val node = nodes[id] ?: continue
        if (report.matches(node) &&
            !isUnboundedQuiet(node.quietLo, node.quietHi) &&
            canReplayScroll(node, root, report.throughFade || id == captured)
        ) return node
    }
    return null
}

// Whole snapshots rebuild the node pool. Preserve the identities used by active input.
internal class ObservedMount(node: SceneNode) {
    val generation = node.generation
    val mountedAt = node.mountedAt
    val token = node.inputToken
}

internal fun SceneState.survivingMounts(removed: IntArray, renewed: IntArray): Map<Int, ObservedMount>? {
    var observed: HashMap<Int, ObservedMount>? = null
    for (node in nodes.values) {
        if (node.inputToken == null) continue
        val saved = observed ?: HashMap<Int, ObservedMount>().also { observed = it }
        saved[node.id] = ObservedMount(node)
    }
    for (id in removed) observed?.remove(id)
    for (id in renewed) observed?.remove(id)
    return observed
}

internal fun SceneState.markAncestors(id: Int, into: MutableSet<Int> = gestureAncestors) {
    var parent = nodes[id]?.parentId ?: 0
    repeat(MAX_SCENE_DEPTH) {
        if (parent == 0 || !into.add(parent)) return
        parent = nodes[parent]?.parentId ?: 0
    }
}

internal fun SceneState.rebuildGestureAncestors() {
    gestureAncestors.clear()
    for (gid in gestureNodeIds) markAncestors(gid)
    transforms.forEachNodeId { markAncestors(it) }
    layoutMotion.forEachNode { markAncestors(it) }
    for (id in motionIds) {
        val m = nodes[id]?.motion ?: continue
        if (m.hasTransform || m.kind != 0) markAncestors(id)
    }
    for (list in reorderLists) {
        markAncestors(list.node)
        for (slot in list.slots) markAncestors(slot.rowNode)
    }
    for (h in reorderHandles) markAncestors(h.handleNode)
}
