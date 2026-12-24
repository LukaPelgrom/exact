package exact.android

import java.nio.ByteBuffer

internal const val POSN_MAGIC = 0x4E534F50

/** A position frame that was refused before it changed anything. */
internal class PositionsRefused(cause: Throwable) : IllegalStateException(cause.message, cause)

/** Applies a position-only (`POSN`) frame without allocating per node. */
internal fun SceneState.applyPositionsDelta(
    buf: ByteBuffer,
    incomingRevision: Long,
    incomingGeneration: Int,
) {
    val start = try {
        validatePositions(buf, incomingRevision, incomingGeneration)
    } catch (e: Throwable) {
        throw PositionsRefused(e)
    }
    val count = (buf.limit() - start) / 12
    buf.position(buf.limit())

    beginPositionsDelta(incomingRevision, incomingGeneration, trackAccessibilityChanges)
    ensureNodeChunks()
    val trackNv = EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews
    if (TRACK_OVERFLOW) sceneOverflowBeginDelta(this)

    var lastParentId = 0
    var movedAny = false
    var off = start
    for (i in 0 until count) {
        val id = buf.getInt(off)
        val x = buf.getFloat(off + 4)
        val y = buf.getFloat(off + 8)
        off += 12
        val node = nodeById(id)!!
        val oldX = node.x
        val oldY = node.y
        if (oldX != x || oldY != y) {
            node.x = x
            node.y = y
            movedAny = true
            layoutMotion.positionMoved(node, oldX, oldY)
            if (TRACK_OVERFLOW) sceneOverflowRefreshNode(this, node)
            val pid = node.parentId
            if (pid != 0 && pid != lastParentId) {
                lastParentId = pid
                val parent = nodeById(pid)
                if (parent != null && !parent.isScrollable) {
                    markEnclosingRowDirty(pid)
                }
            }
        }
    }
    if (trackNv && movedAny) nativeViewLayoutSeq++
    if (layoutMotion.commit(false)) rebuildGestureAncestors()
}

/** Checks every record before one is applied, and returns where they start. */
private fun SceneState.validatePositions(
    buf: ByteBuffer,
    incomingRevision: Long,
    incomingGeneration: Int,
): Int {
    check(incomingGeneration == generation && incomingRevision >= revision) {
        "stale POSN frame $incomingGeneration/$incomingRevision, current $generation/$revision"
    }
    check(buf.remaining() >= 8) { "truncated POSN delta header" }
    check(buf.int == POSN_MAGIC) { "invalid POSN delta magic" }
    val count = buf.int
    check(count >= 0 && count <= buf.remaining() / 12) {
        "invalid POSN count $count (remaining=${buf.remaining()})"
    }
    val start = buf.position()
    val end = start + count * 12
    check(end == buf.limit()) { "trailing ${buf.limit() - end} unconsumed POSN bytes" }
    // Each frame has its own stamp, so a refused frame leaves nothing to undo.
    val stamp = nextPosnValidationStamp()
    var scan = start
    while (scan < end) {
        val id = buf.getInt(scan)
        val x = buf.getFloat(scan + 4)
        val y = buf.getFloat(scan + 8)
        val node = nodeById(id)
        check(node != null && x.isFinite() && y.isFinite()) {
            "invalid POSN entry for node $id ($x, $y)"
        }
        check(node.posnSeenStamp != stamp) { "duplicate node record $id in POSN delta" }
        node.posnSeenStamp = stamp
        scan += 12
    }
    return start
}

internal fun SceneState.readGestureAndReorderTails(
    buf: ByteBuffer,
    nodeCount: Int,
    removedCount: Int,
    trackAx: Boolean,
    parentsChanged: Boolean,
) {
    readMotion(buf)
    if (motionIds.isNotEmpty() && (nodeCount > 0 || removedCount > 0)) gesturesChanged = true
    check(buf.remaining() >= 4) { "truncated gesture count" }
    val gestureCount = buf.int
    check(gestureCount >= 0 && gestureCount <= buf.remaining() / 8) {
        "invalid gesture count $gestureCount (remaining=${buf.remaining()})"
    }
    for (i in 0 until gestureCount) {
        val gid = buf.int
        val spec = readUtf8(buf)
        val node = nodeById(gid) ?: continue
        val changed = if (spec.isEmpty()) gestureNodeIds.remove(gid) else gestureNodeIds.add(gid)
        if (changed || node.gestureSpec != spec) {
            node.gestureSpec = spec
            gesturesChanged = true
        }
    }
    check(buf.remaining() >= 4) { "truncated removed gesture count" }
    val removedGestureCount = buf.int
    check(removedGestureCount >= 0 && removedGestureCount <= buf.remaining() / 4) {
        "invalid removed gesture count $removedGestureCount (remaining=${buf.remaining()})"
    }
    for (i in 0 until removedGestureCount) {
        val gid = buf.int
        nodeById(gid)?.gestureSpec = ""
        if (gestureNodeIds.remove(gid)) gesturesChanged = true
    }
    readGestureStyles(buf)
    check(buf.remaining() >= 4) { "truncated reorder count" }
    val hadReorder = reorderLists.isNotEmpty() || reorderHandles.isNotEmpty()
    val prevHandleIds: IntArray? = if (trackAx && !axTopologyChanged && reorderHandles.isNotEmpty()) {
        IntArray(reorderHandles.size) { reorderHandles[it].handleNode }
    } else {
        null
    }
    for (h in reorderHandles) {
        nodeById(h.handleNode)?.let {
            it.isReorderHandle = false
            it.reorderHandleDisabled = false
            it.reorderRowNode = 0
            it.reorderListNode = 0
        }
    }
    reorderLists.clear()
    reorderHandles.clear()
    val reorderCount = buf.int
    check(reorderCount >= 0 && reorderCount <= buf.remaining() / 26) {
        "invalid reorder count $reorderCount (remaining=${buf.remaining()})"
    }
    if (reorderCount > 0) {
        val listsByNode = HashMap<Int, ReorderListMeta>(4)
        val pendingSlots = ArrayList<Pair<Int, ReorderSlotMeta>>(32)
        for (i in 0 until reorderCount) {
            val nodeId = buf.int
            val role = buf.get().toInt() and 0xFF
            val flags = buf.get().toInt() and 0xFF
            val parentList = buf.int
            val rowNode = buf.int
            val index = buf.int
            val idLen = buf.int
            when (role) {
                0 -> {
                    val rawLen = buf.int
                    check(rawLen >= 0 && rawLen <= buf.remaining()) {
                        "invalid reorder UTF-8 length $rawLen (remaining=${buf.remaining()})"
                    }
                    check(idLen in 0..rawLen) {
                        "invalid reorder idLen $idLen for payload length $rawLen"
                    }
                    val start = buf.position()
                    buf.position(start + rawLen)
                    val base = buf.arrayOffset() + start
                    val lid = decodeStrictUtf8(buf.array(), base, idLen)
                    val grp = decodeStrictUtf8(buf.array(), base + idLen, rawLen - idLen)
                    val meta = ReorderListMeta(nodeId, lid, grp, index)
                    reorderLists.add(meta)
                    listsByNode[nodeId] = meta
                }
                1 -> {
                    val text = readUtf8(buf)
                    pendingSlots.add(parentList to ReorderSlotMeta(rowNode, index, text))
                }
                2 -> {
                    readUtf8(buf)
                    val disabled = flags != 0
                    reorderHandles.add(ReorderHandleMeta(nodeId, rowNode, parentList, disabled))
                    nodeById(nodeId)?.let {
                        it.isReorderHandle = true
                        it.reorderHandleDisabled = disabled
                        it.reorderRowNode = rowNode
                        it.reorderListNode = parentList
                    }
                }
                else -> throw IllegalStateException("unexpected reorder role $role")
            }
        }
        for ((parentList, slot) in pendingSlots) {
            listsByNode[parentList]?.slots?.add(slot)
        }
        for (list in reorderLists) {
            list.slots.sortBy { it.logicalIndex }
        }
    }
    if (hadReorder || reorderLists.isNotEmpty() || reorderHandles.isNotEmpty()) {
        gesturesChanged = true
    }
    if (trackAx && !axTopologyChanged) {
        if (prevHandleIds == null) {
            if (reorderHandles.isNotEmpty()) axTopologyChanged = true
        } else if (prevHandleIds.size != reorderHandles.size) {
            axTopologyChanged = true
        } else {
            for (i in prevHandleIds.indices) {
                if (prevHandleIds[i] != reorderHandles[i].handleNode) {
                    axTopologyChanged = true
                    break
                }
            }
        }
    }
    if (gesturesChanged) gesturesVersion++
    if (gesturesChanged || parentsChanged) rebuildGestureAncestors()
}

internal fun SceneState.readAxValTail(
    buf: ByteBuffer,
    expectedValuedIds: HashSet<Int>?,
    valuedPrev: HashMap<Int, Int>?,
    stateChanged: HashMap<Int, Int>?,
) {
    var decodedValuedCount = 0
    if (buf.remaining() >= 4) {
        val pos = buf.position()
        val magic = buf.int
        if (magic == AX_VALUE_TAIL_MAGIC) {
            check(buf.remaining() >= 4) { "truncated AXVL tail count" }
            val count = buf.int
            check(count > 0 && count <= buf.remaining() / 8) {
                "invalid AXVL count $count (remaining=${buf.remaining()})"
            }
            val expected = expectedValuedIds
            check(expected != null && count == expected.size) {
                "AXVL count $count does not match valued nodes ${expected?.size ?: 0}"
            }
            val seen = HashSet<Int>(count)
            for (i in 0 until count) {
                val vid = buf.int
                val value = buf.int
                check(value in 0..AX_VALUE_MAX) { "invalid axValue $value for node $vid" }
                check(expected.contains(vid) && seen.add(vid)) {
                    "unexpected or duplicate AXVL node $vid"
                }
                val vnode = nodeById(vid)
                check(vnode != null) { "missing node $vid for AXVL entry" }
                if (PROGRESS && vnode.kind == KIND_PROGRESS && vnode.axValue != value) markEnclosingRowDirty(vid)
                vnode.axValue = value
                val prevVal = valuedPrev?.get(vid)
                if (prevVal != null && prevVal != value && stateChanged != null) {
                    stateChanged[vid] = (stateChanged[vid] ?: 0) or AX_CHANGE_VALUE
                }
            }
            decodedValuedCount = count
        } else {
            buf.position(pos)
        }
    }
    check(decodedValuedCount == (expectedValuedIds?.size ?: 0)) {
        "missing AXVL tail for ${expectedValuedIds?.size ?: 0} valued nodes"
    }
}
