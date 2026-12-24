package exact.android

internal fun testOwnerSettleWaiters() {
    fun waiter(target: Long, label: String) = OwnerSettleWaiter(target, followUpAllowed = true) {
        error("The owner ran $label before posting it to the UI")
    }

    val first = waiter(7, "first")
    val second = waiter(7, "second")
    val later = waiter(8, "later")
    val waiters = arrayListOf(first, second, later)
    check(waiters.takeReadyOnDelta(0, 7).isNullOrEmpty())
    check(waiters.takeReadyOnDelta(7, 8).isNullOrEmpty())
    check(waiters.takeReadyOnNoDelta(7, pending = true, inFlight = true).isNullOrEmpty())
    check(waiters.takeReadyOnDelta(8, 9) == listOf(first.action, second.action))

    val current = waiter(9, "current")
    val withheld = waiter(10, "withheld")
    waiters.add(current)
    waiters.add(withheld)
    // Acknowledging the previous flight does not imply that the follow-up
    // could be measured. Even the already-acknowledged waiter must wait.
    repeat(2) { check(waiters.takeReadyOnNoDelta(9, pending = true, inFlight = false).isNullOrEmpty()) }
    check(waiters.takeReadyOnNoDelta(9, pending = true, inFlight = true) == listOf(later.action, current.action))
    check(waiters.takeReadyOnNoDelta(0, pending = false, inFlight = false) == listOf(withheld.action))
    check(waiters.isEmpty())
}

internal fun testWindowScheme() {
    val theme = ExactThemeState()
    theme.startScheme(true)
    val events = mutableListOf<String>()
    var accept = false

    fun drain(whole: Boolean) {
        val scheme = theme.drainScheme(
            accept = {
                events.add("request $it")
                accept
            },
            take = {
                events.add("frame")
                theme.takeScheme(whole)
            },
        )
        decodeScene(scheme, { events.add("decode") }, { dark, syncingDialogs ->
            check(syncingDialogs)
            events.add("show $dark")
        }) { throw it }
    }

    fun sample(dark: Boolean, palette: Boolean = false) {
        theme.sampleScheme(dark, palette) { next ->
            events.add("post $next")
            if (theme.requestScheme(next, palette)) drain(whole = true)
        }
    }

    sample(true)
    check(events.isEmpty())
    sample(false)
    check(events == listOf("post false", "request false", "frame", "decode"))
    events.clear()

    // A palette can change while layout still refuses the requested scheme.
    sample(false, palette = true)
    check(events == listOf("post false", "request false", "frame", "decode", "show true"))
    events.clear()

    // The next drain retries before taking a frame. Only a whole frame can carry the change.
    accept = true
    drain(whole = false)
    drain(whole = true)
    check(events == listOf("request false", "frame", "decode", "frame", "decode", "show false"))
    check(theme.takeScheme(true) == null)
    decodeScene(true, { error("decode") }, { _, _ -> error("presented a refused frame") }) {
        check(it.message == "decode")
    }

    // Withdrawing a refused change leaves nothing to retry.
    accept = false
    sample(true)
    check(theme.pending)
    sample(false)
    check(!theme.pending)
}
