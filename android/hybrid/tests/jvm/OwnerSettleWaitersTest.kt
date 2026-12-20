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
    check(waiters.takeReadyOnNoDelta(7, idleNow = false).isNullOrEmpty())
    check(waiters.takeReadyOnDelta(8, 9) == listOf(first.action, second.action))

    val current = waiter(9, "current")
    val withheld = waiter(10, "withheld")
    waiters.add(current)
    waiters.add(withheld)
    check(waiters.takeReadyOnNoDelta(9, idleNow = false) == listOf(later.action, current.action))
    check(waiters.takeReadyOnNoDelta(0, idleNow = true) == listOf(withheld.action))
    check(waiters.isEmpty())
}
