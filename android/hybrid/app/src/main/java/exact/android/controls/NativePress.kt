package exact.android

import android.os.SystemClock
import android.view.KeyEvent
import android.view.View

/** The keys a focused control reports as a click. */
internal val KeyEvent.activates get() = when (keyCode) {
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_SPACE -> true
    else -> false
}

/** One press stream per window. All callbacks run on its UI thread. */
internal class NativePress(
    private val scene: SceneState,
    private val active: () -> Boolean,
    private val defer: (() -> Unit) -> Unit,
    /** The sheet that the window shows, or 0 for the page. */
    private val root: () -> Int = { 0 },
    private val dispatch: (Long, Int, Int) -> Unit,
) {
    constructor(scene: SceneState, canvas: ExactCanvasView, dispatch: (Long, Int, Int) -> Unit) :
        this(scene, { canvas.isShown && canvas.hasWindowFocus() && canvas.isAnnouncementSurfaceActive() },
            { action -> canvas.post { action() } }, { canvas.renderRootOverride }, dispatch)

    private var guard: WindowPress? = null
    private var down: Long? = null

    fun attach(view: View, focus: FocusQueue) {
        guard = view.windowId?.let { WindowPress(focus, it, view.viewTreeObserver, view.hasWindowFocus()) }
    }

    fun detach() {
        interrupt()
        guard?.close()
        guard = null
    }

    fun input(time: Long, action: () -> Boolean): Boolean {
        val previous = down
        down = time
        return try { action() } finally { down = previous }
    }

    private var held = 0L
    private var interval = 0L

    fun interrupt() {
        guard?.cancel()
        interval++
        held++
    }

    // Another control can activate between key down and key up. A completed click,
    // however, still belongs to its original target when the next finger lands.
    fun begin(node: SceneNode, stillCurrent: () -> Boolean = { true }): () -> Unit {
        val sequence = ++held
        val epoch = interval
        val focus = guard
        focus?.begin(down ?: SystemClock.uptimeMillis())
        val session = scene.generation
        val id = node.id
        val generation = node.generation
        val mounted = node.mountedAt
        val visit = scene.enclosingEntryVisit(id)
        val revision = scene.revision
        fun live() = interval == epoch && scene.generation == session && scene.nodes[id] === node &&
            node.mountedAt == mounted && scene.enclosingEntryVisit(id) == visit &&
            isCanvasTargetLive(scene, id, generation, root()) && node.isPressable && !node.isDisabled && active() && stillCurrent()
        if (!live()) return {}
        return release@{
            if (sequence != held) return@release
            held++
            if (!live()) return@release
            val send = { if (live()) dispatch(revision, id, generation) }
            if (focus == null) defer(send) else focus.afterFocusEvents(send)
        }
    }
}
