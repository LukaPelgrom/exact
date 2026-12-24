package exact.android

import java.nio.ByteBuffer

internal const val LIST_PLACEMENT = true

// Without list placement the scene inherits the selected scroll snap base directly.
open class PlacementOwner : KeyboardOwner() {
    internal val placements = ListPlacement()
}

internal fun SceneState.shownScrollY(node: SceneNode) =
    keyboardMotion.shownScrollY(node, placements.shownScrollY(this, node))

internal object PlacementNative {
    @JvmStatic external fun scale(h: Long, density: Float)
    @JvmStatic external fun answer(
        h: Long, revision: Long, node: Int, generation: Int,
        sequence: Int, epoch: Int, run: Int, applied: Float, offset: Float, cancelled: Boolean,
    )
    @JvmStatic external fun scroll(
        h: Long, revision: Long, node: Int, generation: Int,
        offset: Float, maximum: Float, live: Boolean, completed: Boolean, now: Long,
    )
}

/** Capture the shown target before posting to the owner. A pooled SceneNode can already
 * represent a different mount when the owner takes the message. */
internal data class ListReport(
    val revision: Long, val id: Int, val generation: Int, val offset: Float, val maximum: Float,
    val live: Boolean = false, val completed: Boolean = false, val resting: Boolean = false,
    val sequence: Int? = null, val epoch: Int = 0, val run: Int = 0,
    val applied: Float = 0f, val cancelled: Boolean = false,
) {
    fun send(h: Long, now: Long) {
        if (sequence == null) {
            PlacementNative.scroll(h, revision, id, generation, offset, maximum, live, completed, now)
        } else {
            PlacementNative.answer(h, revision, id, generation, sequence, epoch, run, applied, offset, cancelled)
        }
    }
}

internal class ListPlacement {
    private data class Request(
        val sequence: Int, val epoch: Int, val end: Boolean, val run: Int, val total: Float,
    )

    private object RestOnCommit

    private class Mount(val generation: Int) {
        var offset = 0f
        var top: Float? = null
        var latest = 0
        var epoch = 0
        var gesture: Any? = null
        var scrolled = false
        var run = 0
        var applied = 0f
        var request: Request? = null
        var maximum: Float? = null
        var liveReport: ListReport? = null
        var restReport: ListReport? = null
        val holding get() = gesture != null || restReport != null

        fun current(next: Request?): Request? =
            if (next != null && Integer.compareUnsigned(next.sequence, latest) <= 0) request else next

        fun unapplied(request: Request) = request.total.toDouble() - if (run == request.run) applied else 0f
    }

    private val mounts = HashMap<Int, Mount>()
    private var incoming: Map<Int, Pair<Int, Request?>>? = null
    private var renewals = SceneNode.EMPTY_INTS
    private var recovering = false
    private var sessionGeneration = 0
    private lateinit var send: (ListReport) -> Unit
    private lateinit var moved: (SceneNode) -> Unit

    /** Decode a complete set, including mounts whose previous request was withdrawn.
     * Commit only after the rest of the publication has passed validation. */
    fun read(scene: SceneState, buf: ByteBuffer, renewed: IntArray = SceneNode.EMPTY_INTS) {
        val next = LinkedHashMap<Int, Pair<Int, Request?>>()
        if (::send.isInitialized || (buf.remaining() >= 4 && buf.getInt(buf.position()) == 0x504c5845)) {
            check(buf.remaining() >= 8 && buf.int == 0x504c5845) { "Invalid EXLP header" }
            val count = buf.int
            check(count in 0..(buf.remaining() / 12)) { "Invalid EXLP mount count" }
            repeat(count) {
                check(buf.remaining() >= 12)
                val id = buf.int
                val generation = buf.int
                val node = scene.nodes[id]
                check(node != null && node.isScrollable && node.generation == generation && id !in next)
                // Restore before native views read their positions. Never mutate the accepted mount here.
                if (recovering && sessionGeneration == scene.generation && id !in renewed) {
                    val state = mounts[id]
                    if (state?.generation == generation) {
                        val position = scene.scrollRequests?.get(id)
                        if (position != null) position.writeY = position.top != null && position.top != state.top
                        if (position?.writeY != true) node.scrollY = state.offset
                    }
                }
                val sequence = buf.int
                val request = if (sequence == 0) null else {
                    check(buf.remaining() >= 16)
                    val epoch = buf.int
                    val kind = buf.int
                    val run = buf.int
                    val total = buf.float
                    check(total.isFinite() && (kind == 0 && run == 0 && total == 0f || kind == 1 && run != 0))
                    Request(sequence, epoch, kind == 0, run, total)
                }
                next[id] = generation to request
            }
        }
        incoming = next
        renewals = renewed
    }

    // A refused incremental delta clears the node pool. The next whole scene
    // restores each surviving mount without replaying its answered sequence.
    fun resetOnDecodeFailure() {
        incoming = null
        recovering = true
    }

    // Native sheets route authored scroll writes before commit. The decoded
    // set is complete, so a missing row already means the list left placement.
    fun owns(node: SceneNode) = incoming?.let { it[node.id]?.first == node.generation }
        ?: (mounts[node.id]?.generation == node.generation)

    // Core has already moved the rows and their quiet interval. Keep the gesture
    // and its reports in platform coordinates until the placement settles.
    fun shownScrollY(scene: SceneState, node: SceneNode): Float {
        val state = mounts[node.id] ?: return node.scrollY
        if (!state.holding || state.generation != node.generation) return node.scrollY
        // Native views project the incoming scene before commit.
        val rows = incoming
        val request = if (rows == null) state.request else {
            if (sessionGeneration != scene.generation || node.id in renewals) return node.scrollY
            state.current(rows[node.id]?.second)
        }
        if (request == null || request.end) return node.scrollY
        return (node.scrollY + state.unapplied(request)).toFloat().coerceIn(0f, node.maxScrollY)
    }

    // Translate the measured end back into gesture coordinates. A simultaneous
    // shrink below the anchor must also leave a stationary finger in place.
    fun gestureMaxY(node: SceneNode): Float {
        val state = mounts[node.id] ?: return node.maxScrollY
        val request = state.request ?: return node.maxScrollY
        if (state.generation != node.generation || !state.holding || request.end) return node.maxScrollY
        return (node.maxScrollY - state.unapplied(request)).toFloat().coerceAtLeast(node.scrollY)
    }

    fun attach(deliver: (ListReport) -> Unit, invalidate: (SceneNode) -> Unit) {
        send = deliver
        moved = invalidate
    }

    fun commit(scene: SceneState) {
        val rows = incoming ?: return
        if (sessionGeneration != scene.generation) {
            mounts.clear()
            sessionGeneration = scene.generation
        }
        for (id in renewals) mounts.remove(id)
        mounts.keys.retainAll(rows.keys)
        for ((id, row) in rows) {
            val state = mounts[id]?.takeIf { it.generation == row.first }
                ?: Mount(row.first).also { mounts[id] = it }
            state.top = scene.scrollRequests?.get(id)?.top
            val request = state.current(row.second)
            if (request != null) state.latest = request.sequence
            state.request = request
        }
        // A placement can reveal a field and scroll another list synchronously.
        // Reconcile every request before any canvas can report a movement.
        incoming = null
        recovering = false
        for (id in rows.keys) {
            val node = scene.nodes.getValue(id)
            val state = mounts.getValue(id)
            val wroteTop = scene.wroteScroll(id, false)
            if (state.gesture != null && state.gesture !== RestOnCommit && wroteTop && state.offset != node.scrollY) {
                move(scene, node, force = false)
            }
            if (state.gesture === RestOnCommit) rest(scene, id, RestOnCommit)
            else settle(scene, node, state, wroteTop)
        }
    }

    private fun report(scene: SceneState, node: SceneNode): ListReport {
        val maximum = gestureMaxY(node)
        return ListReport(scene.revision, node.id, node.generation, node.scrollY.coerceIn(0f, maximum), maximum)
    }

    fun begin(scene: SceneState, id: Int, gesture: Any) {
        val node = scene.nodes[id] ?: return
        val state = mounts[id]?.takeIf { it.generation == node.generation } ?: return
        state.liveReport = null
        state.restReport = null
        state.gesture = gesture
        state.scrolled = false
        state.epoch++
        send(report(scene, node).copy(sequence = 0, epoch = state.epoch))
    }

    fun move(scene: SceneState, node: SceneNode, force: Boolean): Boolean {
        val state = mounts[node.id]?.takeIf { it.generation == node.generation } ?: return false
        // Accessibility and reorder steps are discrete user scrolls.
        val discrete = state.gesture == null
        if (discrete) begin(scene, node.id, node)
        if (state.offset != node.scrollY) state.scrolled = true
        state.offset = node.scrollY
        if (discrete) {
            rest(scene, node.id, node)
        } else if (state.liveReport == null &&
            shouldWakeForScroll(shownScrollY(scene, node), node.quietLo, node.quietHi, force)
        ) {
            val report = report(scene, node).copy(live = true)
            state.liveReport = report
            send(report)
        }
        return true
    }

    fun delivered(scene: SceneState, report: ListReport) {
        val state = mounts[report.id] ?: return
        when {
            state.restReport === report -> state.restReport = null
            state.liveReport === report -> state.liveReport = null
            else -> return
        }
        val node = scene.nodes[report.id]?.takeIf { it.generation == state.generation } ?: return
        if (report.resting) {
            // A recovery or publication under way will settle the surviving mount.
            if (!recovering && incoming == null) settle(scene, node, state)
        } else if (node.scrollY.coerceIn(0f, gestureMaxY(node)) != report.offset) {
            // Recheck any motion during delivery against the new quiet interval.
            move(scene, node, force = false)
        }
    }

    fun rest(scene: SceneState, id: Int, gesture: Any?) {
        val state = mounts[id] ?: return
        if (gesture == null || state.gesture !== gesture) return
        // A sheet can stop a fling before the batch revoking its correction commits.
        // A finger can also lift while a refused delta has left the node pool empty.
        if (recovering || incoming != null) {
            state.gesture = RestOnCommit
            return
        }
        val node = scene.nodes[id] ?: return
        if (node.generation != state.generation) return
        val last = report(scene, node)
        state.gesture = null
        state.liveReport = null
        // The owner can withdraw the run on any live sample or on the last
        // report. Wait for the UI to receive that decision, even on an empty drain.
        val finish = last.copy(sequence = 0, epoch = state.epoch, resting = true)
        state.restReport = finish
        send(last.copy(completed = state.scrolled))
        send(finish)
    }

    private fun settle(scene: SceneState, node: SceneNode, state: Mount, wroteTop: Boolean = false) {
        val request = state.request
        if (state.restReport != null && request != null) return
        // Core measures travel from the edit. Delivery can be several samples later.
        val cancelled = request != null && request.end && Integer.compareUnsigned(request.epoch, state.epoch) < 0
        if (state.gesture != null && !cancelled) return
        val maximum = node.maxScrollY
        val previous = state.maximum
        state.maximum = maximum
        val old = node.scrollY
        if (state.gesture == null) {
            val target = when {
                cancelled || request == null -> old
                request.end -> maximum
                else -> {
                    val shift = state.unapplied(request)
                    state.run = request.run
                    state.applied = request.total
                    (old + shift).toFloat()
                }
            }.coerceIn(0f, maximum)
            if (old != target) node.scrollY = target
        }
        val stationary = state.offset == node.scrollY && old == node.scrollY
        state.offset = node.scrollY
        if (!wroteTop && request == null && stationary && previous == maximum) return
        val observed = report(scene, node)
        if (request != null) {
            state.request = null
            send(observed.copy(sequence = request.sequence, epoch = state.epoch,
                run = state.run, applied = state.applied, cancelled = cancelled))
        }
        // Acknowledge before reporting the observed position so core recognises the echo.
        if (!cancelled || old != node.scrollY) send(observed)
        // Retire the request before a field reveal can call back into placement.
        if (old != node.scrollY) moved(node)
    }
}
