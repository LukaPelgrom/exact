package exact.android

import android.view.MotionEvent

internal fun ExactCanvasView.hitTest(
    xDp: Float, yDp: Float, editorId: Int = 0, wheel: Boolean = false,
): CanvasHitResult =
    hitTestScene(
        scene,
        renderRootOverride,
        ::gestureTransform,
        xDp,
        yDp,
        nativeViewsEnabled,
        hiddenReorderRowId(),
        editorId,
        wheel,
    )

internal fun ExactCanvasView.isPointOverContractOverlay(event: MotionEvent): Boolean {
    if (!nativeViewsEnabled || density <= 0f) return false
    if (event.actionMasked == MotionEvent.ACTION_HOVER_EXIT) return false
    val hits = hitTest(event.x / density, event.y / density)
    return hits.nativeViewId == 0 && hits.hitAny
}

internal fun ExactCanvasView.handleGenericMotion(event: MotionEvent): Boolean {
    val a = event.actionMasked
    if (a == MotionEvent.ACTION_SCROLL) {
        if (CANVAS_SCROLL) return scrollByWheel(event, nativeViewsEnabled)
        return nativeViewsEnabled && hasVisibleNativeViewAt?.invoke(event.x, event.y) == true && isPointOverContractOverlay(event)
    }
    if (a == MotionEvent.ACTION_HOVER_ENTER || a == MotionEvent.ACTION_HOVER_MOVE || a == MotionEvent.ACTION_HOVER_EXIT) {
        return false
    }
    return isPointOverContractOverlay(event)
}
