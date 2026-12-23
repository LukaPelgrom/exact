package exact.android

internal fun testNativePress() {
    val scene = SceneState()
    fun button(id: Int) = SceneNode(id).apply {
        flags = FLAG_PRESSABLE
        scene.nodes[id] = this
    }
    val first = button(1)
    val second = button(2)
    scene.roots = intArrayOf(first.id, second.id)
    val calls = mutableListOf<Pair<Long, Int>>()
    val pending = ArrayDeque<() -> Unit>()
    var focused = true
    val press = NativePress(scene, { focused }, pending::addLast) { rev, id, _ -> calls.add(rev to id) }
    fun drain() {
        while (pending.isNotEmpty()) pending.removeFirst()()
    }
    val keyUp = press.begin(first)
    val click = press.begin(second)
    click()
    click()
    keyUp()
    scene.revision++
    press.begin(first)()
    drain()
    check(calls == listOf(0L to 2, 1L to 1))

    calls.clear()
    fun cancel(change: () -> Unit) {
        press.begin(first)()
        change()
        drain()
        check(calls.isEmpty())
    }
    cancel { press.interrupt() }
    cancel { focused = false }
    focused = true
    cancel { first.inert = true }
    first.inert = false
    cancel { first.generation++ }
    cancel { scene.generation++ }
    cancel { button(first.id) }
}
