package exact.android

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint

internal object PressAndPriorityTest {
    private class RecordingRippleHost : RippleHost {
        override var left: Int = 0
        override var top: Int = 0
        var right: Int = 0
        var bottom: Int = 0
        var invalidateCount: Int = 0
        var animationInvalidateCount: Int = 0
        var delayedCallbacks: MutableList<Pair<Runnable, Long>> = mutableListOf()

        override fun layout(l: Int, t: Int, r: Int, b: Int) {
            left = l
            top = t
            right = r
            bottom = b
        }

        override fun setTransform(pivotX: Float, pivotY: Float, rotation: Float, scale: Float) {}

        /** The frames on their way to the display, oldest first, while [queueIsFull]. */
        val waitingFrames: MutableList<Runnable> = mutableListOf()
        var queueIsFull = false
        private var nextRefresh: Runnable? = null

        override fun invalidate(queued: Runnable) {
            invalidateCount++
            if (queueIsFull) waitingFrames.add(queued) else queued.run()
        }

        override fun postOnAnimation(action: Runnable) {
            animationInvalidateCount++
            nextRefresh = action
        }

        /** Run what waits for the next refresh, and return the frames it asked for. */
        fun refresh(): Int {
            val before = invalidateCount
            nextRefresh.also { nextRefresh = null }?.run()
            return invalidateCount - before
        }

        override fun postDelayed(action: Runnable, delayMs: Long) {
            delayedCallbacks.add(action to delayMs)
        }

        override fun removeCallbacks(action: Runnable) {
            delayedCallbacks.removeAll { it.first === action }
            if (nextRefresh === action) nextRefresh = null
        }
    }

    fun run() {
        testFirstFrameDrawAndInvalidate()
        testReleaseHoldsTheWaveForTheAnswer()
        testWaveWaitsForItsLastFrame()
        testFastCores()
        testReducedMotionQuickTapInScrollableList()
        testNonScrollableContainerImmediateFeedback()
        testContentGrowthBeforeFirstDrawDefersRipple()
        testDisabledTargetBeforeFirstDrawDropsRipple()
        testReducedMotionToggleMidRippleTakesEffectAtOnce()
        testAnimationsEnabledMidPressKeepTheWholeLayer()
        testButtonCaptionRippleColour()
        testProgress()
    }

    private fun testProgress() {
        val (scene, node) = buildContainerWithButton(1200f)
        node.kind = KIND_PROGRESS
        val root = scene.nodes.getValue(1)
        val row = SceneNode(3).apply {
            parentId = root.id
            width = 360f
            height = 1200f
            children = intArrayOf(node.id)
        }
        scene.nodes[row.id] = row
        root.children = intArrayOf(row.id)
        node.parentId = row.id
        node.y = 600f
        scene.trackRing(node, true)
        fun frame(visible: Boolean, enabled: Boolean = true, dialog: Int = 0) {
            row.renderDirty = false
            check(scene.prepareRings(360f, 600f, dialog, enabled) == visible)
            check(row.renderDirty == visible)
        }
        frame(false)
        root.scrollY = 100f
        frame(true)
        frame(true)
        frame(false, enabled = false)
        frame(true)
        root.y = 740f
        root.flags = root.flags or FLAG_DIALOG_ROOT
        frame(false)
        frame(true, dialog = root.id)
        scene.trackRing(node, false)
        frame(false, dialog = root.id)
        node.axValue = 300000
        node.textColor = 0xff1253a9.toInt()
        val angles = mutableListOf<Float>()
        val ring = object : Canvas() {
            override fun drawArc(l: Float, t: Float, r: Float, b: Float, start: Float, sweep: Float, center: Boolean, paint: Paint) {
                check(sweep == 280f && !center && paint.color == node.textColor && paint.style == Paint.Style.STROKE)
                angles.add(start)
            }
        }
        val paint = Paint()
        for (time in listOf(0L, 300L)) ring.drawProgress(node, 40f, 40f, 1f, paint, time)
        check(angles == listOf(-90f, 0f) && paint.style == Paint.Style.FILL)
        for (rtl in listOf(false, true)) {
            node.flags = FLAG_AX_VALUED or (if (rtl) FLAG_LAYOUT_RTL else 0)
            val pixels = Bitmap.createBitmap(100, 16, Bitmap.Config.ARGB_8888)
            Canvas(pixels).drawProgress(node, 100f, 16f, 1f, paint, 0L)
            check(pixels.getPixel(if (rtl) 69 else 30, 6) == 0x331253a9)
            for (i in 0 until 100) {
                val pixel = pixels.getPixel(if (rtl) 99 - i else i, 8)
                check(pixel == if (i < 30) node.textColor else 0x331253a9)
            }
        }
    }

    private fun sampleCenterAlpha(
        ripple: PressRipple,
        scene: SceneState? = null,
        width: Int = 120,
        height: Int = 60,
    ): Pair<Boolean, Int> {
        val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val active = ripple.draw(Canvas(bmp), scene)
        val pixel = bmp.getPixel(width / 2, height / 2)
        return active to ((pixel ushr 24) and 0xFF)
    }

    private fun sampleTargetCenterAlpha(
        ripple: PressRipple,
        scene: SceneState,
        nodeId: Int,
        generation: Int,
        width: Int = 120,
        height: Int = 60,
    ): Pair<Boolean, Int> {
        val bmp = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val active = ripple.drawForTarget(Canvas(bmp), scene, nodeId, generation, 0)
        val pixel = bmp.getPixel(width / 2, height / 2)
        return active to ((pixel ushr 24) and 0xFF)
    }

    private fun buildContainerWithButton(contentHeight: Float): Pair<SceneState, SceneNode> {
        val scene = SceneState()
        val scroller = SceneNode(1).apply {
            kind = KIND_SCROLL
            width = 360f
            height = 600f
            contentWidth = 360f
            this.contentHeight = contentHeight
            flags = FLAG_SCROLLS
            generation = 1
            children = intArrayOf(2)
        }
        val btn = SceneNode(2).apply {
            parentId = 1
            kind = KIND_BUTTON
            x = 0f
            y = 0f
            width = 120f
            height = 60f
            flags = FLAG_PRESSABLE
            generation = 1
        }
        scene.nodes[1] = scroller
        scene.nodes[2] = btn
        scene.roots = intArrayOf(1)
        return scene to btn
    }

    private fun testFirstFrameDrawAndInvalidate() {
        var now = 100L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        // Starting on touch-down calls invalidate() directly rather than deferring by an extra vsync.
        requireHybridEquals(1, host.invalidateCount, "touch-down must call invalidate() immediately")
        requireHybridEquals(0, host.animationInvalidateCount, "touch-down must not defer its first frame")
        // Drawing at elapsed == 0 paints a visible non-zero pixel onto the real Canvas and schedules the next frame.
        val (active0, alpha0) = sampleCenterAlpha(ripple)
        requireHybridTrue(active0 && alpha0 > 0) {
            "first frame at elapsed=0 must paint visible state layer (active=$active0, alpha=$alpha0)"
        }
        requireHybridEquals(1, host.animationInvalidateCount, "first draw must schedule continuation frame")
        // By FADE_IN_MS the painted pixel ramps to full pressed opacity (26/255).
        now = 175L
        val (activeIn, alphaIn) = sampleCenterAlpha(ripple)
        requireHybridTrue(activeIn && alphaIn == 26 && alphaIn > alpha0) {
            "ripple alpha must ramp from $alpha0 to 26 by FADE_IN_MS (got $alphaIn)"
        }
        // Once fully spread and held, drawing stops scheduling extra frames.
        now = 400L
        val animBeforeHeld = host.animationInvalidateCount
        val (activeHeld, alphaHeld) = sampleCenterAlpha(ripple)
        requireHybridTrue(activeHeld && alphaHeld == 26) { "held ripple stays at full opacity" }
        requireHybridEquals(animBeforeHeld, host.animationInvalidateCount, "fully spread held ripple stops animating")
        // Release fades out and deactivates cleanly.
        ripple.release()
        now = 475L
        val (activeMid, alphaMid) = sampleCenterAlpha(ripple)
        requireHybridTrue(activeMid && alphaMid in 1..25) { "mid-fade release alpha=$alphaMid" }
        now = 550L
        val (activeDone, alphaDone) = sampleCenterAlpha(ripple)
        requireHybridTrue(!activeDone && alphaDone == 0) { "completed fade-out must deactivate and paint nothing" }
    }

    private fun testReleaseHoldsTheWaveForTheAnswer() {
        var now = 100L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        sampleCenterAlpha(ripple)
        requireHybridEquals(1, host.animationInvalidateCount, "a pressed wave draws every frame")

        now = 160L
        ripple.release()
        now = 165L
        val (heldActive, heldAlpha) = sampleCenterAlpha(ripple)
        requireHybridTrue(heldActive && heldAlpha > 0) { "a held wave stays painted" }
        requireHybridEquals(1, host.animationInvalidateCount, "a held wave asks for no frame")
        requireHybridEquals(0, host.refresh(), "a frame asked for before the release is not drawn")

        now = 160L + PressRipple.HOLD_MS
        val invalidations = host.invalidateCount
        requireHybridEquals(PressRipple.HOLD_MS, host.delayedCallbacks[0].second, "the wave resumes after the hold")
        host.delayedCallbacks.removeAt(0).first.run()
        requireHybridEquals(invalidations + 1, host.invalidateCount, "the wave resumes by itself")
        sampleCenterAlpha(ripple)
        requireHybridEquals(2, host.animationInvalidateCount, "a resumed wave draws every frame")

        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        ripple.release()
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        requireHybridEquals(0, host.delayedCallbacks.size, "a new press drops the last one's resume")

        now += PressRipple.SPREAD_MS.toLong()
        val frames = host.animationInvalidateCount
        ripple.release()
        requireHybridEquals(frames + 1, host.animationInvalidateCount, "a wave that has spread fades at once")
        requireHybridEquals(0, host.delayedCallbacks.size, "and is not held")
    }

    private fun testWaveWaitsForItsLastFrame() {
        var now = 100L
        val host = RecordingRippleHost().apply { queueIsFull = true }
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        sampleCenterAlpha(ripple)
        requireHybridEquals(0, host.refresh(), "a wave whose frame waits draws no other")
        host.waitingFrames.removeAt(0).run()
        requireHybridEquals(1, host.refresh(), "a wave whose frame is queued draws the next")

        sampleCenterAlpha(ripple)
        now += PressRipple.LOST_MS - 1
        requireHybridEquals(0, host.refresh(), "a late frame is still waited for")
        now += 1
        requireHybridEquals(1, host.refresh(), "a lost frame does not stop the wave")

        now = 1_000L
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        sampleCenterAlpha(ripple)
        val newest = host.waitingFrames.removeAt(host.waitingFrames.lastIndex)
        host.waitingFrames.forEach { it.run() }
        requireHybridEquals(0, host.refresh(), "an earlier press's frame does not stand for this one's")
        ripple.release()
        now += PressRipple.HOLD_MS
        val drawn = host.invalidateCount
        host.delayedCallbacks.removeAt(0).first.run()
        requireHybridEquals(drawn, host.invalidateCount, "the hold ends behind a frame that waits")
        newest.run()
        requireHybridEquals(1, host.refresh(), "the wave resumes once that frame is queued")

        sampleCenterAlpha(ripple)
        ripple.cancel()
        now += PressRipple.LOST_MS
        requireHybridEquals(0, host.refresh(), "a cancelled wave draws no frame")
    }

    private fun testFastCores() {
        requireHybridEquals(0xC0L, fastCoreMask(List(6) { 452 } + listOf(942, 1024)), "two fast cores of eight")
        requireHybridEquals(0L, fastCoreMask(List(7) { 452 } + 1024), "a single fast core is left to the UI thread")
        requireHybridEquals(0L, fastCoreMask(List(6) { 800 } + listOf(1024, 1024)), "no core is slow")
        requireHybridEquals(0xC0L, fastCoreMask(List(4) { 452 } + listOf(0, 452, 942, 1024)), "a core that is off")
        requireHybridEquals(0L, fastCoreMask(List(8) { 0 }), "the kernel does not say")
    }

    private fun testReducedMotionQuickTapInScrollableList() {
        var now = 200L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { false },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 2000f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        // Touch-down inside a scrollable container defers via tap timeout.
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        requireHybridEquals(0, host.invalidateCount, "scrollable container must defer initial ripple")
        requireHybridEquals(1, host.delayedCallbacks.size, "scrollable container schedules tap-timeout callback")
        // Quick tap releases before tap timeout: reduced motion must still show at least one frame.
        now = 230L
        ripple.release()
        requireHybridEquals(1, host.invalidateCount, "quick tap release starts deferred reduced-motion feedback")
        requireHybridTrue(ripple.isActive) { "reduced-motion quick tap must stay active until painted once" }
        val (activeFirst, alphaFirst) = sampleCenterAlpha(ripple)
        requireHybridTrue(activeFirst && alphaFirst == 26) {
            "reduced-motion quick tap must paint full pressed state layer on its first frame (active=$activeFirst, alpha=$alphaFirst)"
        }
        requireHybridEquals(1, host.animationInvalidateCount, "released reduced-motion frame schedules next-frame clear")
        // The following frame clears cleanly with zero painted pixels and no further animations.
        now = 246L
        val animBeforeClear = host.animationInvalidateCount
        val (activeSecond, alphaSecond) = sampleCenterAlpha(ripple)
        requireHybridTrue(!activeSecond && alphaSecond == 0) {
            "reduced-motion quick tap clears on the frame after painting (active=$activeSecond, alpha=$alphaSecond)"
        }
        requireHybridEquals(animBeforeClear, host.animationInvalidateCount, "cleared reduced-motion ripple stops scheduling frames")

        // Held reduced-motion press outside a scroller paints once without follow-up frames, then clears immediately on release.
        val host2 = RecordingRippleHost()
        val ripple2 = PressRipple(
            host = host2,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { false },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (fitScene, fitBtn) = buildContainerWithButton(contentHeight = 400f)
        val fitHits = hitTestScene(fitScene, 0, { null }, 60f, 30f)
        ripple2.pressNode(fitScene, fitBtn, fitHits, 0xFF000000.toInt(), null)
        val (heldActive, heldAlpha) = sampleCenterAlpha(ripple2)
        requireHybridTrue(heldActive && heldAlpha == 26) { "held reduced-motion press paints full state layer" }
        requireHybridEquals(0, host2.animationInvalidateCount, "held reduced-motion press schedules no animation frames")
        ripple2.release()
        requireHybridTrue(!ripple2.isActive) { "already-painted reduced-motion press clears immediately on release" }
        val (afterReleaseActive, afterReleaseAlpha) = sampleCenterAlpha(ripple2)
        requireHybridTrue(!afterReleaseActive && afterReleaseAlpha == 0) { "released reduced-motion press paints nothing" }
    }

    private fun testNonScrollableContainerImmediateFeedback() {
        var now = 300L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        // A KIND_SCROLL container whose content fits the viewport cannot scroll: pressNode must NOT defer.
        val (fitScene, fitBtn) = buildContainerWithButton(contentHeight = 400f)
        val fitHits = hitTestScene(fitScene, 0, { null }, 60f, 30f)
        requireHybridEquals(2, fitHits.pressableId, "hits button inside non-scrollable container")
        requireHybridEquals(1, fitHits.scrollId, "scrollId is still populated for enclosing KIND_SCROLL")
        ripple.pressNode(fitScene, fitBtn, fitHits, 0xFF000000.toInt(), null)
        requireHybridEquals(0, host.delayedCallbacks.size, "non-scrollable container must not defer by tap timeout")
        requireHybridEquals(1, host.invalidateCount, "non-scrollable container invalidates immediately on touch-down")
        val (fitActive, fitAlpha) = sampleCenterAlpha(ripple)
        requireHybridTrue(fitActive && fitAlpha > 0) {
            "non-scrollable container must paint immediate press feedback (active=$fitActive, alpha=$fitAlpha)"
        }

        // Making the same container actually scrollable defers pressNode by tap timeout.
        val scrollHost = RecordingRippleHost()
        val scrollRipple = PressRipple(
            host = scrollHost,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        fitScene.nodes[1]!!.contentHeight = 2000f
        val scrollHits = hitTestScene(fitScene, 0, { null }, 60f, 30f)
        scrollRipple.pressNode(fitScene, fitBtn, scrollHits, 0xFF000000.toInt(), null)
        requireHybridEquals(1, scrollHost.delayedCallbacks.size, "scrollable container must defer ripple by tap timeout")
        requireHybridEquals(0, scrollHost.invalidateCount, "scrollable container must not invalidate before tap timeout")
        val (_, deferredAlpha) = sampleCenterAlpha(scrollRipple)
        requireHybridEquals(0, deferredAlpha, "deferred ripple paints nothing before tap timeout")
    }

    private fun testContentGrowthBeforeFirstDrawDefersRipple() {
        var now = 400L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        // Touch-down while container content fits viewport: starts immediately without tap timeout.
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        requireHybridEquals(0, host.delayedCallbacks.size, "initially non-scrollable press does not defer")

        // Before the first frame is drawn, content grows so the container can now scroll.
        scene.nodes[1]!!.contentHeight = 2000f
        now = 416L
        val (activeBeforeTimeout, alphaBeforeTimeout) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(activeBeforeTimeout) { "deferred press stays active while waiting for tap timeout" }
        requireHybridEquals(0, alphaBeforeTimeout, "first draw must not flash once container becomes scrollable")
        requireHybridEquals(1, host.delayedCallbacks.size, "first draw defers via remaining tap timeout")
        requireHybridEquals(84L, host.delayedCallbacks[0].second, "tap timeout accounts for elapsed time since down")

        // A swipe cancels the waiting ripple with nothing ever painted.
        ripple.cancel()
        requireHybridTrue(!ripple.isActive) { "cancelled deferred ripple is inactive" }
        requireHybridEquals(0, host.delayedCallbacks.size, "cancel removes deferred callback")
        val (activeAfterCancel, alphaAfterCancel) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(!activeAfterCancel && alphaAfterCancel == 0) { "cancelled ripple paints nothing" }

        // If the user holds past the remaining timeout instead of swiping, the callback starts and draws.
        now = 500L
        val (scene2, btn2) = buildContainerWithButton(contentHeight = 400f)
        val hits2 = hitTestScene(scene2, 0, { null }, 60f, 30f)
        ripple.pressNode(scene2, btn2, hits2, 0xFF000000.toInt(), null)
        scene2.nodes[1]!!.contentHeight = 2000f
        now = 510L
        val (_, alphaHeldWait) = sampleTargetCenterAlpha(ripple, scene2, btn2.id, btn2.generation)
        requireHybridEquals(0, alphaHeldWait, "held press waits for tap timeout after content growth")
        now = 600L
        host.delayedCallbacks.removeAt(0).first.run()
        val (activeAfterTimeout, alphaAfterTimeout) = sampleTargetCenterAlpha(ripple, scene2, btn2.id, btn2.generation)
        requireHybridTrue(activeAfterTimeout && alphaAfterTimeout > 0) {
            "held press draws after tap timeout fires (active=$activeAfterTimeout, alpha=$alphaAfterTimeout)"
        }
    }

    private fun testDisabledTargetBeforeFirstDrawDropsRipple() {
        val now = 700L
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { true },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        requireHybridTrue(ripple.isActive) { "ripple starts active on enabled button" }
        requireHybridTrue(ExactCanvasView.isRippleTargetLive(scene, btn.id, btn.generation)) {
            "enabled button is a live ripple target"
        }

        // An update disables the button before the first frame is drawn.
        btn.flags = btn.flags or FLAG_DISABLED
        requireHybridTrue(!ExactCanvasView.isRippleTargetLive(scene, btn.id, btn.generation)) {
            "disabled button is no longer a live ripple target"
        }
        val (active, alpha) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(!active && alpha == 0) {
            "disabled button must not paint feedback (active=$active, alpha=$alpha)"
        }
        requireHybridTrue(!ripple.isActive) { "disabled button drops active ripple state" }
    }

    private fun testReducedMotionToggleMidRippleTakesEffectAtOnce() {
        var now = 800L
        var animators = true
        val host = RecordingRippleHost()
        val ripple = PressRipple(
            host = host,
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { animators },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        val hits = hitTestScene(scene, 0, { null }, 60f, 30f)
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)

        // Frame 1 with animations enabled paints partial fade-in alpha and schedules next frame.
        val (active0, alpha0) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(active0 && alpha0 in 1..25) {
            "animated first frame paints partial alpha (active=$active0, alpha=$alpha0)"
        }
        requireHybridEquals(1, host.animationInvalidateCount, "animated frame schedules next frame")

        // Turn on reduced motion mid-ripple: next draw settles immediately to full opacity with no further animation.
        animators = false
        now = 816L
        val animBeforeReduced = host.animationInvalidateCount
        val (activeReduced, alphaReduced) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(activeReduced && alphaReduced == 26) {
            "reduced motion toggled mid-ripple settles immediately to full state layer (active=$activeReduced, alpha=$alphaReduced)"
        }
        requireHybridEquals(animBeforeReduced, host.animationInvalidateCount, "reduced motion mid-ripple stops scheduling frames")

        // Releasing clears immediately without fade-out animation.
        ripple.release()
        requireHybridTrue(!ripple.isActive) { "release after mid-ripple reduced motion clears immediately" }
        val (activeAfter, alphaAfter) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(!activeAfter && alphaAfter == 0) { "released reduced-motion ripple paints nothing" }

        // Turning on reduced motion during a release fade-out ends the fade on the next draw without extra frames.
        animators = true
        now = 900L
        ripple.pressNode(scene, btn, hits, 0xFF000000.toInt(), null)
        val (fadeStartActive, fadeStartAlpha) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(fadeStartActive && fadeStartAlpha in 1..25) { "animated press starts before fade-out" }
        ripple.release()
        animators = false
        now = 916L
        val animBeforeFadeStop = host.animationInvalidateCount
        val (fadeStopActive, fadeStopAlpha) = sampleTargetCenterAlpha(ripple, scene, btn.id, btn.generation)
        requireHybridTrue(!fadeStopActive && fadeStopAlpha == 0) {
            "reduced motion toggled during release fade-out ends at once (active=$fadeStopActive, alpha=$fadeStopAlpha)"
        }
        requireHybridEquals(animBeforeFadeStop, host.animationInvalidateCount, "stopped fade-out schedules no further frames")
    }

    private fun testAnimationsEnabledMidPressKeepTheWholeLayer() {
        var now = 800L
        var animators = false
        val ripple = PressRipple(
            host = RecordingRippleHost(),
            density = 1f,
            nowMs = { now },
            animatorsEnabled = { animators },
            tapTimeoutMs = { 100L },
            easeCurve = { it },
        )
        val (scene, btn) = buildContainerWithButton(contentHeight = 400f)
        ripple.pressNode(scene, btn, hitTestScene(scene, 0, { null }, 5f, 5f), 0xFF000000.toInt(), null)
        fun cornerAlpha(): Int {
            val bmp = Bitmap.createBitmap(120, 60, Bitmap.Config.ARGB_8888)
            ripple.drawForTarget(Canvas(bmp), scene, btn.id, btn.generation, 0)
            return (bmp.getPixel(118, 58) ushr 24) and 0xFF
        }
        requireHybridEquals(26, cornerAlpha(), "reduced motion paints the whole layer")
        animators = true
        now = 830L
        ripple.release()
        requireHybridEquals(26, cornerAlpha(), "the layer does not spread a second time")
        now = 830L + 75L
        requireHybridTrue(cornerAlpha() in 1..25) { "the release fades from the lift" }
        now = 830L + 150L
        requireHybridEquals(0, cornerAlpha(), "the fade ends 150 ms after the lift")
        requireHybridTrue(!ripple.isActive) { "the ripple ends with the fade" }
    }

    private fun testButtonCaptionRippleColour() {
        val scene = SceneState()
        val white = 0xFFFFFFFF.toInt()
        val fallbackInk = 0xFF111111.toInt()
        val btn = SceneNode(1).apply {
            kind = KIND_BUTTON
            width = 100f
            height = 44f
            bgColor = 0xFF1D4ED8.toInt()
            flags = FLAG_PRESSABLE
            children = intArrayOf(2)
        }
        // Native button caption text child is unmeasured (width=0, height=0) because button paints it.
        val caption = SceneNode(2).apply {
            parentId = 1
            kind = KIND_TEXT
            text = "Alerts"
            textFlags = 16 // hasTextColor
            textColor = white
            width = 0f
            height = 0f
        }
        scene.nodes[1] = btn
        scene.nodes[2] = caption
        val primitives = CanvasPrimitives(
            1f,
            TextMeasurer(1f),
            ExactVectorRenderer(Resources.getSystem().assets),
            ExactThemeState(),
        )
        requireHybridEquals(
            white,
            primitives.contentColour(scene, btn, fallbackInk),
            "native button ripple must take its unmeasured caption text colour",
        )
        btn.textFlags = 16
        btn.textColor = 0xff1253a9.toInt()
        check(primitives.contentColour(scene, btn, fallbackInk) == white)
        caption.textFlags = 0
        check(primitives.contentColour(scene, btn, fallbackInk) == btn.textColor)
        btn.textFlags = 0
        requireHybridEquals(
            fallbackInk,
            primitives.contentColour(scene, btn, fallbackInk),
            "native button without explicit caption colour uses fallback ink",
        )
    }
}
