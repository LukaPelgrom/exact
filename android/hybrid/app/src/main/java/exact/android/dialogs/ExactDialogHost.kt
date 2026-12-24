package exact.android

import android.animation.ValueAnimator
import android.app.AlertDialog
import android.app.Dialog
import android.content.DialogInterface
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.SystemClock
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import exact.android.images.ImageStore
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.roundToInt

/** Only APKs with dialogs link these entry points. */
internal object DialogNative {
    @JvmStatic external fun resizeSheet(
        handle: Long, node: Int, generation: Int, width: Float, height: Float,
    ): Boolean

    @JvmStatic external fun activateDialogAction(
        handle: Long,
        revision: Long,
        actionNode: Int,
        generation: Int,
        nowMs: Long,
    ): Boolean

    @JvmStatic external fun dismissDialog(
        handle: Long,
        dialogNode: Int,
        generation: Int,
        lightDismiss: Boolean,
        nowMs: Long,
    ): Boolean
}

/**
 * Alerts and action sheets use [AlertDialog] with a list when the actions exceed its
 * button slots. Sheets and popovers each have a [Dialog] with their own [ExactCanvasView]
 * and [ExactFieldHost] for the authored subtree.
 */
internal class ExactDialogHost(
    private val activity: ExactActivity,
    private val scene: SceneState,
    private val measurer: TextMeasurer,
    private val images: ImageStore,
    private val vectors: ExactVectorRenderer,
    private val themeState: ExactThemeState,
    private val owner: OwnerGate,
    private val handleProvider: () -> Long,
    private val nowMsProvider: () -> Long,
    private val onDrainOwner: () -> Unit,
    private val onPress: (Long, Int, Int) -> Unit,
    private val onScrollReport: (ExactCanvasView, Int, Float) -> Unit,
    private val onGestureCommit: (ExactCanvasView, Long, Int, Int, Int, String) -> Unit,
    private val onCreateSheetFieldHost: (FrameLayout, ExactCanvasView?, () -> Boolean) -> ExactFieldHost,
    private val onCreateSheetNativeViewHost: ((FrameLayout, ExactCanvasView) -> NativeViewHostSlot?)? = null,
    private val onSheetLocalScroll: () -> Unit,
    private val onCaptureHostFieldFocus: () -> ExactFieldHost.SavedFieldFocus? = { null },
    private val hostCanvas: () -> ExactCanvasView,
    private val onRestoreHostFocus: (ExactFieldHost.SavedFieldFocus?, Long) -> Unit = { _, _ -> },
    private val onDrainOwnerAndSettle: ((() -> Unit) -> Unit)? = null,
    private val onSurfaceActivityChanged: () -> Unit = {},
) {
    internal data class AlertActionSpec(
        val node: Int,
        val generation: Int,
        val style: Int,
        val enabled: Boolean,
        val title: String,
        val testId: String,
    )

    internal data class DialogSpec(
        val node: Int,
        val generation: Int,
        val kind: Int,
        val commanded: Boolean,
        val closedby: Int,
        val presentation: Int,
        val grabber: Int = GRABBER_AUTO,
        val title: String,
        val detents: String = "",
        val message: String,
        val actions: List<AlertActionSpec>,
    ) {
        val open get() = presentation != 0
        val popover get() = POPOVERS && presentation == 2
        fun syncSheet(state: SheetDetentState): Boolean = state.sync(detents, grabber, closedby != 0)
    }

    private class PreservedRestore(
        val parentDialogId: Int,
        val fieldFocus: ExactFieldHost.SavedFieldFocus?,
        val axFocus: Long,
        val generation: Int = 0,
        val wasAlert: Boolean = false,
        val ownFieldFocus: ExactFieldHost.SavedFieldFocus? = null,
        val ownAxFocus: Long = 0L,
        val ownLiveState: CanvasAccessibility.SavedLiveTrackingState? = null,
        val ownSelectedDetentIndex: Int = 0,
    )

    private class PresentedDialog(
        val dialog: Dialog,
        val isAlert: Boolean,
        var spec: DialogSpec,
        val hasPromptField: Boolean = false,
        val sheetCanvas: ExactCanvasView? = null,
        val sheetCard: SheetCardLayout? = null,
        val sheetBackdrop: FrameLayout? = null,
        val sheetFieldHost: ExactFieldHost? = null,
        val detentState: SheetDetentState? = null,
        val promptFieldFrame: FrameLayout? = null,
        val alertMessageView: TextView? = null,
        val alertAdapter: AlertActionAdapter? = null,
        var restoreParentDialogId: Int = 0,
        var restoreFieldFocus: ExactFieldHost.SavedFieldFocus? = null,
        var restoreAxFocus: Long = 0L,
        var backCallback: OnBackInvokedCallback? = null,
        var backCallbackGen: Int = 0,
        var predictiveBack: SheetPredictiveBackState? = null,
        var predictiveBackTransformed: Boolean = false,
        var lastDimAmount: Float = DEFAULT_SHEET_DIM,
        var cancelRunnable: Runnable? = null,
        var programmaticDismiss: Boolean = false,
        var replacedByRecreation: Boolean = false,
        var lastCardW: Int = -1,
        var lastCardH: Int = -1,
        var lastAvailW: Int = -1,
        var lastAvailH: Int = -1,
        var backdropInsetsApplied: Boolean = false,
        var lastCardGravity: Int = 0,
        var lastSurfaceBg: Int = Int.MIN_VALUE,
        var barInsets: SheetBarInsets = SheetBarInsets(0, 0),
        var lastBars: SheetBars? = null,
        var surfaceLuminance: Float? = null,
        var lastTopRadius: Float = -1f,
        var lastBottomRadius: Float = -1f,
    ) {
        var sheetNativeViewHost: NativeViewHostSlot? = null

        fun destroyNativeViews() {
            if (!EXACT_NATIVE_VIEWS_ENABLED) return
            try {
                sheetNativeViewHost?.onDestroyNativeViewHost()
            } catch (t: Throwable) {
                android.util.Log.w("Exact", "sheet native view destroy failed error=${t::class.java.simpleName}")
            }
        }
    }

    private val specs = HashMap<Int, DialogSpec>(4)
    private val openOrder = ArrayList<Int>(4)
    private val presented = LinkedHashMap<Int, PresentedDialog>(4)
    private var lastDarkMode: Boolean = false
    private var activityActive: Boolean = false
    // Holds the target topmost dialog during `sync()` so lower dialogs re-presented in a stack
    // do not transiently treat themselves as topmost before upper dialogs finish presenting.
    private var syncTargetTopmostId: Int = 0

    fun clear() {
        specs.clear()
        openOrder.clear()
    }

    /** Reset sheet native-view bindings on publication refusal without dismissing unrelated dialogs. */
    fun resetNativeViews() {
        if (!EXACT_NATIVE_VIEWS_ENABLED) return
        for (record in presented.values.toList()) {
            try {
                record.sheetNativeViewHost?.resetAllNativeViews()
            } catch (t: Throwable) {
                android.util.Log.w("Exact", "sheet native view reset failed error=${t::class.java.simpleName}")
            }
        }
    }

    fun isDialogOpen(nodeId: Int): Boolean = specs[nodeId]?.open == true

    fun hasOpenDialog(): Boolean = presented.isNotEmpty() || hasDesiredOpenDialog()

    fun hasDesiredOpenDialog(): Boolean = openOrder.any(::isDialogOpen)

    fun topFields(): ExactFieldHost? = presented[topmostPresentedId()]?.sheetFieldHost
    fun topWindow(): Window? = presented[topmostPresentedId()]?.dialog?.window
    fun topCanvas(): ExactCanvasView? = presented[topmostPresentedId()]?.sheetCanvas

    // Finish the sheets after a reveal has replaced any scroll write in the same scene.
    fun onSceneUpdated() {
        for (held in presented.values) held.sheetCanvas?.onSceneUpdated()
    }

    private fun topmostPresentedId(): Int =
        openOrder.lastOrNull(presented::containsKey) ?: presented.keys.lastOrNull() ?: 0

    private fun restoreFocusAfterDismiss(record: PresentedDialog) {
        if (activity.isFinishing || activity.isDestroyed) return
        if (record.restoreParentDialogId == 0) {
            if (presented.isEmpty() && !hasDesiredOpenDialog()) {
                onRestoreHostFocus(record.restoreFieldFocus, record.restoreAxFocus)
            }
            return
        }
        val parent = presented[record.restoreParentDialogId] ?: return
        if (topmostPresentedId() != record.restoreParentDialogId) return
        parent.sheetFieldHost?.restoreDeferredFocus()
        record.restoreFieldFocus?.let { parent.sheetFieldHost?.restoreFocusIfLive(it) }
        if (record.restoreAxFocus != 0L) {
            parent.sheetCanvas?.restoreAccessibilityTarget(record.restoreAxFocus)
        }
    }

    private fun isTopmostDialog(nodeId: Int): Boolean {
        val topId = if (syncTargetTopmostId != 0) syncTargetTopmostId else topmostPresentedId()
        return topId == nodeId
    }

    fun onActivityActiveChanged(active: Boolean) {
        activityActive = active
        notifySheetSurfaceActivity()
    }

    fun syncAccessibilityTrackingBeforeDelta() {
        topCanvas()?.syncAccessibilityTrackingBeforeDelta()
    }

    private fun notifySheetSurfaceActivity() {
        val topId = topmostPresentedId()
        for ((id, held) in presented) {
            held.sheetCanvas?.onSurfaceActivityChanged(activityActive && id == topId)
        }
    }

    private fun notifyAllSurfaceActivity() {
        notifySheetSurfaceActivity()
        onSurfaceActivityChanged()
    }

    fun layoutFrame() {
        for (held in presented.values) held.sheetCanvas?.layoutFrame()
    }

    fun sheetCanvasFor(node: SceneNode): ExactCanvasView? {
        if (presented.isEmpty()) return null
        var id = node.id
        while (id != 0) {
            presented[id]?.sheetCanvas?.let { return it }
            id = scene.nodes[id]?.parentId ?: return null
        }
        return null
    }

    fun invalidateCanvases() {
        for (held in presented.values) {
            held.sheetCanvas?.invalidate()
        }
    }

    private var pendingThemeRebuild: Boolean = false

    fun onThemeChanged(darkMode: Boolean, syncingDialogs: Boolean) {
        // Insets and local scroll can run before sync rebuilds the alerts.
        lastDarkMode = darkMode
        pendingThemeRebuild = true
        if (syncingDialogs) return
        for ((id, held) in presented) {
            if (held.isAlert) continue
            held.sheetCanvas?.let { cv ->
                cv.isDarkMode = darkMode
                cv.invalidate()
            }
            val spec = specs[id]
            if (spec != null && spec.open) {
                updateSheet(held, spec, darkMode, publication = false)
            }
        }
    }

    private var hostPaused: Boolean = false
    private var awaitingRecoverySync: Boolean = false

    fun onPausePredictiveBack() {
        hostPaused = true
        for (held in presented.values) {
            detachBackHandler(held)
            if (!held.isAlert && (held.predictiveBackTransformed || held.lastDimAmount != DEFAULT_SHEET_DIM)) {
                resetSheetPredictiveBackVisuals(held)
            }
        }
    }

    fun onResumePredictiveBack() {
        hostPaused = false
        if (awaitingRecoverySync || Build.VERSION.SDK_INT < 33) return
        for (held in presented.values) {
            if (held.dialog.isShowing && held.backCallback == null) attachBackHandler(held)
        }
    }

    fun cancelPredictiveBackImmediate() {
        awaitingRecoverySync = true
        for (held in presented.values) {
            detachBackHandler(held)
            if (!held.isAlert && (held.predictiveBackTransformed || held.lastDimAmount != DEFAULT_SHEET_DIM)) {
                resetSheetPredictiveBackVisuals(held)
            }
        }
    }

    private fun chooseAlertAction(record: PresentedDialog, act: AlertActionSpec?) {
        if (presented[record.spec.node] !== record) return
        // Neither a press nor Return blurs the editor, and only a blur commits a `change` draft.
        // The draft can enable the action, so the engine decides after it runs `change`.
        record.sheetFieldHost?.run {
            for ((id, field) in bindings) {
                field.view.clearFocus()
                // A service can set text without focusing the editor.
                if (field.changeDraftDirty) flushChangeDraft(id, field)
            }
        }
        if (act == null) return
        val rev = scene.revision
        owner.execute {
            val h = handleProvider()
            if (h != 0L) {
                DialogNative.activateDialogAction(h, rev, act.node, act.generation, nowMsProvider())
                onDrainOwner()
            }
        }
    }

    private fun dispatchDismissDialog(dialogNode: Int, gen: Int, outsideTarget: Int = 0) {
        owner.execute {
            val h = handleProvider()
            if (h != 0L) {
                if (POPOVERS && outsideTarget != 0) {
                    dismissPopover(h, dialogNode, gen, outsideTarget, nowMsProvider())
                } else {
                    DialogNative.dismissDialog(h, dialogNode, gen, true, nowMsProvider())
                }
                onDrainOwner()
            }
        }
    }

    private fun dispatchDismissDialogWithSettle(
        dialogNode: Int,
        gen: Int,
        onSettled: () -> Unit,
    ) {
        owner.execute {
            val h = handleProvider()
            if (h != 0L) {
                DialogNative.dismissDialog(h, dialogNode, gen, true, nowMsProvider())
            }
            val settle = onDrainOwnerAndSettle
            if (settle != null) {
                settle(onSettled)
            } else {
                if (h != 0L) onDrainOwner()
                activity.postOwnerResult {
                    if (!activity.isFinishing && !activity.isDestroyed) onSettled()
                }
            }
        }
    }

    private fun invalidateSheetsForStacking() {
        for (held in presented.values) {
            if (!held.isAlert) {
                held.cancelRunnable?.let { held.sheetCard?.removeCallbacks(it) }
                held.cancelRunnable = null
                held.predictiveBack?.invalidateActiveSwipe()
                resetSheetPredictiveBackVisuals(held)
            }
        }
    }

    private fun applySheetPredictiveBackFrame(record: PresentedDialog) {
        val card = record.sheetCard ?: return
        val pb = record.predictiveBack
        if (pb == null || !pb.isActive) {
            resetSheetPredictiveBackVisuals(record)
            return
        }
        val density = activity.resources.displayMetrics.density
        val w = if (card.width > 0) card.width.toFloat() else record.lastCardW.coerceAtLeast(1).toFloat()
        val frame = computeSheetPredictiveBackFrame(
            rawProgress = pb.progress,
            swipeEdge = pb.swipeEdge,
            cardWidthPx = w,
            cardHeightPx = card.frameHeightPx().toFloat(),
            navigationInsetPx = card.paddingBottom,
            density = density,
            centered = record.spec.kind == 3,
            popover = record.spec.popover,
        )
        card.pivotX = frame.pivotXPx
        card.pivotY = frame.pivotYPx
        card.scaleX = frame.scaleX
        card.scaleY = frame.scaleY
        card.translationX = frame.txPx
        card.translationY = frame.tyPx
        record.predictiveBackTransformed = true
        if (!record.spec.popover && record.dialog.isShowing && abs(frame.dimAmount - record.lastDimAmount) >= 0.015f) {
            record.lastDimAmount = frame.dimAmount
            record.dialog.window?.setDimAmount(frame.dimAmount)
        }
    }

    private fun resetSheetPredictiveBackVisuals(record: PresentedDialog) {
        val card = record.sheetCard
        if (card != null &&
            (record.predictiveBackTransformed || card.translationX != 0f || card.translationY != 0f || card.scaleX != 1f || card.scaleY != 1f)
        ) {
            card.translationX = 0f
            card.translationY = 0f
            card.scaleX = 1f
            card.scaleY = 1f
            card.resetPivot()
        }
        record.predictiveBackTransformed = false
        if (!record.isAlert && record.dialog.isShowing && record.lastDimAmount != DEFAULT_SHEET_DIM) {
            record.lastDimAmount = DEFAULT_SHEET_DIM
            record.dialog.window?.setDimAmount(DEFAULT_SHEET_DIM)
        }
    }

    private fun resetSheetPredictiveBack(record: PresentedDialog) {
        record.cancelRunnable?.let { record.sheetCard?.removeCallbacks(it) }
        record.cancelRunnable = null
        val pb = record.predictiveBack
        val wasActive = pb?.isActive == true
        pb?.resetImmediate()
        if (wasActive || record.predictiveBackTransformed) {
            resetSheetPredictiveBackVisuals(record)
        }
    }

    private fun startSheetCancelSettle(record: PresentedDialog) {
        val card = record.sheetCard
        val pb = record.predictiveBack
        if (card == null || pb == null) {
            pb?.resetImmediate()
            return
        }
        record.cancelRunnable?.let { card.removeCallbacks(it) }
        val runnable = object : Runnable {
            override fun run() {
                if (presented[record.spec.node] !== record || !card.isAttachedToWindow) {
                    record.cancelRunnable = null
                    pb.resetImmediate()
                    return
                }
                val more = pb.stepCancel(SystemClock.uptimeMillis())
                applySheetPredictiveBackFrame(record)
                if (more) {
                    card.postOnAnimation(this)
                } else {
                    record.cancelRunnable = null
                }
            }
        }
        record.cancelRunnable = runnable
        card.postOnAnimation(runnable)
    }

    /** Parse optional trailing `EXDG` dialog block emitted by `android/hybrid/src/dialogs.rs`. */
    fun applyTail(buf: ByteBuffer) {
        val decoded = decodeTail(buf) ?: return
        specs.clear()
        openOrder.clear()
        for (row in decoded.first) {
            specs[row.node] = row
        }
        openOrder.addAll(decoded.second)
    }

    fun sync(darkMode: Boolean, commands: ByteBuffer?) {
        awaitingRecoverySync = false
        val themeChanged = pendingThemeRebuild || darkMode != lastDarkMode
        pendingThemeRebuild = false
        lastDarkMode = darkMode
        if (activity.isFinishing || activity.isDestroyed) {
            dismissAll()
            return
        }
        val desiredOrder = openOrder.filterTo(ArrayList(openOrder.size), ::isDialogOpen)
        val desiredSet = desiredOrder.toHashSet()

        for (held in ArrayList(presented.values)) {
            if (held.spec.node in desiredSet) continue
            // Android posts onDismiss after this batch has already cleared the field.
            if (FIELD_COMMANDS && activityActive &&
                commands?.blursField(
                    held.restoreParentDialogId, desiredOrder.lastOrNull() ?: 0, held.restoreFieldFocus?.nodeId ?: 0
                ) == true
            ) held.restoreFieldFocus = null
            dismissProgrammatically(held.spec.node)
        }

        // Preserve modal stack z-order: if any dialog at index `k` needs recreation (generation,
        // kind, theme, prompt-field presence, or alert shape changed), dismiss `k` and every dialog
        // above `k` so re-showing in `desiredOrder` restores exact bottom-to-top stacking.
        var rebuildFrom = desiredOrder.size
        for (i in desiredOrder.indices) {
            val id = desiredOrder[i]
            val spec = specs[id] ?: continue
            val held = presented[id]
            if (held == null) {
                rebuildFrom = minOf(rebuildFrom, i)
                break
            }
            val promptField = isNativeAlert(spec.kind) && hasEditableDescendant(spec.node)
            val keep = held.spec.generation == spec.generation &&
                held.spec.kind == spec.kind && held.spec.popover == spec.popover &&
                (!held.isAlert || (!themeChanged && held.hasPromptField == promptField && sameAlertShape(held.spec, spec)))
            if (!keep) {
                rebuildFrom = minOf(rebuildFrom, i)
                break
            }
        }
        var preservedRestore: HashMap<Int, PreservedRestore>? = null
        if (rebuildFrom < desiredOrder.size) {
            preservedRestore = HashMap(desiredOrder.size - rebuildFrom)
            for (i in desiredOrder.size - 1 downTo rebuildFrom) {
                val rid = desiredOrder[i]
                presented[rid]?.let { old ->
                    old.replacedByRecreation = true
                    preservedRestore[rid] = PreservedRestore(
                        parentDialogId = old.restoreParentDialogId,
                        fieldFocus = old.restoreFieldFocus,
                        axFocus = old.restoreAxFocus,
                        generation = old.spec.generation,
                        wasAlert = old.isAlert,
                        ownFieldFocus = old.sheetFieldHost?.focusedField(),
                        ownAxFocus = old.sheetCanvas?.focusedAccessibilityTarget() ?: 0L,
                        ownLiveState = old.sheetCanvas?.exportAccessibilityLiveState(),
                        ownSelectedDetentIndex = old.detentState?.selectedIndex ?: 0,
                    )
                }
                dismissProgrammatically(rid)
            }
        }

        syncTargetTopmostId = desiredOrder.lastOrNull() ?: 0
        try {
            for (id in desiredOrder) {
                val spec = specs[id] ?: continue
                val held = presented[id]
                if (held == null) {
                    present(spec, darkMode, preservedRestore?.get(id))
                } else {
                    held.spec = spec
                    if (held.isAlert) {
                        updateAlert(held, spec, darkMode)
                    } else {
                        held.sheetCanvas?.applyAuthoredScroll()
                        updateSheet(held, spec, darkMode)
                    }
                    if (!hostPaused && held.dialog.isShowing && held.backCallback == null) {
                        attachBackHandler(held)
                    }
                }
            }
        } catch (t: Throwable) {
            if (EXACT_NATIVE_VIEWS_ENABLED) dismissAll()
            throw t
        } finally {
            syncTargetTopmostId = 0
        }
        notifyAllSurfaceActivity()
    }

    fun onDestroy() {
        dismissAll()
    }

    private fun isNativeAlert(kind: Int): Boolean = kind == 0 || kind == 2

    private fun hasEditableDescendant(dialogNodeId: Int): Boolean {
        if (scene.editableIds.isEmpty()) return false
        for (eid in scene.editableIds) {
            var cur = eid
            var depth = 0
            while (cur != 0 && depth < MAX_SCENE_DEPTH) {
                if (cur == dialogNodeId) return true
                val node = scene.nodes[cur] ?: break
                if (cur != eid && node.isDialogRoot) break
                cur = node.parentId
                depth++
            }
        }
        return false
    }

    private fun alertUsesList(spec: DialogSpec): Boolean =
        spec.actions.size > 3 || (spec.actions.size == 3 && spec.actions.none { it.style == 1 })

    private fun sameAlertShape(a: DialogSpec, b: DialogSpec): Boolean {
        if (a.kind != b.kind || a.closedby != b.closedby) return false
        if (a.title.isNotEmpty() != b.title.isNotEmpty()) return false
        if (a.message.isNotEmpty() != b.message.isNotEmpty()) return false
        val aList = alertUsesList(a)
        val bList = alertUsesList(b)
        if (aList != bList) return false
        if (aList) return true
        if (a.actions.size != b.actions.size) return false
        for (i in a.actions.indices) {
            val x = a.actions[i]
            val y = b.actions[i]
            if (x.node != y.node || x.generation != y.generation || x.style != y.style ||
                x.title != y.title || x.testId != y.testId
            ) {
                return false
            }
        }
        return true
    }

    private fun present(spec: DialogSpec, darkMode: Boolean, preserved: PreservedRestore? = null) {
        invalidateSheetsForStacking()
        if (isNativeAlert(spec.kind)) {
            presentAlert(spec, darkMode, preserved)
        } else {
            presentSheet(spec, darkMode, preserved)
        }
    }

    private fun resolveRestoreTarget(preserved: PreservedRestore?): PreservedRestore {
        val parentDialogId = topmostPresentedId()
        if (preserved != null && preserved.parentDialogId == parentDialogId) {
            return preserved
        }
        val parentDialog = if (parentDialogId != 0) presented[parentDialogId] else null
        val restoreField = if (parentDialog != null) {
            parentDialog.sheetFieldHost?.focusedField()
        } else {
            onCaptureHostFieldFocus()
        }
        val restoreAx = if (parentDialog != null) {
            parentDialog.sheetCanvas?.focusedAccessibilityTarget() ?: 0L
        } else {
            hostCanvas().focusedAccessibilityTarget()
        }
        return PreservedRestore(parentDialogId, restoreField, restoreAx)
    }

    private fun attachBackAndShowListeners(dialog: Dialog, record: PresentedDialog) {
        dialog.setOnKeyListener { _, keyCode, event ->
            if (keyCode == KeyEvent.KEYCODE_BACK) {
                if (event.action == KeyEvent.ACTION_UP &&
                    !event.isCanceled &&
                    event.repeatCount == 0 &&
                    !hostPaused &&
                    !awaitingRecoverySync &&
                    presented[record.spec.node] === record
                ) {
                    if (record.spec.closedby != 0 &&
                        record.predictiveBack?.phase != SheetPredictiveBackState.Phase.COMMITTING
                    ) {
                        dispatchDismissDialog(record.spec.node, record.spec.generation)
                    }
                }
                true
            } else {
                false
            }
        }
        // Register API 33+ OnBackInvokedCallback inside OnShowListener (after Dialog.onStart) so
        // it sits LIFO-top over Android's default dialog back callback. API 34+ sheets and centered
        // modals use OnBackAnimationCallback for interactive Predictive Back previews.
        dialog.setOnShowListener {
            if (Build.VERSION.SDK_INT >= 33 && presented[record.spec.node] === record) {
                attachBackHandler(record)
            }
            if (presented[record.spec.node] === record) {
                notifyAllSurfaceActivity()
            }
        }
    }

    private fun attachBackHandler(record: PresentedDialog) {
        if (hostPaused || awaitingRecoverySync || Build.VERSION.SDK_INT < 33) return
        if (record.backCallback != null || presented[record.spec.node] !== record || !specs.containsKey(record.spec.node)) return
        val dialog = record.dialog
        val gen = ++record.backCallbackGen
        val cb: OnBackInvokedCallback = if (!record.isAlert && record.sheetCard != null && Build.VERSION.SDK_INT >= 34) {
                    val pb = record.predictiveBack ?: SheetPredictiveBackState().also { record.predictiveBack = it }
                    Api34SheetBackCallback.create(
                        onStarted = { edge, _ ->
                            if (record.backCallbackGen != gen || presented[record.spec.node] !== record) return@create
                            val isTopmost = topmostPresentedId() == record.spec.node
                            if (isTopmost && pb.phase != SheetPredictiveBackState.Phase.COMMITTING) {
                                record.cancelRunnable?.let { record.sheetCard.removeCallbacks(it) }
                                record.cancelRunnable = null
                            }
                            val dismissable = isTopmost && record.spec.closedby != 0
                            if (pb.startOnCanvas(record.sheetCanvas, edge, !ValueAnimator.areAnimatorsEnabled(), dismissable)) {
                                applySheetPredictiveBackFrame(record)
                            } else if (!pb.isActive) {
                                resetSheetPredictiveBackVisuals(record)
                            }
                        },
                        onProgressed = { progress, edge, _ ->
                            if (record.backCallbackGen != gen || presented[record.spec.node] !== record || topmostPresentedId() != record.spec.node) return@create
                            if (pb.onProgressed(progress, edge)) applySheetPredictiveBackFrame(record)
                        },
                        onCancelled = {
                            if (record.backCallbackGen != gen || presented[record.spec.node] !== record) return@create
                            if (pb.onCancelled(SystemClock.uptimeMillis())) {
                                startSheetCancelSettle(record)
                            } else if (!pb.isActive) {
                                resetSheetPredictiveBack(record)
                            }
                        },
                        onInvoked = {
                            if (record.backCallbackGen != gen || presented[record.spec.node] !== record) return@create
                            if (topmostPresentedId() != record.spec.node || record.spec.closedby == 0) {
                                resetSheetPredictiveBack(record)
                                return@create
                            }
                            val token = pb.invokeOnCanvas(record.sheetCanvas)
                            if (token == 0L) {
                                if (!pb.isActive) resetSheetPredictiveBackVisuals(record)
                                return@create
                            }
                            record.cancelRunnable?.let { record.sheetCard.removeCallbacks(it) }
                            val safety = Runnable {
                                if (presented[record.spec.node] === record && pb.onCommitTimeout(token)) {
                                    record.cancelRunnable = null
                                    resetSheetPredictiveBackVisuals(record)
                                }
                            }
                            record.cancelRunnable = safety
                            record.sheetCard.postDelayed(safety, SHEET_COMMIT_SAFETY_TIMEOUT_MS)
                            dispatchDismissDialogWithSettle(record.spec.node, record.spec.generation) {
                                if (presented[record.spec.node] !== record) return@dispatchDismissDialogWithSettle
                                if (record.cancelRunnable === safety) {
                                    record.sheetCard.removeCallbacks(safety)
                                    record.cancelRunnable = null
                                }
                                if (pb.onDismissRefused(token, SystemClock.uptimeMillis())) {
                                    startSheetCancelSettle(record)
                                } else if (!pb.isActive) {
                                    resetSheetPredictiveBackVisuals(record)
                                }
                            }
                        },
                    )
                } else {
                    OnBackInvokedCallback {
                        if (record.backCallbackGen == gen && presented[record.spec.node] === record &&
                            topmostPresentedId() == record.spec.node && record.spec.closedby != 0
                        ) dispatchDismissDialog(record.spec.node, record.spec.generation)
                    }
                }
        try {
            dialog.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, cb)
            record.backCallback = cb
        } catch (e: Throwable) {
            record.backCallback = null
            android.util.Log.w("Exact", "dialog back callback registration failed", e)
        }
    }

    private fun detachBackHandler(record: PresentedDialog) {
        record.backCallbackGen++
        record.cancelRunnable?.let { record.sheetCard?.removeCallbacks(it) }
        record.cancelRunnable = null
        record.predictiveBack?.resetImmediate()
        if (Build.VERSION.SDK_INT >= 33) {
            record.backCallback?.let { cb ->
                record.backCallback = null
                try {
                    record.dialog.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(cb)
                } catch (_: Throwable) {
                }
            }
        }
    }

    private fun installOutsideTouchInterceptor(dialog: Dialog, record: PresentedDialog) {
        val win = dialog.window ?: return
        val base = win.callback ?: return
        win.callback = object : Window.Callback by base {
            override fun dispatchTouchEvent(event: MotionEvent): Boolean {
                val spec = record.spec
                if (presented[spec.node] === record && spec.closedby == 2 &&
                    record.predictiveBack?.phase != SheetPredictiveBackState.Phase.COMMITTING
                ) {
                    if (POPOVERS && spec.popover && event.actionMasked == MotionEvent.ACTION_OUTSIDE) {
                        val parent = presented[record.restoreParentDialogId]?.sheetCanvas ?: hostCanvas()
                        dispatchDismissDialog(spec.node, spec.generation, parent.outsidePressTarget(event))
                        return true
                    }
                    // Intercept a modal alert's outside tap before Android cancels it.
                    if (record.isAlert && event.actionMasked == MotionEvent.ACTION_DOWN &&
                        (event.x < 0 || event.y < 0 || event.x > win.decorView.width || event.y > win.decorView.height)
                    ) {
                        dispatchDismissDialog(spec.node, spec.generation)
                        return true
                    }
                }
                return base.dispatchTouchEvent(event)
            }
        }
    }

    private fun presentAlert(spec: DialogSpec, darkMode: Boolean, preserved: PreservedRestore? = null) {
        val density = activity.resources.displayMetrics.density
        val theme = if (darkMode) {
            android.R.style.Theme_DeviceDefault_Dialog_Alert
        } else {
            android.R.style.Theme_DeviceDefault_Light_Dialog_Alert
        }
        val builder = AlertDialog.Builder(activity, theme)
        if (spec.title.isNotEmpty()) builder.setTitle(spec.title)
        // We intercept Back and outside-touch ourselves so `cancel` + `preventDefault()` never
        // auto-dismisses the Android dialog before Rust decides.
        builder.setCancelable(false)

        val useList = alertUsesList(spec)
        val hasPromptField = hasEditableDescendant(spec.node)
        var messageView: TextView? = null
        var adapter: AlertActionAdapter? = null
        var promptFieldFrame: FrameLayout? = null
        var promptFields: ExactFieldHost? = null
        var recordRef: PresentedDialog? = null

        if (useList || hasPromptField) {
            val container = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                val padH = (20 * density).roundToInt()
                val padTop = (8 * density).roundToInt()
                setPadding(padH, padTop, padH, padTop)
            }
            if (spec.message.isNotEmpty()) {
                val tv = TextView(activity).apply {
                    text = spec.message
                    textSize = 15f
                    setPadding(0, 0, 0, (12 * density).roundToInt())
                }
                messageView = tv
                container.addView(
                    tv,
                    LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ),
                )
            }
            if (hasPromptField) {
                val fieldFrame = FrameLayout(activity)
                val fh = onCreateSheetFieldHost(fieldFrame, null) {
                    activityActive && recordRef != null && presented[spec.node] === recordRef && isTopmostDialog(spec.node)
                }
                promptFieldFrame = fieldFrame
                promptFields = fh
                val hPx = ceil(fh.promptStackHeightDp(spec.node) * density)
                    .toInt()
                    .coerceIn((48 * density).roundToInt(), (240 * density).roundToInt())
                container.addView(
                    fieldFrame,
                    LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, hPx),
                )
            }
            if (useList) {
                adapter = AlertActionAdapter(activity, activity.packageName) { act ->
                    recordRef?.let { chooseAlertAction(it, act) }
                }
                adapter.replaceAll(spec.actions)
                val listView = ListView(activity).apply {
                    this.adapter = adapter
                }
                container.addView(
                    listView,
                    LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ),
                )
            }
            builder.setView(container)
        } else if (spec.message.isNotEmpty()) {
            builder.setMessage(spec.message)
        }

        if (!useList) {
            val (cancelAction, regular) = spec.buttons()
            // Pass null listeners to AlertDialog.Builder and bind non-dismissing click listeners
            // on `dialog.getButton(which)` after `show()` so Rust controls alert dismissal and a
            // stale/refused activation never closes the dialog or wipes prompt input.
            if (cancelAction != null) {
                builder.setNegativeButton(cancelAction.title, null)
            }
            regular.getOrNull(0)?.let { act ->
                builder.setPositiveButton(act.title, null)
            }
            regular.getOrNull(1)?.let { act ->
                builder.setNeutralButton(act.title, null)
            }
        }

        val restore = resolveRestoreTarget(preserved)
        val dialog = builder.create()
        dialog.setCanceledOnTouchOutside(false)
        val record = PresentedDialog(
            dialog = dialog,
            isAlert = true,
            spec = spec,
            hasPromptField = hasPromptField,
            sheetFieldHost = promptFields,
            promptFieldFrame = promptFieldFrame,
            alertMessageView = messageView,
            alertAdapter = adapter,
            restoreParentDialogId = restore.parentDialogId,
            restoreFieldFocus = restore.fieldFocus,
            restoreAxFocus = restore.axFocus,
        )
        recordRef = record
        // Return presses the first action that is not destructive (LLP 1115 D6).
        promptFields?.onPromptReturn = {
            chooseAlertAction(record, record.spec.actions.firstOrNull { it.style == 0 })
        }
        installAlertListeners(dialog, record)
        presented[spec.node] = record
        // AlertDialog checks for text editors once, when show installs the content.
        promptFields?.syncPromptDialogFields(spec.node, darkMode)
        dialog.show()
        installOutsideTouchInterceptor(dialog, record)
        if (!useList) bindAlertButtons(dialog, record)
        if (preserved != null && preserved.generation == spec.generation) {
            preserved.ownFieldFocus?.let { promptFields?.restoreFocusIfLive(it) }
        }
    }

    private fun installAlertListeners(dialog: AlertDialog, record: PresentedDialog) {
        attachBackAndShowListeners(dialog, record)
        dialog.setOnCancelListener {
            if (!record.programmaticDismiss && presented[record.spec.node] === record) {
                dispatchDismissDialog(record.spec.node, record.spec.generation)
            }
        }
        dialog.setOnDismissListener {
            detachBackHandler(record)
            record.sheetFieldHost?.destroy()
            record.sheetCanvas?.destroyGestures()
            if (presented[record.spec.node] === record) {
                presented.remove(record.spec.node)
            }
            notifyAllSurfaceActivity()
            if (!record.replacedByRecreation) {
                restoreFocusAfterDismiss(record)
            }
        }
    }

    private fun updateAlert(record: PresentedDialog, spec: DialogSpec, darkMode: Boolean) {
        val dialog = record.dialog as AlertDialog
        dialog.setTitle(spec.title)
        if (record.alertMessageView != null) {
            record.alertMessageView.text = spec.message
            record.alertMessageView.visibility = if (spec.message.isNotEmpty()) View.VISIBLE else View.GONE
        } else if (spec.message.isNotEmpty()) {
            dialog.setMessage(spec.message)
        }
        record.sheetFieldHost?.let { fh ->
            fh.syncPromptDialogFields(spec.node, darkMode)
            record.promptFieldFrame?.let { frame ->
                val density = activity.resources.displayMetrics.density
                val hPx = ceil(fh.promptStackHeightDp(spec.node) * density)
                    .toInt()
                    .coerceIn((48 * density).roundToInt(), (240 * density).roundToInt())
                val lp = frame.layoutParams
                if (lp != null && lp.height != hPx) {
                    lp.height = hPx
                    frame.layoutParams = lp
                }
            }
        }
        if (record.alertAdapter != null) {
            record.alertAdapter.replaceAll(spec.actions)
            return
        }
        bindAlertButtons(dialog, record)
    }

    private fun DialogSpec.buttons(): Pair<AlertActionSpec?, List<AlertActionSpec>> {
        val cancel = actions.firstOrNull { it.style == 1 }
        return cancel to if (cancel == null) actions else actions - cancel
    }

    private fun bindAlertButtons(dialog: AlertDialog, record: PresentedDialog) {
        val (cancelAction, regular) = record.spec.buttons()
        bindAlertButton(dialog, record, DialogInterface.BUTTON_NEGATIVE, cancelAction)
        bindAlertButton(dialog, record, DialogInterface.BUTTON_POSITIVE, regular.getOrNull(0))
        bindAlertButton(dialog, record, DialogInterface.BUTTON_NEUTRAL, regular.getOrNull(1))
    }

    private fun bindAlertButton(
        dialog: AlertDialog,
        record: PresentedDialog,
        which: Int,
        spec: AlertActionSpec?,
    ) {
        val btn = dialog.getButton(which) ?: return
        if (spec == null) return
        btn.isEnabled = spec.enabled
        btn.alpha = if (spec.enabled) 1f else 0.38f
        if (spec.style == 2) {
            btn.setTextColor(destructiveButtonColorStateList())
        }
        btn.setOnClickListener {
            chooseAlertAction(record, spec)
        }
        if (spec.testId.isNotEmpty()) {
            val tid = spec.testId
            btn.accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(
                    host: View,
                    info: android.view.accessibility.AccessibilityNodeInfo,
                ) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.viewIdResourceName = "${activity.packageName}:id/$tid"
                }
            }
        } else {
            btn.accessibilityDelegate = null
        }
    }

    private fun resolveSheetAvailSize(backdrop: FrameLayout?, insetsApplied: Boolean): Pair<Int, Int> {
        val dm = activity.resources.displayMetrics
        val host = readHostSheetBoundsAndInsets(activity, backdrop, insetsApplied)
        val availW = resolveSheetAvailableWidthPx(
            backdropWidthPx = backdrop?.width ?: 0,
            backdropPaddingLeftPx = backdrop?.paddingLeft ?: 0,
            backdropPaddingRightPx = backdrop?.paddingRight ?: 0,
            hostWidthPx = host[0],
            hostInsetLeftPx = host[2],
            hostInsetRightPx = host[4],
            displayWidthPx = dm.widthPixels,
        )
        val availH = resolveSheetAvailableHeightPx(
            backdropHeightPx = backdrop?.height ?: 0,
            backdropPaddingTopPx = backdrop?.paddingTop ?: 0,
            backdropPaddingBottomPx = backdrop?.paddingBottom ?: 0,
            hostHeightPx = host[1],
            hostInsetTopPx = host[3],
            hostInsetBottomPx = host[5],
            displayHeightPx = dm.heightPixels,
        )
        return availW to availH
    }

    private fun applySheetCardHeight(record: PresentedDialog, hPx: Int) {
        val card = record.sheetCard ?: return
        val clamped = hPx.coerceAtLeast(1)
        if (clamped == record.lastCardH) return
        val lp = (card.layoutParams as? FrameLayout.LayoutParams) ?: return
        lp.setSheetHeight(clamped, card.paddingBottom)
        card.layoutParams = lp
        record.lastCardH = clamped
    }

    private fun presentSheet(spec: DialogSpec, darkMode: Boolean, preserved: PreservedRestore? = null) {
        val density = activity.resources.displayMetrics.density
        val dialog = Dialog(activity)
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE)
        dialog.setCancelable(false)
        dialog.setCanceledOnTouchOutside(false)

        val backdrop = FrameLayout(activity).apply {
            if (spec.kind == 1) clipToPadding = false
        }
        val detentState = if (spec.kind == 1) SheetDetentState() else null
        var recordRef: PresentedDialog? = null
        // Layout and inset changes update this height before the next drag sample.
        val availableHeight = { recordRef?.lastAvailH ?: 1 }
        val card = SheetCardLayout(
            context = activity,
            detentState = detentState,
            canDrag = {
                recordRef != null && presented[spec.node] === recordRef && detentState?.canDrag == true
            },
            canDismiss = {
                val r = recordRef
                r != null && presented[spec.node] === r && detentState?.canDismiss == true &&
                    r.predictiveBack?.phase != SheetPredictiveBackState.Phase.COMMITTING
            },
            isBlockedByPredictiveBack = { recordRef?.predictiveBack?.blocksInteraction == true },
            resolveStopsPx = {
                val n = scene.nodes[spec.node]
                detentState?.resolveStopsPx(n?.height ?: 0f, availableHeight(), density) ?: IntArray(0)
            },
            availableHeightPx = availableHeight,
            onApplyHeightPx = { hPx -> recordRef?.let { applySheetCardHeight(it, hPx) } },
            onDragDismiss = {
                val r = recordRef
                if (r != null && presented[spec.node] === r) {
                    dispatchDismissDialogWithSettle(r.spec.node, r.spec.generation) {
                        if (presented[spec.node] === r) {
                            r.sheetCard?.animateToSelectedDetent()
                        }
                    }
                }
            },
        )
        card.clipToOutline = true
        lateinit var sheetCanvas: ExactCanvasView
        lateinit var sheetFields: ExactFieldHost
        val isOwnSurfaceActive: () -> Boolean = {
            activityActive && recordRef != null && presented[spec.node] === recordRef && isTopmostDialog(spec.node)
        }
        val recreatedSameSheet = preserved != null && !preserved.wasAlert && preserved.generation == spec.generation
        var sheetNativeViews: NativeViewHostSlot? = null
        sheetCanvas = ExactCanvasView(
            context = activity,
            scene = scene,
            measurer = measurer,
            images = images,
            vectors = vectors,
            themeState = themeState,
            onPress = onPress,
            onScrollReport = { nodeId, offset -> onScrollReport(sheetCanvas, nodeId, offset) },
            onGestureCommit = { rev, node, gen, wireKind, payload ->
                onGestureCommit(sheetCanvas, rev, node, gen, wireKind, payload)
            },
            onLocalScroll = {
                sheetFields.sync(lastDarkMode)
                if (EXACT_NATIVE_VIEWS_ENABLED) sheetNativeViews?.syncNativeViewHost()
                onSheetLocalScroll()
            },
        ).apply {
            isDarkMode = darkMode
            renderRootOverride = spec.node
            if (recreatedSameSheet) {
                importAccessibilityLiveState(preserved!!.ownLiveState)
            } else {
                enableImmediateLiveAnnouncements()
            }
            isAnnouncementSurfaceActive = isOwnSurfaceActive
        }
        sheetFields = onCreateSheetFieldHost(card.content, sheetCanvas, isOwnSurfaceActive)

        val restore = resolveRestoreTarget(preserved)
        val record = PresentedDialog(
            dialog = dialog,
            isAlert = false,
            spec = spec,
            sheetCanvas = sheetCanvas,
            sheetCard = card,
            sheetBackdrop = backdrop.takeUnless { spec.popover },
            sheetFieldHost = sheetFields,
            detentState = detentState,
            restoreParentDialogId = restore.parentDialogId,
            restoreFieldFocus = restore.fieldFocus,
            restoreAxFocus = restore.axFocus,
        )
        recordRef = record
        record.sheetBackdrop?.setOnApplyWindowInsetsListener { v, insets ->
            val sys = insets.sheetInsets()
            v.setPadding(sys.left, sys.top, sys.right, sys.bottom)
            // On API 29 the decor consumes stable insets before dispatch to the backdrop.
            val bars = if (Build.VERSION.SDK_INT < 30) v.rootWindowInsets ?: insets else insets
            val extension = bars.sheetNavigationExtension(sys.bottom)
            @Suppress("DEPRECATION")
            val taps = bars.tappableElementInsets
            record.barInsets = SheetBarInsets(
                extension, taps.bottom, minOf(sys.left, taps.left), minOf(sys.right, taps.right),
            )
            if (spec.kind == 1) {
                card.setPadding(0, 0, 0, extension)
            }
            record.backdropInsetsApplied = true
            if (presented[record.spec.node] === record) {
                updateSheet(record, record.spec, lastDarkMode, density, publication = false)
            }
            insets
        }
        record.sheetBackdrop?.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            if (presented[record.spec.node] !== record) return@addOnLayoutChangeListener
            val (availW, availH) = resolveSheetAvailSize(backdrop, record.backdropInsetsApplied)
            detentState?.reportSize(availW, availH, sheetCanvas.height) { width, height ->
                owner.execute {
                    val h = handleProvider()
                    if (h == 0L) return@execute
                    if (DialogNative.resizeSheet(h, spec.node, spec.generation, width / density, height / density)) {
                        onDrainOwner()
                    }
                }
            }
            if (shouldResyncSheetAfterLayout(availW, availH, record.lastAvailW, record.lastAvailH)) {
                backdrop.post {
                    if (presented[record.spec.node] === record) {
                        val (w, h) = resolveSheetAvailSize(backdrop, record.backdropInsetsApplied)
                        if (shouldResyncSheetAfterLayout(w, h, record.lastAvailW, record.lastAvailH)) {
                            updateSheet(record, record.spec, lastDarkMode, density, publication = false)
                        }
                    }
                }
            }
        }
        card.mountCanvas(sheetCanvas, restoring = recreatedSameSheet)
        backdrop.addView(card)
        dialog.setContentView(
            backdrop,
            ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        dialog.window?.let { win ->
            win.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            if (POPOVERS && spec.popover) {
                // Android delivers the original gesture to the window below the card.
                win.clearFlags(WindowManager.LayoutParams.FLAG_DIM_BEHIND)
                win.addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH)
                installOutsideTouchInterceptor(dialog, record)
                return@let
            }
            win.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            win.attributes = win.attributes.apply { configureSheet(Build.VERSION.SDK_INT) }
            win.applyEdgeToEdge(Color.TRANSPARENT)
            // Three-button navigation can still tint the bar from the dialog theme.
            @Suppress("DEPRECATION")
            if (Build.VERSION.SDK_INT >= 35) win.navigationBarColor = Color.TRANSPARENT
            win.setDimAmount(DEFAULT_SHEET_DIM)
        }
        record.sheetBackdrop?.setOnClickListener {
            if (presented[record.spec.node] === record &&
                record.spec.closedby == 2 &&
                record.predictiveBack?.phase != SheetPredictiveBackState.Phase.COMMITTING
            ) {
                dispatchDismissDialog(record.spec.node, record.spec.generation)
            }
        }
        attachBackAndShowListeners(dialog, record)
        dialog.setOnCancelListener {
            if (!record.programmaticDismiss && presented[record.spec.node] === record) {
                dispatchDismissDialog(record.spec.node, record.spec.generation)
            }
        }
        dialog.setOnDismissListener {
            detachBackHandler(record)
            card.cancelDetentAnimation()
            record.destroyNativeViews()
            sheetFields.destroy()
            sheetCanvas.destroyGestures()
            if (presented[record.spec.node] === record) {
                presented.remove(record.spec.node)
            }
            notifyAllSurfaceActivity()
            if (!record.replacedByRecreation) {
                restoreFocusAfterDismiss(record)
            }
        }
        try {
            if (EXACT_NATIVE_VIEWS_ENABLED) {
                sheetNativeViews = onCreateSheetNativeViewHost?.invoke(card.content, sheetCanvas)
                record.sheetNativeViewHost = sheetNativeViews
                if (sheetNativeViews != null) {
                    sheetCanvas.setNativeViewTransformListener { sheetNativeViews?.syncNativeViewHost() }
                }
            }
            if (recreatedSameSheet && detentState != null) {
                spec.syncSheet(detentState)
                detentState.selectIndex(preserved!!.ownSelectedDetentIndex)
            }
            presented[spec.node] = record
            sheetCanvas.applyAuthoredScroll()
            updateSheet(record, spec, darkMode, density)
            dialog.show()
            if (recreatedSameSheet) {
                preserved!!.ownFieldFocus?.let { sheetFields.restoreFocusIfLive(it) }
                if (preserved.ownAxFocus != 0L) {
                    sheetCanvas.restoreAccessibilityTarget(preserved.ownAxFocus)
                }
            }
        } catch (t: Throwable) {
            if (!EXACT_NATIVE_VIEWS_ENABLED) throw t
            presented.remove(spec.node)
            detachBackHandler(record)
            card.cancelDetentAnimation()
            record.destroyNativeViews()
            sheetFields.destroy()
            sheetCanvas.destroyGestures()
            try {
                dialog.setOnDismissListener(null)
                if (dialog.isShowing) dialog.dismiss()
            } catch (_: Throwable) {
            }
            throw t
        }
    }

    private fun updateSheet(
        record: PresentedDialog,
        spec: DialogSpec,
        darkMode: Boolean,
        density: Float = activity.resources.displayMetrics.density,
        publication: Boolean = true,
    ) {
        val backdrop = record.sheetBackdrop
        backdrop?.isClickable = spec.closedby == 2
        val node = scene.nodes[spec.node]
        val card = record.sheetCard
        if (card != null && node != null) {
            val (availW, availH) = resolveSheetAvailSize(backdrop, record.backdropInsetsApplied)
            record.lastAvailW = availW
            record.lastAvailH = availH
            val detentState = record.detentState
            val detentsChanged = spec.kind == 1 && detentState != null && spec.syncSheet(detentState)
            if (detentsChanged) {
                card.cancelDetentAnimation()
                card.requestLayout()
            }
            val wPx = if (node.width > 0f) ceil(node.width * density).toInt().coerceIn(1, availW) else availW
            val hPx = if (spec.kind == 1 && detentState != null) {
                detentState.currentHeightPx(node.height, availH, density)
            } else if (node.height > 0f) {
                ceil(node.height * density).toInt().coerceIn(1, availH)
            } else {
                (availH * 0.5f).roundToInt().coerceAtLeast(1)
            }
            val gravity = if (spec.kind == 3) Gravity.CENTER else (Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL)
            val applyHeight = !card.isDraggingDetent || detentsChanged
            if (applyHeight && card.shouldCancelAnimatorForTarget(hPx, detentsChanged)) {
                card.cancelHeightAnimator()
            }
            val keepRunningAnim = applyHeight && !detentsChanged && card.isAnimatingToHeight(hPx)
            val targetH = if (applyHeight && !keepRunningAnim) hPx else record.lastCardH.coerceAtLeast(1)
            val lp = card.layoutParams as FrameLayout.LayoutParams
            if (wPx != record.lastCardW || targetH != record.lastCardH ||
                gravity != record.lastCardGravity || lp.bottomMargin != -card.paddingBottom
            ) {
                lp.width = wPx
                lp.setSheetHeight(targetH, card.paddingBottom)
                lp.gravity = gravity
                card.layoutParams = lp
                if (POPOVERS && spec.popover) record.dialog.window?.setLayout(wPx, targetH)
                record.lastCardW = wPx
                record.lastCardH = targetH
                record.lastCardGravity = gravity
            }
            if (spec.kind == 1 && detentState != null) {
                card.syncGrabber(
                    visible = detentState.grabberVisible,
                    pillArgb = grabberPillArgb(themeState.onSurfaceArgb(darkMode)),
                    canCycle = detentState.canCycle(node.height, availH, density),
                    insetPx = detentState.handleInsetPx(node.height, availH, density),
                )
            } else {
                card.syncGrabber(visible = false, pillArgb = 0, canCycle = false)
            }

            val surfaceBg = node.sheetCardColor(themeState.sheetSurfaceArgb(darkMode))
            val topRadiusPx = if (node.radiusTL > 0f || node.radiusTR > 0f) {
                maxOf(node.radiusTL, node.radiusTR) * density
            } else {
                20f * density
            }
            val bottomRadiusPx = if (spec.kind == 3) topRadiusPx else 0f
            if (backdrop != null) {
                if (surfaceBg != record.lastSurfaceBg) {
                    record.surfaceLuminance = if (surfaceBg == Color.TRANSPARENT) null else Color.luminance(surfaceBg)
                }
                val bars = sheetBars(
                    record.barInsets, card.paddingBottom, record.surfaceLuminance,
                    wPx < availW, darkMode, backdrop.isAttachedToWindow, record.lastBars,
                )
                if (bars !== record.lastBars) {
                    record.dialog.window?.let { backdrop.applySheetBars(it, bars) }
                    record.lastBars = bars
                }
            }
            if (surfaceBg != record.lastSurfaceBg || topRadiusPx != record.lastTopRadius || bottomRadiusPx != record.lastBottomRadius) {
                card.background = GradientDrawable().apply {
                    setColor(surfaceBg)
                    cornerRadii = floatArrayOf(
                        topRadiusPx, topRadiusPx,
                        topRadiusPx, topRadiusPx,
                        bottomRadiusPx, bottomRadiusPx,
                        bottomRadiusPx, bottomRadiusPx,
                    )
                }
                record.lastSurfaceBg = surfaceBg
                record.lastTopRadius = topRadiusPx
                record.lastBottomRadius = bottomRadiusPx
            }
        }
        record.sheetCanvas?.let { cv ->
            cv.isDarkMode = darkMode
            cv.renderRootOverride = spec.node
            cv.syncGesturesFromScene()
        }
        record.sheetFieldHost?.sync(darkMode)
        val pb = record.predictiveBack
        if (pb != null) {
            if (spec.closedby == 0) {
                record.cancelRunnable?.let { record.sheetCard?.removeCallbacks(it) }
                record.cancelRunnable = null
                pb.invalidateActiveSwipe()
                if (record.predictiveBackTransformed || record.lastDimAmount != DEFAULT_SHEET_DIM) {
                    resetSheetPredictiveBackVisuals(record)
                }
            } else if (pb.isActive) {
                applySheetPredictiveBackFrame(record)
            }
        }
        if (EXACT_NATIVE_VIEWS_ENABLED) record.sheetNativeViewHost?.syncNativeViewHost(failClosed = publication)
    }

    private fun dismissProgrammatically(id: Int) {
        val held = presented.remove(id) ?: return
        if (!held.replacedByRecreation) {
            // If a lower dialog closes while a stacked child remains open, re-parent the child's
            // dismissal focus target so closing the child later still restores the original surface.
            for (other in presented.values) {
                if (other.restoreParentDialogId == id) {
                    other.restoreParentDialogId = held.restoreParentDialogId
                    other.restoreFieldFocus = held.restoreFieldFocus
                    other.restoreAxFocus = held.restoreAxFocus
                }
            }
        }
        held.programmaticDismiss = true
        detachBackHandler(held)
        held.sheetCard?.cancelDetentAnimation()
        // Synchronously destroy sheet native views before Dialog.dismiss() posts OnDismissListener,
        // ensuring ExactNativeInstance.destroy() precedes ExactModule.destroy() and sheet recreation.
        held.destroyNativeViews()
        if (held.dialog.isShowing) {
            try {
                held.dialog.dismiss()
            } catch (_: Throwable) {
            }
        } else if (EXACT_NATIVE_VIEWS_ENABLED) {
            held.sheetFieldHost?.destroy()
            held.sheetCanvas?.destroyGestures()
        }
    }

    private fun dismissAll() {
        for (id in ArrayList(presented.keys)) {
            dismissProgrammatically(id)
        }
    }

    internal companion object {
        const val ENABLED: Boolean = true
        const val DIALOG_TAIL_MAGIC: Int = 0x45584447
        const val DESTRUCTIVE_ENABLED_COLOR: Int = 0xFFD32F2F.toInt()
        const val DESTRUCTIVE_DISABLED_COLOR: Int = 0x61D32F2F
        const val DEFAULT_SHEET_DIM: Float = 0.45f
        const val SHEET_CANCEL_SETTLE_MS: Long = 180L
        const val SHEET_COMMIT_SAFETY_TIMEOUT_MS: Long = 500L

        internal data class SheetFrame(
            val scaleX: Float,
            val scaleY: Float,
            val txPx: Float,
            val tyPx: Float,
            val pivotXPx: Float,
            val pivotYPx: Float,
            val dimAmount: Float,
        )

        fun destructiveButtonColorStateList(): ColorStateList = ColorStateList(
            arrayOf(intArrayOf(-android.R.attr.state_enabled), IntArray(0)),
            intArrayOf(DESTRUCTIVE_DISABLED_COLOR, DESTRUCTIVE_ENABLED_COLOR),
        )

        fun decodeTail(buf: ByteBuffer): Pair<List<DialogSpec>, List<Int>>? =
            decodeDialogTail(buf, DIALOG_TAIL_MAGIC)
    }
}
