package exact.android

import android.view.WindowManager
import android.widget.FrameLayout
import java.nio.ByteBuffer
import java.nio.ByteOrder

private fun testSheetBars() {
    val buttons = SheetBarInsets(extension = 126, bottom = 126)
    fun bars(
        insets: SheetBarInsets = buttons,
        sheet: Float? = 1f,
        padding: Int = insets.extension,
        narrow: Boolean = true,
        night: Boolean = true,
        attached: Boolean = true,
        previous: SheetBars? = null,
    ) = sheetBars(insets, padding, sheet, narrow, night, attached, previous)

    val gesture = bars(SheetBarInsets(63, 0))
    requireHybridEquals(true, gesture.lightStatusIcons, "status stays on the dark page")
    requireHybridEquals(false, gesture.lightNavigationIcons, "dark handle on a white sheet")
    requireHybridEquals(0, gesture.scrimHeight, "gesture navigation needs no button scrim")
    val narrow = bars()
    requireHybridEquals(126, narrow.scrimHeight, "protect exposed buttons beside a narrow sheet")
    requireHybridEquals(0, bars(narrow = false, previous = narrow).scrimHeight, "full width covers the buttons")
    requireHybridEquals(0, bars(sheet = 0f, night = false).scrimHeight, "light buttons need no scrim")
    requireHybridEquals(126, bars(sheet = null, night = false).scrimHeight, "translucent sheet")
    requireHybridEquals(126, bars(padding = 0, night = false).scrimHeight, "centered modal")

    val left = bars(SheetBarInsets(0, 0, left = 126))
    val right = bars(SheetBarInsets(0, 0, right = 126), previous = left)
    requireHybridEquals(null, left.groundLuminance, "the sheet stops before a side bar")
    requireHybridEquals(true, left.lightNavigationIcons, "side buttons follow the dark page")
    requireHybridEquals(126, left.left, "protect buttons on the left")
    requireHybridEquals(126, right.right, "move protection to the right after rotation")
    requireHybridEquals(0, right.left, "clear the old edge")
    requireHybridEquals(0, right.scrimHeight, "no bottom scrim in landscape")

    val keyboard = SheetBarInsets(sheetNavigationExtension(800, 126, 800), 126)
    val hidden = SheetBarInsets(sheetNavigationExtension(0, 0, 0), 126)
    val visible = bars(night = false)
    requireHybridEquals(0, bars(keyboard, night = false, previous = visible).scrimHeight, "keyboard lifts the sheet")
    requireHybridEquals(0, bars(hidden, night = false, previous = visible).scrimHeight, "hidden bar with stale tap inset")
    val first = bars(hidden, attached = false)
    val attached = bars(hidden, previous = first)
    requireHybridEquals(false, first === attached, "retry unchanged icon colors on attachment")
    requireHybridEquals(true, attached === bars(hidden, previous = attached), "a repeat dispatch reuses the appearance")
}

internal fun testDialogSheetDetentsAndGrabber() {
    // 1. Detent grammar parsing parity with kernel/schema/src/detents.rs.
    requireHybridEquals(listOf(SheetDetent.FitContent), parseSheetDetents(""), "empty detents")
    requireHybridEquals(listOf(SheetDetent.Medium), parseSheetDetents("medium"), "medium")
    requireHybridEquals(listOf(SheetDetent.Large), parseSheetDetents("large"), "large")
    requireHybridEquals(
        listOf(SheetDetent.Medium, SheetDetent.Large),
        parseSheetDetents("  medium   large  "),
        "medium large with spaces",
    )
    requireHybridEquals(
        listOf(SheetDetent.FitContent, SheetDetent.Large),
        parseSheetDetents("fit-content large"),
        "fit-content large",
    )
    requireHybridEquals(
        listOf(SheetDetent.Fraction(20.0), SheetDetent.Medium, SheetDetent.Fraction(100.0)),
        parseSheetDetents("20% medium 100%"),
        "percentage detents with medium and 100%",
    )
    requireHybridEquals(
        listOf(SheetDetent.Points(128.5), SheetDetent.Points(300.0), SheetDetent.Large),
        parseSheetDetents("128.5 300 large"),
        "point detents ascending before large",
    )
    for (bad in listOf(
        "medium, large",
        "300px",
        "300pt",
        "large medium",
        "0%",
        "101%",
        "fit-content medium",
        "300 45% large",
        "medium 300",
        "500 300",
        "50% medium",
        "100% large",
        "-1",
        "NaN",
        "Infinity",
        "100d",
        "\t300",
    )) {
        requireThrows("invalid detent `$bad`") { parseSheetDetents(bad) }
    }

    // 2. Height stop resolution across named, percentage, point, and fit-content detents.
    requireHybridEquals(400, resolveDetentHeightPx(SheetDetent.Medium, 120f, 800, 2f), "medium 50%")
    requireHybridEquals(800, resolveDetentHeightPx(SheetDetent.Large, 120f, 800, 2f), "large 100%")
    requireHybridEquals(360, resolveDetentHeightPx(SheetDetent.Fraction(45.0), 120f, 800, 2f), "45% height")
    requireHybridEquals(480, resolveDetentHeightPx(SheetDetent.Points(240.0), 120f, 800, 2f), "240dp @ 2x")
    requireHybridEquals(800, resolveDetentHeightPx(SheetDetent.Points(600.0), 120f, 800, 2f), "clamped point height")
    requireHybridEquals(240, resolveDetentHeightPx(SheetDetent.FitContent, 120f, 800, 2f), "measured fit-content")
    requireHybridEquals(
        400,
        resolveDetentHeightPx(SheetDetent.FitContent, 0f, 800, 2f, implicitDefault = true),
        "unmeasured implicit fit-content fallback",
    )
    requireHybridEquals(
        800,
        resolveDetentHeightPx(SheetDetent.FitContent, 0f, 800, 2f, implicitDefault = false),
        "unmeasured explicit fit-content fallback",
    )

    // 3. An explicit single stop hides the automatic handle. A default sheet can dismiss.
    val sheet = SheetDetentState()
    sheet.sync("medium", GRABBER_AUTO)
    requireHybridEquals(false, sheet.grabberVisible, "auto hidden for one declared stop")
    sheet.sync("medium large", GRABBER_VISIBLE)
    requireHybridEquals(true, sheet.grabberVisible, "visible forced for two stops")
    sheet.sync("", GRABBER_HIDDEN)
    requireHybridEquals(false, sheet.grabberVisible, "hidden overrides the default handle")
    requireHybridEquals(212, sheet.currentHeightPx(106f, 800, 2f), "hidden handle reserves no space")
    requireHybridEquals(0x660F172A, grabberPillArgb(0xFF0F172A.toInt()), "grabber pill alpha tint")

    // 4. Dynamic binding updates while open preserve user selection when possible and update grabber.
    val state = SheetDetentState()
    requireHybridEquals(true, state.sync("medium large", GRABBER_AUTO), "initial sync")
    requireHybridEquals(0, state.selectedIndex, "opens at shortest stop")
    requireHybridEquals(true, state.grabberVisible, "auto grabber on 2 stops")
    requireHybridEquals(400, state.currentHeightPx(120f, 800, 2f), "initial medium height")

    val reports = mutableListOf<Pair<Int, Int>>()
    val report = { width: Int, height: Int -> reports += width to height }
    state.reportSize(600, 800, 0, report)
    state.reportSize(600, 800, 400, report)
    state.reportSize(600, 800, 400, report)
    state.reportSize(700, 800, 400, report)
    state.reportSize(700, 800, 760, report)
    requireHybridEquals(listOf(600 to 400, 700 to 400, 700 to 760), reports, "distinct sheet allocations")
    sheet.reportSize(600, 800, 212, report)
    requireHybridEquals(600 to 800, reports.last(), "fitted content can grow beyond its previous height")

    requireHybridEquals(true, state.cycleNext(intArrayOf(400, 800)), "cycle to large")
    requireHybridEquals(1, state.selectedIndex, "selected large")
    requireHybridEquals(800, state.currentHeightPx(120f, 800, 2f), "large height")

    // Unrelated revision keeps user-selected stop.
    requireHybridEquals(false, state.sync("medium large", GRABBER_AUTO), "unchanged sync is no-op")
    requireHybridEquals(1, state.selectedIndex, "unrelated revision keeps large")

    // Switching to another detent list containing `large` keeps `large`.
    requireHybridEquals(true, state.sync("300 large", GRABBER_HIDDEN), "dynamic detent + grabber hidden")
    requireHybridEquals(1, state.selectedIndex, "large preserved across detent change")
    requireHybridEquals(false, state.grabberVisible, "hidden grabber hides pill")

    // Switching to a single-stop detent without `large` resets cleanly to index 0.
    requireHybridEquals(true, state.sync("240", GRABBER_VISIBLE), "dynamic switch to 240 + visible grabber")
    requireHybridEquals(0, state.selectedIndex, "reset to index 0 when prior detent disappears")
    requireHybridEquals(480, state.currentHeightPx(120f, 800, 2f), "240dp @ 2x height")
    requireHybridEquals(true, state.grabberVisible, "visible grabber shown on single stop")
    requireHybridEquals(false, state.cycleNext(intArrayOf(480)), "single-stop cycleNext is no-op")

    // 5. Drag clamping and release settlement (nearest stop, fling up/down, dismiss gating).
    state.sync("medium large", GRABBER_AUTO)
    val stops = state.resolveStopsPx(120f, 800, 2f)
    requireHybridEquals(listOf(400, 800), stops.toList(), "resolved stops")
    requireHybridEquals(1, state.settleDrag(650, stops, 0f, 2f, canDismiss = true), "nearest snaps to large")
    requireHybridEquals(0, state.settleDrag(550, stops, 0f, 2f, canDismiss = true), "nearest snaps to medium")
    requireHybridEquals(1, state.settleDrag(440, stops, -2400f, 2f, canDismiss = true), "fast fling up selects large")
    requireHybridEquals(0, state.settleDrag(760, stops, 2400f, 2f, canDismiss = true), "fast fling down selects medium")
    requireHybridEquals(-1, state.settleDrag(180, stops, 0f, 2f, canDismiss = true), "drag below threshold dismisses when closedby=any")
    requireHybridEquals(0, state.settleDrag(180, stops, 0f, 2f, canDismiss = false), "non-dismissible sheet snaps back to min stop")
    requireHybridTrue(clampDragHeightPx(100, stops, canDismiss = false, availHeightPx = 800, density = 2f) >= 328) {
        "non-dismissible drag resists below min stop"
    }
    requireHybridEquals(100, clampDragHeightPx(100, stops, canDismiss = true, availHeightPx = 800, density = 2f), "dismissible drag tracks down")
    val smallStops = state.resolveStopsPx(120f, 48, 2f)
    val smallHeight = clampDragHeightPx(10, smallStops, true, 48, 2f)
    requireHybridEquals(10, smallHeight, "small viewport keeps a valid drag range")
    requireHybridEquals(-1, state.settleDrag(smallHeight, smallStops, 0f, 2f, true), "short sheet can still dismiss")
    requireHybridEquals(10, clampDragHeightPx(10, intArrayOf(24, 800), true, 800, 2f), "dragging down cannot enlarge a short sheet")

    // A keyboard or a rotation can make fit-content and large coincide.
    val capped = SheetDetentState().apply { sync("fit-content large", GRABBER_AUTO) }
    capped.selectIndex(1)
    val stopsAtCap = capped.resolveStopsPx(400f, 800, 2f)
    requireHybridEquals(listOf(800, 800), stopsAtCap.toList(), "fit-content reaches large")
    requireHybridEquals(false, capped.canCycle(400f, 800, 2f), "no handle action for a single height")
    requireHybridEquals(false, capped.cycleNext(stopsAtCap), "tap keeps the selected stop")
    for (velocity in listOf(0f, -2400f, 2400f)) {
        requireHybridEquals(1, capped.settleDrag(790, stopsAtCap, velocity, 2f, true), "release at $velocity keeps large")
    }
    requireHybridEquals(-1, capped.settleDrag(400, stopsAtCap, 0f, 2f, true), "dismissal still works")
    requireHybridEquals(2000, capped.currentHeightPx(400f, 2000, 2f), "large regains full height")
    requireHybridEquals(true, capped.canCycle(400f, 2000, 2f), "handle action returns with space")
    requireHybridEquals(true, capped.cycleNext(capped.resolveStopsPx(400f, 2000, 2f)), "wrap to fit-content")
    requireHybridEquals(0, capped.selectedIndex, "fit-content selected")

    capped.sync("100 400 large", GRABBER_AUTO)
    capped.selectIndex(1)
    val partial = capped.resolveStopsPx(400f, 800, 2f)
    requireHybridEquals(true, capped.cycleNext(partial), "skip equal heights")
    requireHybridEquals(0, capped.selectedIndex, "wrap to the next distinct height")

    // 6. EXDG dialog tail decode round-trip and fail-closed validation.
    fun encodeExdg(grabber: Int, title: String, detents: String, closedby: Int = 2): ByteBuffer {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        fun putStr(s: String) {
            val raw = s.toByteArray(Charsets.UTF_8)
            buf.putInt(raw.size)
            buf.put(raw)
        }
        buf.putInt(ExactDialogHost.DIALOG_TAIL_MAGIC)
        buf.putInt(1) // count
        buf.putInt(42) // node
        buf.putInt(7) // generation
        buf.put(1.toByte()) // kind = sheet
        buf.put(1.toByte()) // commanded
        buf.put(closedby.toByte())
        buf.put(1.toByte()) // open
        buf.put(grabber.toByte())
        putStr(title)
        putStr(detents)
        putStr("") // message
        buf.putInt(0) // actions
        buf.putInt(1) // open stack count
        buf.putInt(42)
        buf.flip()
        return buf
    }
    val decoded = ExactDialogHost.decodeTail(encodeExdg(GRABBER_VISIBLE, "", "45% large"))
    requireHybridTrue(decoded != null && decoded.first.size == 1) { "valid EXDG decodes" }
    val spec = decoded!!.first[0]
    requireHybridEquals(GRABBER_VISIBLE, spec.grabber, "decoded grabber")
    requireHybridEquals("45% large", spec.detents, "decoded detents")
    requireHybridEquals(listOf(42), decoded.second, "decoded open stack")
    requireThrows("invalid EXDG grabber") { ExactDialogHost.decodeTail(encodeExdg(3, "", "large")) }
    requireThrows("invalid EXDG detents") { ExactDialogHost.decodeTail(encodeExdg(0, "", "large medium")) }

    fun defaultSheet(closedby: Int) = ExactDialogHost.decodeTail(
        encodeExdg(GRABBER_AUTO, "", "", closedby),
    )!!.first.single()
    defaultSheet(1).syncSheet(sheet)
    requireHybridEquals(true, sheet.grabberVisible, "the default sheet has a drag handle")
    requireHybridEquals(true, sheet.canDrag, "one height allows a downward pull")
    requireHybridEquals(false, sheet.canCycle(106f, 800, 2f), "no second height to select")
    val fit = sheet.resolveStopsPx(106f, 800, 2f)
    requireHybridEquals(268, fit.single(), "handle above the full content")
    requireHybridEquals(fit.single(), sheet.currentHeightPx(106f, 800, 2f), "drag starts at the displayed height")
    requireHybridEquals(8, sheet.handleInsetPx(106f, 220, 2f), "a small window limits the extra space")
    requireHybridEquals(220, sheet.currentHeightPx(106f, 220, 2f), "fit stays inside the window")
    requireHybridEquals(0, sheet.settleDrag(240, fit, 0f, 2f, sheet.canDismiss), "short pull returns")
    requireHybridEquals(-1, sheet.settleDrag(100, fit, 0f, 2f, sheet.canDismiss), "pull requests close")
    requireHybridEquals(true, defaultSheet(0).syncSheet(sheet), "locking an open sheet updates its handle")
    requireHybridEquals(false, sheet.grabberVisible, "locked sheet has no automatic handle")
    requireHybridEquals(false, sheet.canDrag, "locked sheet cannot move")
    requireHybridEquals(false, sheet.canDismiss, "closedby none prevents dismissal")
    defaultSheet(2).syncSheet(sheet)
    requireHybridEquals(true, sheet.canDrag && sheet.canDismiss, "closedby any allows a pull")

    // 7. First-show available height subtracts system-bar insets before backdrop layout and resyncs on layout change.
    // Android 16 repro: 1080x2424 display, 142px status bar + 63px nav bar -> 2219px available.
    val preLayoutAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 0,
        backdropPaddingTopPx = 0,
        backdropPaddingBottomPx = 0,
        hostHeightPx = 2424,
        hostInsetTopPx = 142,
        hostInsetBottomPx = 63,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, preLayoutAvailH, "first-show height excludes system bars before backdrop layout")
    val largeState = SheetDetentState().apply { sync("large", GRABBER_VISIBLE) }
    requireHybridEquals(2219, largeState.currentHeightPx(200f, preLayoutAvailH, 2.625f), "first-show large fits available area")
    val medLargeState = SheetDetentState().apply { sync("medium large", GRABBER_AUTO) }
    requireHybridEquals(1110, medLargeState.currentHeightPx(200f, preLayoutAvailH, 2.625f), "first-show medium resolves against available area")

    val coldStartAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 0,
        backdropPaddingTopPx = 0,
        backdropPaddingBottomPx = 0,
        hostHeightPx = 0,
        hostInsetTopPx = 142,
        hostInsetBottomPx = 63,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, coldStartAvailH, "cold-start display fallback still subtracts insets")

    val laidOutAvailH = resolveSheetAvailableHeightPx(
        backdropHeightPx = 2424,
        backdropPaddingTopPx = 142,
        backdropPaddingBottomPx = 63,
        hostHeightPx = 2424,
        hostInsetTopPx = 0,
        hostInsetBottomPx = 0,
        displayHeightPx = 2424,
    )
    requireHybridEquals(2219, laidOutAvailH, "laid-out backdrop uses own padded height")
    requireHybridEquals(true, shouldResyncSheetAfterLayout(1080, 2219, 1080, 2424), "layout delivery after fallback triggers resync")
    requireHybridEquals(false, shouldResyncSheetAfterLayout(1080, 2219, 1080, 2219), "settled layout avoids relayout loop")
    val imeAvailH = resolveSheetAvailableHeightPx(2424, 142, 800, 2424, 142, 63, 2424)
    requireHybridEquals(1482, imeAvailH, "IME bottom padding shrinks available sheet height")
    requireHybridEquals(true, shouldResyncSheetAfterLayout(1080, imeAvailH, 1080, 2219), "IME change triggers resync")
    requireHybridEquals(
        980,
        resolveSheetAvailableWidthPx(0, 0, 0, 1080, 40, 60, 1080),
        "first-show width excludes horizontal system bars",
    )

    val window = WindowManager.LayoutParams()
    window.configureSheet(36)
    val drawsBars = WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS
    requireHybridEquals(drawsBars, window.flags and drawsBars, "the dialog draws behind navigation")
    requireHybridEquals(0, window.fitInsetsTypes, "the full window reaches the display edge")

    val legacy = WindowManager.LayoutParams().apply { configureSheet(29) }
    requireHybridEquals(drawsBars, legacy.flags and drawsBars, "legacy drawing behind navigation")
    @Suppress("DEPRECATION")
    val layout = WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_INSET_DECOR
    requireHybridEquals(layout, legacy.flags and layout, "legacy layout behind navigation")
    @Suppress("DEPRECATION")
    requireHybridEquals(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE, legacy.softInputMode, "legacy IME")

    val frame = FrameLayout.LayoutParams(1080, 0)
    fun checkEdge(bottom: Int, navigation: Int, ime: Int, expectedEdge: Int) {
        val extension = sheetNavigationExtension(bottom, navigation, ime)
        frame.setSheetHeight(400, extension)
        val edge = 2424 - bottom - frame.bottomMargin
        requireHybridEquals(2424 - bottom - 400, edge - frame.height, "content clears the larger inset once")
        requireHybridEquals(expectedEdge, edge, "the sheet stops at the keyboard or fills the navigation inset")
        val preview = computeSheetPredictiveBackFrame(
            1f, 0, 1080f, frame.height.toFloat(), 2f, centered = false, navigationInsetPx = extension,
        )
        requireHybridEquals(400f, preview.pivotYPx, "Back pivots at the content edge")
        requireHybridEquals(48f, preview.tyPx, "Back translates by 12% of the content height")
    }
    checkEdge(63, 63, 0, 2424)
    checkEdge(126, 126, 0, 2424)
    checkEdge(800, 63, 800, 1624)
    checkEdge(800, 126, 800, 1624)
    checkEdge(126, 126, 126, 2298)
    checkEdge(0, 126, 0, 2424)
    checkEdge(0, 0, 0, 2424)
    checkEdge(160, 0, 0, 2264)
    checkEdge(160, 126, 0, 2424)
    checkEdge(42, 63, 0, 2424)
    testSheetBars()

    // 8. Scene revision updating sheet height cancels an in-flight settle animator.
    val settleAnim = SheetSettleAnimationController()
    requireHybridEquals(false, settleAnim.begin(400, 800, animatorsEnabled = false), "reduced motion settles immediately")
    requireHybridEquals(false, settleAnim.isAnimating, "no animator under reduced motion")
    requireHybridEquals(true, settleAnim.begin(400, 800, animatorsEnabled = true), "settle animator begins")
    requireHybridEquals(true, settleAnim.isAnimatingTo(800), "animator targets 800")
    requireHybridEquals(
        false,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 800, detentsChanged = false, isDragging = false),
        "unrelated scene revision with same target preserves running animator",
    )
    requireHybridEquals(
        true,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 650, detentsChanged = false, isDragging = false),
        "scene revision changing target height cancels in-flight settle animator",
    )
    requireHybridEquals(true, settleAnim.cancel(), "cancel reports active animator")
    requireHybridEquals(false, settleAnim.isAnimating, "animator stopped after cancel")
    requireHybridEquals(true, settleAnim.begin(650, 800, animatorsEnabled = true), "restart settle animator")
    requireHybridEquals(
        true,
        settleAnim.shouldCancelForTarget(desiredHeightPx = 800, detentsChanged = true, isDragging = false),
        "dynamic detent change always cancels settle animator",
    )
    settleAnim.finish()
    requireHybridEquals(false, settleAnim.isAnimating, "finish clears animator state")
}
