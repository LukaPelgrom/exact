package exact.android

/** One activity's splash, driven only by the UI thread. */
internal class SplashExit(
    private val post: (Runnable, Long) -> Boolean,
    private val cancel: (Runnable) -> Unit,
    clearBackground: () -> Unit,
) {
    private var ready = false
    private var removeView: (() -> Unit)? = null
    private val dismiss = Runnable { finish() }
    var backgroundCleared = false
        private set

    // Both windows can commit. A timeout releases only the splash.
    private var firstFrame: Runnable? = Runnable {
        if (!backgroundCleared) {
            backgroundCleared = true
            clearBackground()
            finish()
        }
    }

    fun afterApply(scene: SceneState): Runnable? {
        val frame = firstFrame ?: return null
        if (scene.nodes.isEmpty()) return null
        if (scene.nodes.size == 1) {
            val root = scene.roots.singleOrNull()?.let(scene.nodes::get)
            if (root != null && root.kind == KIND_BOX && !root.isDialogRoot && root.children.isEmpty()) return null
        }
        firstFrame = null
        return frame
    }

    fun handoff(separateWindow: Boolean = false, remove: () -> Unit) {
        if (ready || separateWindow) {
            remove()
            return
        }
        removeView = remove
        if (!post(dismiss, 1_000L)) finish()
    }

    fun finish() {
        ready = true
        val remove = removeView ?: return
        removeView = null
        cancel(dismiss)
        remove()
    }
}
