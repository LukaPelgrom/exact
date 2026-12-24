package exact.android

import android.content.Context
import android.graphics.Color
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.text.method.KeyListener
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import kotlin.math.roundToInt

internal fun interface FieldSettlement {
    operator fun invoke(generation: Int, accepted: Boolean, engineQueued: Boolean)
}

internal fun interface FieldDispatch<T> {
    operator fun invoke(
        nodeId: Int,
        rev: Long,
        gen: Int,
        value: T,
        secure: Boolean,
        onSettled: FieldSettlement,
    )
}

/**
 * Session-owned native Android `EditText` host (`LLP 1172.015` E8–E9, `LLP 1246.000` D4).
 *
 * Projects `FieldHints` traits (keyboard, capitalization, return key, secure entry, autofill,
 * placeholder colour), enforces E9 queued-edit + `InputConnection` composition-end fencing,
 * captures password privacy on the UI thread, and gates `Event::Submit` behind preceding edits.
 */
internal class ExactFieldHost(
    private val context: Context,
    private val packageName: String,
    private val rootLayout: FrameLayout,
    @JvmField internal val scene: SceneState,
    private val canvasView: ExactCanvasView?,
    @JvmField internal val isSurfaceActive: () -> Boolean = { canvasView?.isAnnouncementSurfaceActive?.invoke() != false },
    private val fonts: ExactFontRegistry? = null,
    private val onDispatchText: FieldDispatch<String>,
    private val onDispatchSubmit: FieldDispatch<String?>,
    private val onDispatchFocus: (
        nodeId: Int,
        rev: Long,
        gen: Int,
        hasFocus: Boolean,
    ) -> Unit,
    private val suppressFocusRestore: () -> Boolean = { false },
) : FieldSchemeHost() {
    internal data class SavedFieldFocus(
        val nodeId: Int,
        val generation: Int,
        val selectionStart: Int,
        val selectionEnd: Int,
    )

    @JvmField internal val bindings = HashMap<Int, FieldBinding>(4)
    @JvmField internal var onPromptReturn: (() -> Unit)? = null
    @JvmField internal val savedFocusByScope = HashMap<Long, SavedFieldFocus>(4)
    private var predictiveBackFrame: ExactPredictiveBack.StackFrame? = null
    private var predictiveBackOutgoingRootId: Int = 0
    private var predictiveBackOutAbsXPx: Float = 0f
    private var predictiveBackOutAbsYPx: Float = 0f
    private var predictiveBackClipScratch: IntArray? = null
    private var predictiveBackClipRect: Rect? = null
    private val placement = FieldPlacement()
    private val axManager = context.getSystemService(AccessibilityManager::class.java)

    init {
        if (GESTURE_TRANSFORMS) canvasView?.fieldHost = this
    }

    internal open class ExactEditText(context: Context) : InputEditText(context) {
        var onCompositionChanged: (() -> Unit)? = null
        // A later focus request replaces any earlier one for this editor.
        var pendingWindowFocus: Runnable? = null
        var axHidden: Boolean = false
        var port = 0
        var portX = 0f
        var portY = 0f
        var portScale = 1f
        var fieldScale = 1f

        fun applyFieldScale() {
            pivotX = 0f
            pivotY = 0f
            scaleX = fieldScale
            scaleY = fieldScale
        }
        var backPreview = false
        val drawInPort: Boolean get() = port != 0 && !backPreview
        var viewportClip: Rect? = null
        var binding: FieldBinding? = null

        // The viewport is a sibling on the canvas, so Android only knows
        // the bounds of the editor's parent when it builds the node.
        fun clipAccessibilityBounds(info: AccessibilityNodeInfo) {
            val clip = viewportClip ?: return
            val origin = IntArray(2)
            getLocationOnScreen(origin)
            val bounds = Rect()
            info.getBoundsInScreen(bounds)
            if (!bounds.intersect(
                    origin[0] + (clip.left * scaleX).roundToInt(),
                    origin[1] + (clip.top * scaleY).roundToInt(),
                    origin[0] + (clip.right * scaleX).roundToInt(),
                    origin[1] + (clip.bottom * scaleY).roundToInt(),
                )
            ) {
                bounds.setEmpty()
                info.isVisibleToUser = false
            }
            info.setBoundsInScreen(bounds)
            if (Build.VERSION.SDK_INT >= 34) {
                bounds.offset(-origin[0], -origin[1])
                getLocationInWindow(origin)
                bounds.offset(origin[0], origin[1])
                info.setBoundsInWindow(bounds)
            }
        }

        private fun outsideViewport(event: MotionEvent): Boolean {
            val clip = viewportClip ?: return false
            return event.x < clip.left || event.x >= clip.right || event.y < clip.top || event.y >= clip.bottom
        }

        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                if (outsideViewport(event) || binding?.acceptDown(event) == false) return false
            }
            return super.dispatchTouchEvent(event)
        }

        override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_SCROLL && outsideViewport(event)) return false
            return super.dispatchGenericMotionEvent(event)
        }

        private var connection: FieldConnection? = null
        internal val inImeBatchEdit: Boolean get() = (connection?.depth ?: 0) > 0

        override fun bringPointIntoView(offset: Int): Boolean {
            val moved = super.bringPointIntoView(offset)
            if (isSingleLine || isLayoutRequested) return moved
            val lines = layout ?: return moved
            val line = lines.getLineForOffset(offset)
            val visible = height - extendedPaddingTop - extendedPaddingBottom
            val y = caretScrollY(scrollY, visible, lines.getLineTop(line), lines.getLineBottom(line))
            if (y == scrollY) return moved
            scrollTo(scrollX, y)
            return true
        }

        fun restoreSelection(anchor: Int, edge: Int) {
            val value = text ?: ""
            val start = clampSelectionUtf16(value, anchor)
            val end = clampSelectionUtf16(value, edge)
            if (selectionStart != start || selectionEnd != end) setSelection(start, end)
        }

        fun postWithWindowFocus(task: Runnable) {
            if (!hasWindowFocus()) {
                pendingWindowFocus = task
            } else if (FIELD_COMMANDS) {
                // A named blur can still cancel this request after it enters the UI queue.
                pendingWindowFocus = task
                post {
                    if (pendingWindowFocus !== task || !hasWindowFocus()) return@post
                    pendingWindowFocus = null
                    task.run()
                }
            } else {
                post(task)
            }
        }

        override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
            super.onWindowFocusChanged(hasWindowFocus)
            if (hasWindowFocus) {
                val task = pendingWindowFocus ?: return
                pendingWindowFocus = null
                postWithWindowFocus(task)
            }
        }

        override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
            val next = super.onCreateInputConnection(outAttrs)?.let { FieldConnection(it) }
            val wasBatching = inImeBatchEdit
            connection = next
            if (wasBatching) onCompositionChanged?.invoke()
            return next
        }

        // Old connections can finish the shared span. Only the current one controls the batch.
        private fun changed() {
            if (FIELD_LENGTH) finishLength()
            if (!inImeBatchEdit) onCompositionChanged?.invoke()
        }

        private inner class FieldConnection(base: InputConnection) : InputConnectionWrapper(base, true) {
            var depth = 0

            override fun beginBatchEdit() = super.beginBatchEdit().also { if (it) depth++ }

            override fun endBatchEdit() = super.endBatchEdit().also {
                if (depth > 0) depth--
                if (connection === this) changed()
            }

            override fun closeConnection() {
                super.closeConnection()
                if (connection === this) connection = null
                changed()
            }

            override fun finishComposingText() = super.finishComposingText().also { changed() }
            override fun commitText(text: CharSequence?, newCursorPosition: Int) =
                super.commitText(text, newCursorPosition).also { changed() }
            override fun setComposingText(text: CharSequence?, newCursorPosition: Int) =
                super.setComposingText(text, newCursorPosition).also { changed() }
            override fun setComposingRegion(start: Int, end: Int) =
                super.setComposingRegion(start, end).also { changed() }
            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int) =
                super.deleteSurroundingText(beforeLength, afterLength).also { changed() }
        }

        override fun onSelectionChanged(selStart: Int, selEnd: Int) {
            super.onSelectionChanged(selStart, selEnd)
            changed()
        }
    }

    internal inner class FieldBinding(val id: Int, val view: GrowingEditText, val defaultKeyListener: KeyListener?) : FieldSchemeBinding(), FieldSettlement {
        var generation: Int = Int.MIN_VALUE
        var leftPx: Int = Int.MIN_VALUE
        var topPx: Int = Int.MIN_VALUE
        var widthPx: Int = -1
        var heightPx: Int = -1
        var bgColor: Int = 0
        var bgColorSet: Boolean = false
        var radiusPx: Float = -1f
        var borderPx: Int = -1
        var borderColor: Int = 0
        var fontSize: Float = -1f
        var typefaceKey: Long = typefaceKey(0, 400, false)
        var textColor: Int = 0
        var textColorSet: Boolean = false
        var hintColor: Int = 0
        var hintColorSet: Boolean = false
        var hint: String = ""
        var contentDesc: String = ""
        var testId: String = ""
        var isInvalid: Boolean = false
        var isAxHidden: Boolean = false
        var expandedState: Int = AccessibilityNodeInfo.EXPANDED_STATE_UNDEFINED
        @JvmField var fieldHints: Int = Int.MIN_VALUE
        var acceptsSubmit: Boolean = false
        var isDisabled: Boolean = false
        var isReadonly: Boolean = false
        var isMultiline: Boolean = false
        var controlledInput: Boolean = false
        var changeOnlyMode: Boolean = false
        var isSecure: Boolean = false
        var suppressWatch: Boolean = false
        var pendingTextPosts: Int = 0
        var engineEditQueued: Boolean = false
        var lastDispatchedText: String = ""
        var lastAppliedEngineText: String = ""
        var pendingEngineText: String? = null
        var changeDraftDirty: Boolean = false
        var changeDraftOriginal: String = ""
        var deferredInputTypeHints: Int? = null

        fun acceptDown(event: MotionEvent): Boolean {
            if (canvasView == null || rootLayout !is FieldScrollLayout) return true
            val density = canvasView.primitives.density
            val x = (event.x * view.scaleX + view.x - canvasView.left) / density
            val y = (event.y * view.scaleY + view.y - canvasView.top) / density
            val hit = canvasView.hitTest(x, y, id)
            if (hit.fieldId != id) return false
            rootLayout.captureDown(view, scene, canvasView, event, hit)
            return true
        }

        override fun invoke(generation: Int, accepted: Boolean, engineQueued: Boolean) {
            if (this.generation != generation) return
            pendingTextPosts = (pendingTextPosts - 1).coerceAtLeast(0)
            this.engineEditQueued = engineQueued
            maybeReleaseHeldEngineText(this)
        }
    }

    private var focus: FieldFocus? = null

    fun sync(darkMode: Boolean) {
        if (rootLayout is FieldScrollLayout) rootLayout.refreshPendingContact()
        if (scene.editableIds.isEmpty() && bindings.isEmpty()) return
        val density = context.resources.displayMetrics.density
        val rootOverride = canvasView?.renderRootOverride ?: 0
        // A reveal synchronizes all overlays at the new offsets before checking the footer.
        focus?.let { if (canvasView?.revealField(it) == true) return }
        syncEditableIds(darkMode, density, rootOverride, promptOnly = false)
    }

    /**
     * Synchronize editable `<input>` descendants inside a native prompt `AlertDialog` directly
     * into [rootLayout] without painting the surrounding alert subtree (`ExactCanvasView`),
     * matching Apple's `alert.addTextField` adoption.
     */
    fun syncPromptDialogFields(dialogNodeId: Int, darkMode: Boolean) {
        if (scene.editableIds.isEmpty() && bindings.isEmpty()) return
        val density = context.resources.displayMetrics.density
        syncEditableIds(darkMode, density, dialogNodeId, promptOnly = true)
    }

    private fun place(node: SceneNode, root: Int, density: Float): Boolean {
        if (node.inert || node.isCovered || (node.isDialogRoot && root != node.id) ||
            node.opacity <= 0f || node.width <= 0f || node.height <= 0f
        ) return false
        val cv = canvasView
        if (!placement.resolve(scene, node, root, density) { cv?.gestureTransform(it) }) return false
        // A box passing over a field while the keyboard moves must not dismiss the keyboard.
        if (scene.keyboardMotion.isMoving && node.id in bindings) return true
        return cv == null || !scene.coveredByLaterSibling(
            node.id, placement.x, placement.y,
            placement.x + node.width * placement.scale, placement.y + node.height * placement.scale,
            cv::gestureTransform, cv.height / density, rootOverride = root,
        )
    }

    // Keep the input connection and selection intact. Only a visibility change needs a full sync.
    fun syncTransforms() {
        val cv = canvasView ?: return
        val density = cv.primitives.density
        for (id in scene.editableIds) {
            val node = scene.nodes[id] ?: continue
            val binding = bindings[id]
            if (place(node, cv.renderRootOverride, density) != (binding != null)) return sync(cv.isDarkMode)
            if (binding != null) syncGeometry(binding, node, density)
        }
    }

    private fun syncEditableIds(
        darkMode: Boolean,
        density: Float,
        rootOverride: Int,
        promptOnly: Boolean,
    ) {
        val live = HashSet<Int>(scene.editableIds.size)
        var promptStackY = 0f
        var existingLiveFocused = false

        val orderedIds = if (promptOnly) {
            val found = ArrayList<Int>(4)
            collectPromptFieldsInOrder(rootOverride, found, 0)
            found
        } else {
            scene.editableIds
        }

        for (id in orderedIds) {
            val node = scene.nodes[id] ?: continue
            if (!place(node, rootOverride, density)) continue
            val axHidden = scene.isEffectivelyAxHidden(id)
            live.add(id)
            val existingBinding = bindings[id]
            val isNewBinding = existingBinding == null
            val binding = existingBinding ?: createBinding(id, node, axHidden)
            if (!isNewBinding && binding.view.isFocused) {
                existingLiveFocused = true
                savedFocusByScope.remove(scene.enclosingEntryVisit(id))
            }

            // Apply updated hidden accessibility gate BEFORE any generation-reset `setText()` so a
            // recycled visible `EditText` reused by an `aria-hidden` generation cannot emit
            // text-bearing accessibility events while resetting text.
            if (!isNewBinding) {
                syncAxHidden(binding, axHidden)
            }

            if (binding.generation != node.generation) {
                binding.view.pendingWindowFocus = null
                binding.generation = node.generation
                binding.isInvalid = node.isAxInvalid
                binding.expandedState = CanvasAccessibility.expandedStateOf(node)
                binding.pendingTextPosts = 0
                binding.engineEditQueued = false
                recordEngineText(binding, node.text)
                setEditTextSafely(binding, node.text, preserveCursor = false)
            }

            if (promptOnly) {
                val fieldH = node.height.coerceAtLeast(44f)
                syncPromptGeometry(binding, promptStackY, fieldH, density)
                promptStackY += fieldH + 8f
            } else {
                syncGeometry(binding, node, density)
            }
            syncVisualStyle(binding, node, axHidden, darkMode, density)
            syncTraitsAndPolicy(binding, node, forceApply = isNewBinding)
            if (EXACT_FIELD_SIZING_ENABLED) syncGrowingField(node, binding.view, density)
            if (SINGLE_LINE_INPUTS || binding.isMultiline) syncFieldInsets(binding, node.fieldHints, density)
            reconcileEngineText(binding, node.text)

            if (isNewBinding) {
                installListeners(binding)
            }
        }

        retireExcept(live, rootOverride, promptOnly)
        pruneStaleFocusScopes()
        if (ExactPredictiveBack.ENABLED && !promptOnly && predictiveBackFrame != null) {
            refreshPredictiveBackTransforms()
        }
        if (!promptOnly && !existingLiveFocused && !suppressFocusRestore()) {
            restoreSavedFocusIfEligible(live)
        }
        if (scene.autofocusRequests != null && isSurfaceActive() && !suppressFocusRestore()) {
            scene.takeAutofocus(live)?.let { autofocus(it) }
        }
    }

    private fun autofocus(id: Int) {
        val command = focusCommand
        val binding = bindings.getValue(id)
        val generation = binding.generation
        val edit = binding.view
        fun current() = (!FIELD_COMMANDS || command == focusCommand) &&
            bindings[id] === binding && binding.generation == generation &&
            scene.nodes[id]?.generation == generation && !binding.isDisabled &&
            !binding.isReadonly && !binding.isAxHidden && edit.isShown && edit.hasWindowFocus() &&
            isSurfaceActive() && !suppressFocusRestore()

        // Let the mounted editor enter its window and preserve any user or restored focus.
        val focus = Runnable {
            if (!current()) return@Runnable
            val focused = rootLayout.findFocus()
            if (focused !== edit && focused?.onCheckIsTextEditor() == true) return@Runnable
            if (edit.requestFocus() && edit.showSoftInputOnFocus) {
                // Android establishes the input connection after the focus change.
                edit.postWithWindowFocus {
                    if (current() && edit.isFocused && edit.showSoftInputOnFocus) {
                        context.getSystemService(InputMethodManager::class.java)?.showSoftInput(edit, 0)
                    }
                }
            }
        }
        edit.postWithWindowFocus(focus)
    }

    /**
     * Lock native `EditText` overlays inside the outgoing route to the exact HWUI Predictive Back
     * preview transform (`pivot`, `scale`, `translation`) so fields never detach from their card.
     */
    fun applyPredictiveBackTransform(
        frame: ExactPredictiveBack.StackFrame?,
        outgoingRootId: Int,
        outgoingAbsXPx: Float,
        outgoingAbsYPx: Float,
    ) {
        if (!ExactPredictiveBack.ENABLED) return
        val hadActive = predictiveBackFrame != null
        predictiveBackFrame = frame
        predictiveBackOutgoingRootId = if (frame != null) outgoingRootId else 0
        predictiveBackOutAbsXPx = if (frame != null) outgoingAbsXPx else 0f
        predictiveBackOutAbsYPx = if (frame != null) outgoingAbsYPx else 0f
        if (frame == null && !hadActive) return
        refreshPredictiveBackTransforms()
    }

    fun clearPredictiveBackTransform() {
        if (!ExactPredictiveBack.ENABLED) return
        applyPredictiveBackTransform(null, 0, 0f, 0f)
    }

    private fun refreshPredictiveBackTransforms() {
        if (!ExactPredictiveBack.ENABLED) return
        val frame = predictiveBackFrame
        val outId = predictiveBackOutgoingRootId
        val density = context.resources.displayMetrics.density
        for ((id, binding) in bindings) {
            val edit = binding.view
            if (frame != null &&
                outId != 0 &&
                binding.leftPx != Int.MIN_VALUE &&
                ExactPredictiveBack.isDescendantOrSelf(scene, id, outId)
            ) {
                edit.pivotX = predictiveBackOutAbsXPx + frame.pivotXPx - binding.leftPx.toFloat()
                edit.pivotY = predictiveBackOutAbsYPx + frame.pivotYPx - binding.topPx.toFloat()
                edit.scaleX = frame.outgoingScale
                edit.scaleY = frame.outgoingScale
                edit.translationX = frame.outgoingTxPx
                edit.translationY = frame.outgoingTyPx
                if (!edit.backPreview) {
                    edit.backPreview = true
                    if (edit.port != 0) rootLayout.invalidate()
                }
                val scratch = predictiveBackClipScratch ?: IntArray(4).also { predictiveBackClipScratch = it }
                val clipped = ExactPredictiveBack.computeLocalFieldClip(
                    scene = scene,
                    fieldNodeId = id,
                    outgoingRootId = outId,
                    fieldLeftPx = binding.leftPx,
                    fieldTopPx = binding.topPx,
                    fieldWidthPx = binding.widthPx,
                    fieldHeightPx = binding.heightPx,
                    density = density,
                    outClip = scratch,
                    frame = frame,
                    outgoingAbsXPx = predictiveBackOutAbsXPx,
                    outgoingAbsYPx = predictiveBackOutAbsYPx,
                )
                if (clipped) {
                    val rect = predictiveBackClipRect ?: Rect().also { predictiveBackClipRect = it }
                    rect.set(scratch[0], scratch[1], scratch[2], scratch[3])
                    edit.clipBounds = rect
                } else {
                    edit.clipBounds = null
                }
            } else if (edit.backPreview) {
                edit.translationX = 0f
                edit.translationY = 0f
                edit.applyFieldScale()
                edit.clipBounds = edit.viewportClip
                edit.backPreview = false
                if (edit.port != 0) rootLayout.invalidate()
            }
        }
    }

    private fun collectPromptFieldsInOrder(nodeId: Int, out: MutableList<Int>, depth: Int) {
        if (depth >= MAX_SCENE_DEPTH) return
        val node = scene.nodes[nodeId] ?: return
        if (depth > 0 && node.isDialogRoot) return
        if (node.isEditable) {
            out.add(nodeId)
            return
        }
        for (cid in if (PAINT_ORDER) node.readingChildren else node.children) {
            collectPromptFieldsInOrder(cid, out, depth + 1)
        }
    }

    private fun syncPromptGeometry(
        binding: FieldBinding,
        topDp: Float,
        heightDp: Float,
        density: Float,
    ) {
        val hPx = (heightDp * density).roundToInt().coerceAtLeast(1)
        val tPx = (topDp * density).roundToInt()
        if (binding.leftPx != 0 || binding.topPx != tPx || binding.widthPx != FrameLayout.LayoutParams.MATCH_PARENT || binding.heightPx != hPx) {
            binding.leftPx = 0
            binding.topPx = tPx
            binding.widthPx = FrameLayout.LayoutParams.MATCH_PARENT
            binding.heightPx = hPx
            val lp = (binding.view.layoutParams as? FrameLayout.LayoutParams)
                ?: FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, hPx)
            lp.width = FrameLayout.LayoutParams.MATCH_PARENT
            lp.height = hPx
            lp.leftMargin = 0
            lp.topMargin = tPx
            binding.view.layoutParams = lp
        }
    }

    /** Compute total container height (in dp) needed for stacked prompt fields inside [dialogNodeId]. */
    fun promptStackHeightDp(dialogNodeId: Int): Float {
        val found = ArrayList<Int>(4)
        collectPromptFieldsInOrder(dialogNodeId, found, 0)
        var total = 0f
        var count = 0
        for (id in found) {
            val node = scene.nodes[id] ?: continue
            if (node.inert || node.isCovered || node.opacity <= 0f || node.width <= 0f || node.height <= 0f) continue
            if (count > 0) total += 8f
            total += node.height.coerceAtLeast(44f)
            count++
        }
        return total.coerceAtLeast(48f)
    }

    private fun createBinding(id: Int, node: SceneNode, axHidden: Boolean): FieldBinding {
        val edit = GrowingEditText(context).apply {
            this.axHidden = axHidden
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                private fun isAxSuppressed(host: View): Boolean {
                    val edit = host as? ExactEditText
                    return edit?.axHidden == true || edit?.viewportClip?.isEmpty == true ||
                        bindings[id]?.isAxHidden == true || !isSurfaceActive()
                }

                override fun onInitializeAccessibilityNodeInfo(
                    host: View,
                    info: AccessibilityNodeInfo,
                ) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    val current = bindings[id]
                    if (isAxSuppressed(host)) {
                        info.isImportantForAccessibility = false
                        info.isVisibleToUser = false
                        info.isEditable = false
                        info.isFocusable = false
                        info.isClickable = false
                        info.isLongClickable = false
                        info.isEnabled = false
                        info.inputType = InputType.TYPE_NULL
                        info.viewIdResourceName = null
                        info.contentDescription = null
                        info.text = null
                        info.hintText = null
                        for (action in ArrayList(info.actionList)) {
                            info.removeAction(action)
                        }
                        return
                    }
                    current?.view?.clipAccessibilityBounds(info)
                    val testId = current?.testId.orEmpty()
                    if (testId.isNotEmpty()) info.viewIdResourceName = "$packageName:id/$testId"
                    if (current?.isReadonly == true) {
                        info.isEditable = false
                        info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
                        info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE)
                        info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CUT)
                        if (Build.VERSION.SDK_INT >= 30) {
                            info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER)
                        }
                    }
                    if (current?.isInvalid == true) info.isContentInvalid = true
                    if (Build.VERSION.SDK_INT >= 36) {
                        val exp = current?.expandedState ?: AccessibilityNodeInfo.EXPANDED_STATE_UNDEFINED
                        if (exp != AccessibilityNodeInfo.EXPANDED_STATE_UNDEFINED) {
                            info.expandedState = exp
                        }
                    }
                }

                override fun sendAccessibilityEvent(host: View, eventType: Int) {
                    if (isAxSuppressed(host)) return
                    super.sendAccessibilityEvent(host, eventType)
                }

                override fun sendAccessibilityEventUnchecked(host: View, event: AccessibilityEvent) {
                    if (isAxSuppressed(host)) return
                    super.sendAccessibilityEventUnchecked(host, event)
                }

                override fun dispatchPopulateAccessibilityEvent(
                    host: View,
                    event: AccessibilityEvent,
                ): Boolean {
                    if (isAxSuppressed(host)) return false
                    return super.dispatchPopulateAccessibilityEvent(host, event)
                }

                override fun performAccessibilityAction(
                    host: View,
                    action: Int,
                    args: Bundle?,
                ): Boolean {
                    if (isAxSuppressed(host)) {
                        return if (action == AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS) {
                            super.performAccessibilityAction(host, action, args)
                        } else {
                            false
                        }
                    }
                    if (bindings[id]?.isReadonly == true && isReadonlyBlockedAction(action)) {
                        return false
                    }
                    return super.performAccessibilityAction(host, action, args)
                }
            }
            importantForAccessibility = if (axHidden) {
                View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            } else {
                View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
            }
        }
        val binding = FieldBinding(id, edit, edit.keyListener)
        binding.testId = node.testId
        binding.isInvalid = node.isAxInvalid
        binding.isAxHidden = axHidden
        binding.expandedState = CanvasAccessibility.expandedStateOf(node)
        binding.generation = node.generation
        recordEngineText(binding, node.text)
        bindings[id] = binding
        setEditTextSafely(binding, node.text, preserveCursor = false)
        rootLayout.addView(edit)
        if (NATIVE_CONTROLS) edit.standFor(id)
        return binding
    }

    private fun installListeners(binding: FieldBinding) {
        val id = binding.id
        val edit = binding.view
        edit.binding = binding
        if (CANVAS_SCROLL && rootLayout is FieldScrollLayout && canvasView != null) {
            // The canvas draws editors inside scroll ports.
            edit.setOnScrollChangeListener { _, _, _, _, _ ->
                if (edit.drawInPort) canvasView.invalidate()
            }
        }
        edit.onCompositionChanged = {
            if (!isComposing(edit)) {
                binding.deferredInputTypeHints?.let { deferred ->
                    binding.deferredInputTypeHints = null
                    applyInputType(binding, deferred)
                }
                if (!binding.changeOnlyMode) {
                    val value = edit.text ?: ""
                    val target = scene.nodes[id]
                    if (target != null && !target.inert && !target.isDisabled && !target.isReadonlyField &&
                        !android.text.TextUtils.equals(value, binding.lastDispatchedText)
                    ) {
                        dispatchLiveTextEdit(id, binding, target, value.toString())
                    }
                }
                maybeReleaseHeldEngineText(binding)
            }
        }
        edit.setOnFocusChangeListener { _, hasFocus ->
            val target = scene.nodes[id]
            if (!hasFocus) {
                focus = null
                if (FIELD_LENGTH) edit.commitComposition()
                if (binding.changeOnlyMode && binding.changeDraftDirty) {
                    flushChangeDraft(id, binding)
                } else if (target != null && !target.inert && !target.isDisabled && !target.isReadonlyField) {
                    val live = edit.text?.toString() ?: ""
                    if (live != binding.lastDispatchedText) {
                        dispatchLiveTextEdit(id, binding, target, live)
                    }
                }
                maybeReleaseHeldEngineText(binding)
            } else {
                if (FIELD_SCHEME) binding.syncSelection(edit, target?.fieldHints, fieldTheme)
                // A service can edit the field before it is focused.
                if (!binding.changeDraftDirty) binding.changeDraftOriginal = edit.text?.toString() ?: ""
                if (canvasView != null) {
                    val current = FieldFocus(id, binding.generation)
                    focus = current
                    canvasView.revealField(current)
                }
            }
            if (target != null && !target.inert && !target.isDisabled) {
                val shouldSend = !target.hasFieldPolicy ||
                    (if (hasFocus) target.listensFieldFocus else target.listensFieldBlur)
                if (shouldSend) {
                    onDispatchFocus(id, scene.revision, target.generation, hasFocus)
                }
            }
        }
        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (binding.suppressWatch) return
                val value = s ?: ""
                if (binding.changeOnlyMode) {
                    binding.changeDraftDirty = !android.text.TextUtils.equals(value, binding.changeDraftOriginal)
                    return
                }
                val composing = edit.inImeBatchEdit || (s != null && BaseInputConnection.getComposingSpanStart(s) >= 0)
                if (composing) return
                if (android.text.TextUtils.equals(value, binding.lastDispatchedText)) {
                    maybeReleaseHeldEngineText(binding)
                    return
                }
                val target = scene.nodes[id] ?: return
                if (target.inert || target.isDisabled || target.isReadonlyField) return
                dispatchLiveTextEdit(id, binding, target, value.toString())
            }
        })
        edit.setOnEditorActionListener { v, actionId, event ->
            val target = scene.nodes[id] ?: return@setOnEditorActionListener false
            val prompt = if (ExactDialogHost.ENABLED && !binding.acceptsSubmit) onPromptReturn else null
            if ((prompt == null && !binding.acceptsSubmit) || target.isDisabled || target.isReadonlyField) {
                return@setOnEditorActionListener false
            }
            if (event != null) {
                val key = event.keyCode
                if (key != KeyEvent.KEYCODE_ENTER && key != KeyEvent.KEYCODE_NUMPAD_ENTER) {
                    return@setOnEditorActionListener false
                }
                // TextView.doKeyDown() returns early without tracking ACTION_UP once
                // onEditorAction consumes ACTION_DOWN, so submit once on initial ACTION_DOWN.
                if (event.action != KeyEvent.ACTION_DOWN || event.repeatCount > 0) {
                    return@setOnEditorActionListener true
                }
            } else {
                val action = if (actionId == EditorInfo.IME_NULL) {
                    v.imeOptions and EditorInfo.IME_MASK_ACTION
                } else {
                    actionId
                }
                val isSubmitAction = action == EditorInfo.IME_ACTION_DONE ||
                    action == EditorInfo.IME_ACTION_GO ||
                    action == EditorInfo.IME_ACTION_SEARCH ||
                    action == EditorInfo.IME_ACTION_SEND ||
                    action == EditorInfo.IME_ACTION_NEXT ||
                    action == EditorInfo.IME_ACTION_UNSPECIFIED
                if (!isSubmitAction) {
                    return@setOnEditorActionListener false
                }
            }
            if (prompt != null) {
                prompt()
                // Unconsumed, the soft keyboard's action hides it as in any other field.
                return@setOnEditorActionListener event != null
            }
            commitAndSubmit(id, binding, target)
            true
        }
    }

    private fun dispatchLiveTextEdit(
        id: Int,
        binding: FieldBinding,
        target: SceneNode,
        value: String,
    ) {
        val rev = scene.revision
        val gen = target.generation
        val secureAtCapture = binding.isSecure
        binding.lastDispatchedText = value
        binding.pendingTextPosts += 1
        onDispatchText(id, rev, gen, value, secureAtCapture, binding)
    }

    @JvmName("flushChangeDraft")
    internal fun flushChangeDraft(id: Int, binding: FieldBinding) {
        val target = scene.nodes[id] ?: return
        if (FIELD_LENGTH) binding.view.commitComposition()
        val value = binding.view.text?.toString() ?: ""
        binding.changeDraftDirty = false
        if (value == binding.changeDraftOriginal || target.isDisabled || target.isReadonlyField) {
            return
        }
        val rev = scene.revision
        val gen = target.generation
        val secureAtCapture = binding.isSecure
        binding.changeDraftOriginal = value
        binding.lastDispatchedText = value
        binding.pendingTextPosts += 1
        onDispatchText(id, rev, gen, value, secureAtCapture, binding)
    }

    private fun commitAndSubmit(id: Int, binding: FieldBinding, target: SceneNode) {
        val edit = binding.view
        if (FIELD_LENGTH) edit.commitComposition() else edit.clearComposingText()
        val live = edit.text?.toString() ?: ""
        val needsFlush = if (binding.changeOnlyMode) {
            binding.changeDraftDirty && live != binding.changeDraftOriginal
        } else {
            live != binding.lastDispatchedText
        }
        val flushText = if (needsFlush) live else null
        val rev = scene.revision
        val gen = target.generation
        val secureAtCapture = binding.isSecure
        if (flushText != null) {
            binding.lastDispatchedText = flushText
            binding.changeDraftOriginal = flushText
            binding.changeDraftDirty = false
            binding.pendingTextPosts += 1
        }
        onDispatchSubmit(id, rev, gen, flushText, secureAtCapture) { settledGen, _, queued ->
            if (binding.generation == settledGen) {
                if (flushText != null) {
                    binding.pendingTextPosts = (binding.pendingTextPosts - 1).coerceAtLeast(0)
                }
                binding.engineEditQueued = queued
                maybeReleaseHeldEngineText(binding)
            }
        }
    }

    private fun syncGeometry(binding: FieldBinding, node: SceneNode, density: Float) {
        val wPx = (node.width * density).roundToInt().coerceAtLeast(1)
        val hPx = (node.height * density).roundToInt().coerceAtLeast(1)
        val lPx = (placement.x * density).roundToInt()
        val tPx = (placement.y * density).roundToInt()
        val edit = binding.view
        if (rootLayout is FieldScrollLayout) {
            rootLayout.assignPort(edit, placement.port)
            if (placement.port != 0) {
                edit.portX = placement.portX * density
                edit.portY = placement.portY * density
                edit.portScale = placement.portScale
            }
        }
        if (GESTURE_TRANSFORMS && edit.fieldScale != placement.scale) {
            edit.fieldScale = placement.scale
            if (!edit.backPreview) edit.applyFieldScale()
        }
        val left = (placement.left * density).roundToInt().coerceIn(0, wPx)
        val top = (placement.top * density).roundToInt().coerceIn(0, hPx)
        val right = (placement.right * density).roundToInt().coerceIn(left, wPx)
        val bottom = (placement.bottom * density).roundToInt().coerceIn(top, hPx)
        edit.viewportClip = if (left == 0 && top == 0 && right == wPx && bottom == hPx) {
            null
        } else {
            (edit.viewportClip ?: Rect()).apply { set(left, top, right, bottom) }
        }
        if (!edit.backPreview) edit.clipBounds = edit.viewportClip
        if (binding.leftPx != lPx || binding.topPx != tPx || binding.widthPx != wPx || binding.heightPx != hPx) {
            val resized = binding.widthPx != wPx || binding.heightPx != hPx
            binding.leftPx = lPx
            binding.topPx = tPx
            binding.widthPx = wPx
            binding.heightPx = hPx
            val lp = (binding.view.layoutParams as? FrameLayout.LayoutParams)
                ?: FrameLayout.LayoutParams(wPx, hPx)
            lp.width = wPx
            lp.height = hPx
            lp.leftMargin = lPx
            lp.topMargin = tPx
            // Measuring an editor scrolls its text back to the caret. A move alone does not need it.
            if (resized || edit.parent !== rootLayout) edit.layoutParams = lp else rootLayout.requestLayout()
        }
    }

    private fun syncAxHidden(binding: FieldBinding, axHidden: Boolean) {
        if (binding.isAxHidden == axHidden) return
        val edit = binding.view
        binding.isAxHidden = axHidden
        edit.axHidden = axHidden
        edit.importantForAccessibility = if (axHidden) {
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            View.IMPORTANT_FOR_ACCESSIBILITY_AUTO
        }
        if (axHidden) {
            binding.contentDesc = ""
            edit.contentDescription = null
        }
        if (rootLayout.isAttachedToWindow && axManager?.isEnabled == true && isSurfaceActive()) {
            val event = CanvasAccessibility.newAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
            event.contentChangeTypes = AccessibilityEvent.CONTENT_CHANGE_TYPE_SUBTREE
            rootLayout.sendAccessibilityEventUnchecked(event)
        }
    }

    private fun syncVisualStyle(
        binding: FieldBinding,
        node: SceneNode,
        axHidden: Boolean,
        windowDark: Boolean,
        density: Float,
    ) {
        val edit = binding.view
        if (binding.hint != node.placeholder) {
            binding.hint = node.placeholder
            edit.hint = node.placeholder
        }
        binding.testId = node.testId
        val invalid = node.isAxInvalid
        val invalidChanged = binding.isInvalid != invalid
        if (invalidChanged) binding.isInvalid = invalid
        val nextExpanded = CanvasAccessibility.expandedStateOf(node)
        val expandedChanged = binding.expandedState != nextExpanded
        if (expandedChanged) binding.expandedState = nextExpanded
        val notifyExpanded = expandedChanged && Build.VERSION.SDK_INT >= 36
        if ((invalidChanged || notifyExpanded) && !axHidden &&
            axManager?.isEnabled == true && edit.isAttachedToWindow && isSurfaceActive()
        ) {
            val event = CanvasAccessibility.newAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED)
            var types = 0
            if (invalidChanged) {
                types = types or if (Build.VERSION.SDK_INT >= 34) {
                    AccessibilityEvent.CONTENT_CHANGE_TYPE_CONTENT_INVALID
                } else {
                    AccessibilityEvent.CONTENT_CHANGE_TYPE_UNDEFINED
                }
            }
            if (notifyExpanded) {
                types = types or AccessibilityEvent.CONTENT_CHANGE_TYPE_EXPANDED
            }
            event.contentChangeTypes = types
            edit.sendAccessibilityEventUnchecked(event)
        }
        val desc = if (axHidden) "" else node.label
        if (binding.contentDesc != desc) {
            binding.contentDesc = desc
            edit.contentDescription = desc.ifEmpty { null }
        }
        val fSize = if (node.fontSize > 0f) node.fontSize else 14f
        if (binding.fontSize != fSize) {
            binding.fontSize = fSize
            edit.setTextSize(TypedValue.COMPLEX_UNIT_DIP, fSize)
        }
        val spacing = node.letterSpacing / fSize
        if (edit.letterSpacing != spacing) edit.letterSpacing = spacing
        binding.typefaceKey = node.syncFieldTypeface(binding.typefaceKey) { family, weight, italic ->
            if (fonts != null) edit.typeface = fonts.resolveTypeface(family, weight, italic)
        }
        val field = node.fieldHints
        val darkMode = if (FIELD_SCHEME && field != null) field.traits and DARK_FIELD_BIT != 0 else windowDark
        if (FIELD_SCHEME && edit.isFocused) binding.syncSelection(edit, field, fieldTheme)
        val tColor = if (node.hasTextColor) node.textColor else if (darkMode) 0xFFF8FAFC.toInt() else 0xFF0F172A.toInt()
        if (!binding.textColorSet || binding.textColor != tColor) {
            binding.textColorSet = true
            binding.textColor = tColor
            edit.setTextColor(tColor)
        }
        if (CARET_COLOR) binding.syncCaret(edit, field)
        val hColor = if (field != null && ((field.traits and PLACEHOLDER_COLOURED_BIT) != 0 || field.placeholderColor != 0)) {
            field.placeholderColor
        } else if (darkMode) {
            0xFF94A3B8.toInt()
        } else {
            0xFF64748B.toInt()
        }
        if (!binding.hintColorSet || binding.hintColor != hColor) {
            binding.hintColorSet = true
            binding.hintColor = hColor
            edit.setHintTextColor(hColor)
        }
        val bg = resolveFieldBackground(node, darkMode)
        val rad = node.radiusTL * density
        val bPx = if (node.borderTop > 0f && node.borderColorTop != 0) {
            (node.borderTop * density).roundToInt().coerceAtLeast(1)
        } else {
            0
        }
        val bColor = if (bPx > 0) node.borderColorTop else 0
        if (!binding.bgColorSet || binding.bgColor != bg || binding.radiusPx != rad || binding.borderPx != bPx || binding.borderColor != bColor) {
            binding.bgColorSet = true
            binding.bgColor = bg
            binding.radiusPx = rad
            binding.borderPx = bPx
            binding.borderColor = bColor
            edit.background = GradientDrawable().apply {
                setColor(bg)
                cornerRadius = rad
                if (bPx > 0) setStroke(bPx, bColor)
            }
        }
    }

    private fun syncFieldInsets(binding: FieldBinding, field: FieldHints?, density: Float) {
        val edit = binding.view
        if (SINGLE_LINE_INPUTS && !binding.isMultiline) edit.syncOutline(binding)
        val left = ((field?.left ?: 0f) * density).roundToInt()
        val top = ((field?.top ?: 0f) * density).roundToInt()
        // Round each pair once so two half-pixel edges cannot take a pixel from the text.
        val right = if (field == null) 0 else ((field.left + field.right) * density).roundToInt() - left
        val bottom = if (field == null) 0 else ((field.top + field.bottom) * density).roundToInt() - top
        if (edit.paddingLeft != left || edit.paddingTop != top ||
            edit.paddingRight != right || edit.paddingBottom != bottom
        ) {
            edit.setPadding(left, top, right, bottom)
        }
        if (!edit.isLayoutRequested || (SINGLE_LINE_INPUTS && !binding.isMultiline)) return
        // Let EditText use extended padding to hide a partial second line.
        val limit = textareaLineLimit(edit, binding.heightPx - top - bottom)
        if (edit.maxLines != limit) edit.maxLines = limit
    }

    private fun syncTraitsAndPolicy(binding: FieldBinding, node: SceneNode, forceApply: Boolean) {
        val edit = binding.view
        val disabled = node.isDisabled
        val readonly = node.isReadonlyField
        val multiline = node.isFieldMultiline
        val acceptsSubmit = node.acceptsSubmit && !multiline
        val policy = (node.flags and FLAG_FIELD_POLICY) != 0
        val hasInput = (node.flags and FLAG_FIELD_INPUT) != 0
        val hasChange = (node.flags and FLAG_FIELD_CHANGE) != 0
        binding.controlledInput = hasInput && (node.flags and (FLAG_FIELD_LITERAL or FLAG_FIELD_COMPUTED)) != 0
        binding.changeOnlyMode = policy && !hasInput && hasChange
        binding.acceptsSubmit = acceptsSubmit

        val horizontal = when (node.textAlign) {
            1 -> Gravity.CENTER_HORIZONTAL
            2 -> Gravity.RIGHT
            3 -> Gravity.LEFT
            else -> Gravity.START
        }
        val gravity = (if (multiline) Gravity.TOP else Gravity.CENTER_VERTICAL) or horizontal
        if (edit.gravity != gravity) edit.gravity = gravity

        val multilineChanged = binding.isMultiline != multiline
        if (forceApply || multilineChanged) {
            binding.isMultiline = multiline
            edit.isSingleLine = !multiline
            edit.textDirection = View.TEXT_DIRECTION_FIRST_STRONG
            edit.includeFontPadding = !multiline
            if (!SINGLE_LINE_INPUTS && !multiline) {
                val padH = (10 * context.resources.displayMetrics.density).roundToInt()
                edit.setPadding(padH, 0, padH, 0)
            }
        }
        if (FIELD_LENGTH) binding.syncLength(node.fieldHints)
        if (forceApply || binding.isDisabled != disabled) {
            binding.isDisabled = disabled
            edit.isEnabled = !disabled
        }
        // A scheme change must leave the input connection and its composing span alone.
        var hints = node.fieldHints?.traits ?: 0
        if (FIELD_SCHEME) hints = hints and DARK_FIELD_BIT.inv()
        if (forceApply || binding.isReadonly != readonly) {
            binding.isReadonly = readonly
            if (readonly) {
                edit.keyListener = null
                edit.isCursorVisible = false
                edit.showSoftInputOnFocus = false
            } else {
                edit.keyListener = binding.defaultKeyListener
                edit.isCursorVisible = true
                edit.showSoftInputOnFocus = ((hints ushr 3) and 0x7) != 1
            }
        }

        if (forceApply || multilineChanged || binding.fieldHints != hints) {
            val nextSecure = (hints and SECURE_BIT) != 0
            val secureChanged = binding.isSecure != nextSecure
            binding.fieldHints = hints
            binding.isSecure = nextSecure
            if (!forceApply && !secureChanged && isComposing(edit)) {
                binding.deferredInputTypeHints = hints
            } else {
                binding.deferredInputTypeHints = null
                applyInputType(binding, hints)
            }
            applyImeAndAutofill(binding, hints)
        }
    }

    private fun applyInputType(binding: FieldBinding, hints: Int) {
        val edit = binding.view
        val cap = hints and 0x7
        val keyboard = (hints ushr 3) and 0x7
        val corrOff = (hints and CORRECTION_OFF_BIT) != 0
        val spellOff = (hints and SPELLING_OFF_BIT) != 0
        val secure = (hints and SECURE_BIT) != 0

        edit.showSoftInputOnFocus = !binding.isReadonly && keyboard != 1

        var inputType: Int = if (secure) {
            if (keyboard == 2) {
                InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD
            } else {
                InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_VARIATION_PASSWORD or
                    InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            }
        } else {
            when (keyboard) {
                2 -> InputType.TYPE_CLASS_NUMBER
                3 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
                4 -> InputType.TYPE_CLASS_PHONE
                5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                6 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
                else -> InputType.TYPE_CLASS_TEXT
            }
        }
        val isTextClass = (inputType and InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT
        if (isTextClass && !secure) {
            if (keyboard != 5 && keyboard != 6) {
                inputType = inputType or when (cap) {
                    1 -> InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                    2 -> InputType.TYPE_TEXT_FLAG_CAP_WORDS
                    3 -> InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
                    else -> 0
                }
            }
            if (corrOff || spellOff) {
                inputType = inputType or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            }
            if (binding.isMultiline) {
                inputType = inputType or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            }
        }

        if (edit.inputType != inputType) {
            val savedTypeface = edit.typeface
            val selStart = edit.selectionStart
            val selEnd = edit.selectionEnd
            binding.suppressWatch = true
            try {
                edit.inputType = inputType
                if (savedTypeface != null) edit.typeface = savedTypeface
                if (selStart >= 0 && selEnd >= 0) edit.restoreSelection(selStart, selEnd)
            } finally {
                binding.suppressWatch = false
            }
        }
    }

    private fun applyImeAndAutofill(binding: FieldBinding, hints: Int) {
        val edit = binding.view
        val returnKey = (hints ushr 6) and 0x7
        val content = (hints ushr 9) and 0x3F
        val corrOff = (hints and CORRECTION_OFF_BIT) != 0
        val spellOff = (hints and SPELLING_OFF_BIT) != 0
        val secure = (hints and SECURE_BIT) != 0

        val action = when (returnKey) {
            1 -> EditorInfo.IME_ACTION_DONE
            2 -> EditorInfo.IME_ACTION_GO
            3 -> EditorInfo.IME_ACTION_NEXT
            4 -> EditorInfo.IME_ACTION_SEARCH
            5 -> EditorInfo.IME_ACTION_SEND
            else -> EditorInfo.IME_ACTION_UNSPECIFIED
        }
        var ime = action or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        if (secure) ime = ime or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (edit.imeOptions != ime) {
            edit.imeOptions = ime
        }

        val autofillHint = when (content) {
            1 -> View.AUTOFILL_HINT_NAME
            10 -> View.AUTOFILL_HINT_USERNAME
            11, 12 -> View.AUTOFILL_HINT_PASSWORD
            13 -> "smsOTPCode"
            14 -> View.AUTOFILL_HINT_POSTAL_ADDRESS
            21 -> View.AUTOFILL_HINT_POSTAL_CODE
            36 -> View.AUTOFILL_HINT_PHONE
            37 -> View.AUTOFILL_HINT_EMAIL_ADDRESS
            else -> null
        }
        if (autofillHint != null) {
            edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_YES
            edit.setAutofillHints(autofillHint)
        } else if (content == 0 && corrOff && spellOff) {
            edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            edit.setAutofillHints()
        } else {
            edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_AUTO
            edit.setAutofillHints()
        }
    }

    private fun reconcileEngineText(binding: FieldBinding, engineText: String) {
        if (engineText == binding.lastAppliedEngineText) {
            binding.pendingEngineText = null
            return
        }
        binding.pendingEngineText = engineText
        maybeReleaseHeldEngineText(binding)
    }

    private fun maybeReleaseHeldEngineText(binding: FieldBinding) {
        if (binding.pendingTextPosts > 0 || binding.engineEditQueued) return
        // An input action can trim an edit back to the bound value without publishing a delta.
        val value = binding.pendingEngineText ?: binding.lastAppliedEngineText.takeIf {
            binding.controlledInput && it != binding.lastDispatchedText
        } ?: return
        if (!isComposing(binding.view)) applyEngineText(binding, value)
    }

    private fun recordEngineText(binding: FieldBinding, value: String) {
        binding.lastAppliedEngineText = value
        binding.lastDispatchedText = value
        binding.changeDraftOriginal = value
        binding.changeDraftDirty = false
        binding.pendingEngineText = null
    }

    private fun applyEngineText(binding: FieldBinding, value: String) {
        recordEngineText(binding, value)
        if (!android.text.TextUtils.equals(binding.view.text, value)) {
            setEditTextSafely(binding, value, preserveCursor = binding.view.hasFocus())
        }
    }

    private fun setEditTextSafely(binding: FieldBinding, value: String, preserveCursor: Boolean) {
        val edit = binding.view
        val selection = if (preserveCursor) {
            resolvePreservedSelection(edit.length(), edit.selectionStart, edit.selectionEnd, value)
        } else null
        binding.suppressWatch = true
        try {
            edit.setText(value)
            if (selection != null) edit.setSelection(selection.first, selection.second)
        } finally {
            binding.suppressWatch = false
        }
    }

    fun focusedField(): SavedFieldFocus? {
        for ((id, binding) in bindings) {
            val edit = binding.view
            if (edit.isFocused) {
                return SavedFieldFocus(
                    nodeId = id,
                    generation = binding.generation,
                    selectionStart = edit.selectionStart.coerceAtLeast(0),
                    selectionEnd = edit.selectionEnd.coerceAtLeast(0),
                )
            }
        }
        return null
    }

    fun restoreDeferredFocus() {
        pruneStaleFocusScopes()
        if (suppressFocusRestore() || bindings.isEmpty() || savedFocusByScope.isEmpty()) return
        if (bindings.values.any { it.view.isFocused }) return
        restoreSavedFocusIfEligible(bindings.keys)
    }

    fun restoreFocusIfLive(saved: SavedFieldFocus): Boolean {
        if (suppressFocusRestore() || bindings.values.any { it.view.isFocused }) return false
        val binding = bindings[saved.nodeId] ?: return false
        val node = scene.nodes[saved.nodeId] ?: return false
        if (binding.generation != saved.generation || node.generation != saved.generation ||
            node.isDisabled || node.inert || node.isCovered
        ) {
            return false
        }
        savedFocusByScope.remove(scene.enclosingEntryVisit(saved.nodeId))
        applyRestoredFocus(binding, saved.selectionStart, saved.selectionEnd)
        return true
    }

    private fun pruneStaleFocusScopes() {
        if (savedFocusByScope.isEmpty()) return
        savedFocusByScope.entries.removeIf { (visit, saved) ->
            (visit != 0L && !scene.hasEntryVisit(visit)) ||
                scene.nodes[saved.nodeId]?.generation != saved.generation
        }
    }

    private fun restoreSavedFocusIfEligible(live: Set<Int>) {
        if (savedFocusByScope.isEmpty() || live.isEmpty()) return
        for (id in live) {
            val binding = bindings[id] ?: continue
            val node = scene.nodes[id] ?: continue
            val scope = scene.enclosingEntryVisit(id)
            val saved = savedFocusByScope[scope] ?: continue
            if (saved.nodeId != id) continue
            savedFocusByScope.remove(scope)
            if (binding.generation != saved.generation || node.generation != saved.generation ||
                node.isDisabled || node.inert || node.isCovered
            ) {
                continue
            }
            applyRestoredFocus(binding, saved.selectionStart, saved.selectionEnd)
            return
        }
    }

    private fun applyRestoredFocus(binding: FieldBinding, selStart: Int, selEnd: Int) {
        binding.view.restoreSelection(selStart, selEnd)
        binding.view.requestFocus()
    }

    fun destroy() {
        canvasView?.fieldHost = null
        clearPredictiveBackTransform()
        savedFocusByScope.clear()
        retireExcept(emptySet(), 0, promptOnly = true)
    }

    private fun retireExcept(live: Set<Int>, rootOverride: Int, promptOnly: Boolean) {
        bindings.entries.removeIf { (id, binding) ->
            if (id in live) return@removeIf false
            val edit = binding.view
            if (edit.isFocused) {
                if (!promptOnly) {
                    val node = scene.nodes[id]
                    if (node != null && node.generation == binding.generation && node.isEditable &&
                        !node.isDisabled && scene.isHiddenByCoverOrInert(id, rootOverride)
                    ) {
                        val scope = scene.enclosingEntryVisit(id)
                        if (scope == 0L || scene.hasEntryVisit(scope)) {
                            savedFocusByScope[scope] = SavedFieldFocus(
                                nodeId = id,
                                generation = binding.generation,
                                selectionStart = edit.selectionStart.coerceAtLeast(0),
                                selectionEnd = edit.selectionEnd.coerceAtLeast(0),
                            )
                        }
                    }
                }
                context.getSystemService(InputMethodManager::class.java)
                    ?.hideSoftInputFromWindow(edit.windowToken, 0)
            }
            edit.pendingWindowFocus = null
            edit.binding = null
            edit.onCompositionChanged = null
            if (binding.isSecure) {
                if (edit.isFocused && binding.changeOnlyMode && binding.changeDraftDirty &&
                    scene.nodes[id]?.generation == binding.generation
                ) {
                    flushChangeDraft(id, binding)
                }
                recordEngineText(binding, "")
                setEditTextSafely(binding, "", preserveCursor = false)
            }
            rootLayout.removeView(edit)
            true
        }
    }

    private fun isReadonlyBlockedAction(action: Int): Boolean =
        action == AccessibilityNodeInfo.ACTION_SET_TEXT ||
            action == AccessibilityNodeInfo.ACTION_PASTE ||
            action == AccessibilityNodeInfo.ACTION_CUT ||
            (Build.VERSION.SDK_INT >= 30 &&
                action == AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)

    private fun isComposing(edit: EditText): Boolean {
        if (edit is ExactEditText && edit.inImeBatchEdit) return true
        val editable = edit.text ?: return false
        return BaseInputConnection.getComposingSpanStart(editable) >= 0
    }

    companion object {
        private const val CORRECTION_OFF_BIT = 1 shl 15
        private const val SPELLING_OFF_BIT = 1 shl 16
        private const val SECURE_BIT = 1 shl 17
        private const val PLACEHOLDER_COLOURED_BIT = 1 shl 18

        // TextView leaves space beyond the caret even when that pushes the line out of view.
        internal fun caretScrollY(scroll: Int, visible: Int, top: Int, bottom: Int): Int =
            if (visible < bottom - top) scroll else scroll.coerceIn(bottom - visible, top)

        internal fun resolveFieldBackground(node: SceneNode, darkMode: Boolean): Int = when {
            (node.bgColor ushr 24) != 0 -> node.bgColor
            node.isFieldBare -> Color.TRANSPARENT
            else -> if (darkMode) 0xFF1E293B.toInt() else 0xFFF1F5F9.toInt()
        }

        internal fun clampSelectionUtf16(text: CharSequence, offset: Int): Int {
            val clamped = offset.coerceIn(0, text.length)
            if (clamped > 0 && clamped < text.length &&
                Character.isHighSurrogate(text[clamped - 1]) &&
                Character.isLowSurrogate(text[clamped])
            ) {
                return clamped - 1
            }
            return clamped
        }

        internal fun resolvePreservedSelection(
            prevLength: Int,
            prevStart: Int,
            prevEnd: Int,
            nextText: String,
        ): Pair<Int, Int> {
            if (prevStart < 0 || prevEnd < 0 || (prevStart == prevLength && prevEnd == prevLength)) {
                return nextText.length to nextText.length
            }
            return clampSelectionUtf16(nextText, prevStart) to clampSelectionUtf16(nextText, prevEnd)
        }
    }
}
