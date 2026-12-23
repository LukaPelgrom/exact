package exact.android

import android.graphics.Rect
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import com.google.android.material.bottomnavigation.BottomNavigationView
import kotlin.math.hypot

/**
 * A queued DOWN belongs to the item displayed at downTime. A second tap on that
 * item must not reach a newly uncovered page action. Keep geometry in screen
 * coordinates because the window can move.
 */
internal class TabInput(private val root: View, private val stop: () -> Unit) {
    private data class Cell(val tab: Int, val place: Rect)
    private data class Frame(val start: Long, val cells: List<Cell>)
    private val frames = ArrayDeque<Frame>()
    private var bar: BottomNavigationView? = null
    private var replaced = false
    private val location = IntArray(2)
    private val slop = ViewConfiguration.get(root.context).scaledDoubleTapSlop
    private val drag = ViewConfiguration.get(root.context).scaledTouchSlop
    private var tapped: Cell? = null
    private var tapX = 0
    private var tapY = 0
    private var until = -1L
    private var invalid = -1L
    private var focusChanged = -1L

    // Whether a tab has keyboard focus, and the last time one took it and lost it.
    private var focused = false
    private var entered = -1L
    private var left = -1L
    private var touching = false

    init {
        root.viewTreeObserver.addOnPreDrawListener {
            measure()
            true
        }
        root.viewTreeObserver.addOnGlobalFocusChangeListener { _, _ -> focus(bar?.hasFocus() == true) }
    }

    private fun focus(tab: Boolean) {
        focusChanged = SystemClock.uptimeMillis()
        if (focused) left = focusChanged
        if (tab) entered = focusChanged
        focused = tab
    }

    fun attach(next: BottomNavigationView?) {
        if (focused) focus(false)
        bar = next
        replaced = true
        next?.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> measure() }
    }

    private fun measure() {
        val view = bar
        if (view == null) {
            if (frames.lastOrNull()?.cells?.isNotEmpty() == true) record(emptyList())
            return
        }
        val last = frames.lastOrNull()?.cells
        if (!replaced && last != null && last.size == view.menu.size() && last.indices.all { i ->
                val child = view.findViewById<View>(view.menu.getItem(i).itemId)
                child.getLocationOnScreen(location)
                val cell = last[i].place
                cell.left == location[0] && cell.top == location[1] &&
                    cell.width() == child.width && cell.height() == child.height
            }) return
        replaced = false
        val cells = List(view.menu.size()) { index ->
            val tab = view.menu.getItem(index).itemId
            val child = view.findViewById<View>(tab)
            child.getLocationOnScreen(location)
            Cell(tab, Rect(location[0], location[1], location[0] + child.width, location[1] + child.height))
        }
        stop()
        record(cells)
    }

    private fun record(cells: List<Cell>) {
        frames.addLast(Frame(SystemClock.uptimeMillis(), cells))
        if (frames.size > 64) frames.removeFirst()
    }

    fun cancel() {
        invalid = SystemClock.uptimeMillis()
    }

    /**
     * A key pressed before focus or its press changed cannot activate the tab focused now.
     * A key pressed on a tab cannot act on the page that took focus from it.
     */
    fun stale(event: KeyEvent): Boolean = event.activates &&
        (bar?.hasFocus() == true && event.downTime <= maxOf(invalid, focusChanged) || event.downTime in entered..left)

    fun consume(event: MotionEvent): Boolean {
        val first = event.actionMasked == MotionEvent.ACTION_DOWN
        root.getLocationOnScreen(location)
        val x = location[0] + event.getX(event.actionIndex).toInt()
        val y = location[1] + event.getY(event.actionIndex).toInt()
        val moved = hypot((x - tapX).toFloat(), (y - tapY).toFloat())
        if (!first && event.actionMasked != MotionEvent.ACTION_POINTER_DOWN) {
            // A drag is no tap.
            if (event.actionMasked == MotionEvent.ACTION_CANCEL || moved > drag) {
                touching = false
                until = -1L
            }
            if (touching) until = SystemClock.uptimeMillis() + ViewConfiguration.getDoubleTapTimeout()
            return false
        }
        if (first) touching = false
        val current = if (bar == null) null else frames.lastOrNull()?.cells?.find { it.place.contains(x, y) }
        // The second tap of a double tap belongs to the first one's tab, which may have moved or gone.
        val repeated = first && event.eventTime <= until && tapped?.tab != current?.tab &&
            tapped?.place?.contains(x, y) == true && moved < slop
        val at = if (first) event.downTime else event.eventTime
        for (frame in frames.asReversed()) {
            if (frame.start > at) continue
            frame.cells.find { it.place.contains(x, y) }?.let {
                touching = true
                tapped = it
                tapX = x
                tapY = y
            }
            if (frame.start < at) break
        }
        if (touching) until = SystemClock.uptimeMillis() + ViewConfiguration.getDoubleTapTimeout()
        // A second finger can join a page gesture, but ends a press on the bar.
        return repeated || if (current != null) !first || at <= invalid else touching
    }
}
