package exact.android

internal const val VIEWPORT_SCHEME = true

open class WindowScheme {
    external fun setDark(handle: Long, dark: Boolean, nowMs: Long): Boolean

    // The UI compares system samples. The displayed scene can still be one frame behind.
    private var observed = false

    internal inline fun sampleScheme(dark: Boolean, paletteChanged: Boolean, post: (Boolean) -> Unit) {
        if (observed == dark && !paletteChanged) return
        observed = dark
        post(dark)
    }

    // After boot only the owner reads or changes these fields.
    private var applied = false
    private var requested = false
    private var queued: Boolean? = null

    internal fun startScheme(dark: Boolean) {
        observed = dark
        applied = dark
        requested = dark
    }

    internal val pending get() = requested != applied

    internal fun requestScheme(dark: Boolean, paletteChanged: Boolean): Boolean {
        requested = dark
        if (paletteChanged) queued = applied
        return paletteChanged || pending
    }

    internal inline fun <T> drainScheme(accept: (Boolean) -> Boolean, take: () -> T): T {
        if (pending && accept(requested)) {
            applied = requested
            queued = applied
        }
        return take()
    }

    // A whole scene follows any older flight and its command-only updates.
    internal fun takeScheme(ready: Boolean): Boolean? {
        if (!ready) return null
        return queued.also { queued = null }
    }
}
