package exact.android

import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import java.nio.ByteBuffer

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

internal const val CHROME_TAIL_MAGIC: Int = 0x4D524843
internal const val CHROME_ITEM_DISABLED: Int = 1 shl 0
internal const val CHROME_ITEM_PROMINENT: Int = 1 shl 1
internal const val CHROME_ITEM_IS_BACK: Int = 1 shl 2
internal const val CHROME_ITEM_HAS_TINT: Int = 1 shl 3
internal const val CHROME_ITEM_HAS_POPUP: Int = 1 shl 4
internal const val CHROME_BAR_LARGE: Int = 1 shl 0
internal const val CHROME_BAR_PUSHED: Int = 1 shl 1

data class ChromeItemState(
    val nodeId: Int,
    val generation: Int,
    val groupId: Int,
    val flags: Int,
    val tintArgb: Int,
    val title: String,
    val iconVec: String,
    val label: String,
    val testId: String,
) {
    val disabled: Boolean get() = (flags and CHROME_ITEM_DISABLED) != 0
    val prominent: Boolean get() = (flags and CHROME_ITEM_PROMINENT) != 0
    val isBack: Boolean get() = (flags and CHROME_ITEM_IS_BACK) != 0
    val hasTint: Boolean get() = (flags and CHROME_ITEM_HAS_TINT) != 0
    val hasPopup: Boolean get() = (flags and CHROME_ITEM_HAS_POPUP) != 0
}

data class ChromeBarState(
    val routeNodeId: Int,
    val headerNodeId: Int,
    val scrollNodeId: Int,
    val backNodeId: Int,
    val backGeneration: Int,
    val barMode: Int,
    val flags: Int,
    val titleWeight: Int,
    val title: String,
    val titleTestId: String,
    val subtitle: String,
    val subtitleTestId: String,
    val leading: List<ChromeItemState>,
    val trailing: List<ChromeItemState>,
) {
    val isLarge: Boolean get() = (flags and CHROME_BAR_LARGE) != 0
    val isPushed: Boolean get() = (flags and CHROME_BAR_PUSHED) != 0
    val titleAlign: Int get() = (flags ushr 2) and 3
}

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
    ROLE_BUTTON, ROLE_LINK, ROLE_MENUITEM -> "android.widget.Button"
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
    ROLE_HEADING, ROLE_TEXT -> "android.widget.TextView"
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
)

internal fun ByteBuffer.readFieldHints(tag: Int): FieldHints {
    if (tag == 7) {
        val traits = int
        val imagePadding = float
        return FieldHints(traits, 0, float, float, float, float, scrollMarginTop = imagePadding)
    }
    val traits = int
    val color = int
    val above = if (tag >= 5) float else 0f
    val below = if (tag >= 5) float else 0f
    return if (tag == 3 || tag == 6) {
        FieldHints(traits, color, float, float, float, float, above, below)
    } else {
        FieldHints(traits, color, scrollMarginTop = above, scrollMarginBottom = below)
    }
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
    return ScrollRequest(node.generation, left, top, applyStamp, node.reportsScrollX, previous).also { requests[node.id] = it }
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

// A distant write can leave all mounted rows outside the viewport. Queue
// the owner so a reveal in this publication can still change its offset.
internal fun SceneState.queueScrollWrites(
    pending: LinkedHashMap<Int, Pair<Int, Boolean>>?, root: Int,
): LinkedHashMap<Int, Pair<Int, Boolean>>? {
    var reports = pending
    for ((id, request) in scrollRequests ?: return reports) {
        if (!request.reportDue) continue
        val node = nodes[id] ?: continue
        if (!canReplayScroll(node, root)) continue
        request.reportDue = false
        // Placement reports authored vertical writes when it commits the mount.
        if (LIST_PLACEMENT && !node.reportsScrollX && placements.owns(node)) continue
        if (reports == null) reports = LinkedHashMap()
        reports[id] = request.generation to node.reportsScrollX
    }
    return reports
}

// Only the canvas that presents the entire chain can settle a scroll.
internal inline fun SceneState.walkScrollChain(start: SceneNode, root: Int, visit: (SceneNode) -> Unit): Boolean {
    var node = start
    var depth = 0
    while (true) {
        if (node.isCovered || node.inert || node.opacity <= 0f || ++depth > nodes.size) return false
        if (node.isDialogRoot && node.id != root) return false
        visit(node)
        if (root != 0 && node.id == root) return true
        if (node.parentId == 0) return root == 0 && node.id in roots
        node = nodes[node.parentId] ?: return false
    }
}

// An immediate send for another owner leaves the quiet drag deferred until it settles.
internal fun MutableMap<Int, Pair<Int, Boolean>>.nextDeferred(
    current: Int, generation: Int, across: Boolean, incoming: Int, defer: Boolean,
): Int {
    remove(incoming)
    if (!defer) return if (current == incoming) 0 else current
    if (current != incoming && current != 0) put(current, generation to across)
    return incoming
}

internal fun SceneState.canReplayScroll(node: SceneNode, root: Int): Boolean =
    node.isScrollable && node.width > 0f && node.height > 0f && walkScrollChain(node, root) {}

internal fun SceneState.takePendingScroll(pending: MutableMap<Int, Pair<Int, Boolean>>, root: Int): SceneNode? {
    val entries = pending.entries.iterator()
    while (entries.hasNext()) {
        val (id, report) = entries.next()
        entries.remove()
        val node = nodes[id] ?: continue
        val (generation, across) = report
        if (node.generation == generation && node.reportsScrollX == across &&
            !ExactCanvasView.isUnboundedQuiet(node.quietLo, node.quietHi) &&
            canReplayScroll(node, root)
        ) return node
    }
    return null
}

data class SelectOption(val title: String, val value: String, val enabled: Boolean)

data class SelectControlState(val selectedIndex: Int, val options: List<SelectOption>)

internal fun SceneState.readSelectControl(buf: ByteBuffer): SelectControlState {
    val selIdx = buf.int
    val optCount = buf.short.toInt() and 0xFFFF
    val opts = ArrayList<SelectOption>(optCount)
    repeat(optCount) {
        val title = readUtf8(buf)
        val value = readUtf8(buf)
        val enabled = buf.get().toInt() != 0
        opts.add(SelectOption(title, value, enabled))
    }
    return SelectControlState(selIdx, opts)
}

fun SceneState.selectDisplayTitle(node: SceneNode): String {
    val state = selectControls[node.id]
    if (state != null) {
        val opt = state.options.getOrNull(state.selectedIndex)
        if (opt != null && opt.title.isNotEmpty()) return opt.title
        if (opt != null && opt.value.isNotEmpty()) return opt.value
    }
    return node.text
}

/** True when any active route entry is a modal or sheet that may escape an inert ancestor. */
fun SceneState.hasActiveModalEntry(): Boolean {
    for (i in 0 until entries.size) {
        val e = entries[i]
        if (e.modalGroup != 0 || e.presentation == PRESENTATION_SHEET) return true
    }
    return false
}

/**
 * Resolve the unique engine-authoritative poppable stack-top visit (`isBackTop`, from
 * `CoreEngine::back_top_visit`, `P12`), excluding depth-1 roots/rooted modals, inactive tabs,
 * `empty=` split placeholders, and `FLAG_DIALOG_ROOT` nodes. Returns `-1L` when none exists.
 */
fun SceneState.backTopVisit(): Long {
    var top: SceneEntry? = null
    for (i in 0 until entries.size) {
        val e = entries[i]
        if (!e.isBackTop) continue
        if (top != null) return -1L
        top = e
    }
    val entry = top ?: return -1L
    if (!entry.selected || entry.isPlaceholder) return -1L
    if (entry.nodeId != 0 && nodes[entry.nodeId]?.isDialogRoot == true) return -1L
    return entry.visit
}

/** Engine-authoritative API 33+ Predictive Back registration predicate (`LLP 1212.003` D3). */
fun SceneState.predictiveBackEnabled(): Boolean = backTopVisit() >= 0L

/** Active top-bar chrome for the topmost visible selected route, or null when none applies. */
fun SceneState.activeChromeBar(): ChromeBarState? {
    if (chromeBars.isEmpty()) return null
    if (entries.isEmpty()) return chromeBars.last()
    var bestEntry: SceneEntry? = null
    var bestIsModal = false
    for (i in 0 until entries.size) {
        val e = entries[i]
        if (!e.selected || e.isPlaceholder || e.nodeId == 0) continue
        val isModal = e.modalGroup != 0 || e.presentation == PRESENTATION_SHEET
        if (bestEntry == null ||
            (isModal && !bestIsModal) ||
            (isModal == bestIsModal && (e.modalGroup > bestEntry.modalGroup ||
                (e.modalGroup == bestEntry.modalGroup && e.order >= bestEntry.order)))
        ) {
            bestEntry = e
            bestIsModal = isModal
        }
    }
    val topRouteId = bestEntry?.nodeId ?: return chromeBars.last()
    for (i in chromeBars.lastIndex downTo 0) {
        if (chromeBars[i].routeNodeId == topRouteId) return chromeBars[i]
    }
    return null
}

internal fun SceneState.consumeChromeTail(buf: ByteBuffer) {
    if (buf.remaining() < 4) return
    val pos = buf.position()
    if (buf.int == CHROME_TAIL_MAGIC) {
        readChromeTail(buf)
    } else {
        buf.position(pos)
    }
}

private fun SceneState.readChromeTail(buf: ByteBuffer) {
    check(buf.remaining() >= 4) { "truncated CHRM count" }
    val count = buf.int
    check(count >= 0 && count <= 64) { "invalid CHRM count $count" }
    chromeBars.clear()
    for (i in 0 until count) {
        val routeNodeId = buf.int
        val headerNodeId = buf.int
        val scrollNodeId = buf.int
        val backNodeId = buf.int
        val backGeneration = buf.int
        val barMode = buf.get().toInt() and 0xFF
        val flags = buf.get().toInt() and 0xFF
        val titleWeight = buf.short.toInt() and 0xFFFF
        val title = readUtf8(buf)
        val titleTestId = readUtf8(buf)
        val subtitle = readUtf8(buf)
        val subtitleTestId = readUtf8(buf)
        val leadingCount = buf.short.toInt() and 0xFFFF
        val leading = ArrayList<ChromeItemState>(leadingCount)
        for (j in 0 until leadingCount) leading.add(readChromeItem(buf))
        val trailingCount = buf.short.toInt() and 0xFFFF
        val trailing = ArrayList<ChromeItemState>(trailingCount)
        for (j in 0 until trailingCount) trailing.add(readChromeItem(buf))
        chromeBars.add(
            ChromeBarState(
                routeNodeId = routeNodeId,
                headerNodeId = headerNodeId,
                scrollNodeId = scrollNodeId,
                backNodeId = backNodeId,
                backGeneration = backGeneration,
                barMode = barMode,
                flags = flags,
                titleWeight = titleWeight,
                title = title,
                titleTestId = titleTestId,
                subtitle = subtitle,
                subtitleTestId = subtitleTestId,
                leading = leading,
                trailing = trailing,
            ),
        )
    }
    chromeVersion++
}

private fun SceneState.readChromeItem(buf: ByteBuffer): ChromeItemState {
    val nodeId = buf.int
    val generation = buf.int
    val groupId = buf.int
    val flags = buf.get().toInt() and 0xFF
    val tintArgb = buf.int
    val title = readUtf8(buf)
    val iconVec = readUtf8(buf)
    val label = readUtf8(buf)
    val testId = readUtf8(buf)
    return ChromeItemState(
        nodeId = nodeId,
        generation = generation,
        groupId = groupId,
        flags = flags,
        tintArgb = tintArgb,
        title = title,
        iconVec = iconVec,
        label = label,
        testId = testId,
    )
}

/** The visit identifier of the nearest enclosing `SceneEntry` for `nodeId`, or `0L` if unrouted. */
fun SceneState.enclosingEntryVisit(nodeId: Int): Long {
    var cur = nodeId
    var depth = 0
    val maxSteps = nodes.size
    while (cur != 0) {
        entryByNode[cur]?.let { return it.visit }
        val pid = nodes[cur]?.parentId ?: 0
        if (pid == 0 || pid == cur || depth >= maxSteps) break
        cur = pid
        depth++
    }
    return 0L
}

fun SceneState.hasEntryVisit(visit: Long): Boolean {
    if (visit == 0L) return false
    for (i in 0 until entries.size) {
        if (entries[i].visit == visit) return true
    }
    return false
}

fun SceneState.isHiddenByCoverOrInert(nodeId: Int, rootOverride: Int = 0): Boolean {
    var cur = nodeId
    var depth = 0
    val maxSteps = nodes.size
    while (cur != 0) {
        val n = nodes[cur] ?: return false
        // Effective authored inertness (stopping at modal boundaries) is projected onto every
        // node by Rust (`node.inert`), while `FLAG_COVERED` is set on the covered route root.
        if (n.isCovered || (depth == 0 && n.inert)) return true
        if (rootOverride != 0 && cur == rootOverride) break
        val pid = n.parentId
        if (pid == 0) return false
        if (pid == cur || depth >= maxSteps) return true
        cur = pid
        depth++
    }
    return false
}
