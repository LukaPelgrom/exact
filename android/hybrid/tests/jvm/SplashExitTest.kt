package exact.android

internal fun testSplashExit() {
    fun checkLaunch(label: String, node: SceneNode, stalled: Boolean = false, animated: Boolean = false) {
        val scene = SceneState()
        val root = SceneNode(1)
        scene.roots = intArrayOf(root.id)
        scene.nodes[root.id] = root
        var timeout: Runnable? = null
        var removed = 0
        var cleared = 0
        val exit = SplashExit(
            { task, delay ->
                check(delay == 1_000L && timeout == null)
                timeout = task
                true
            },
            { task -> if (task === timeout) timeout = null },
            { cleared++ },
        )
        exit.handoff(animated) { removed++ }
        val timer = timeout
        check((timer == null) == animated) { "$label used the wrong handoff rule" }
        check(exit.afterApply(scene) == null) { "$label armed on the empty root" }
        if (stalled) timer!!.run()
        val alreadyGone = if (stalled || animated) 1 else 0
        check(removed == alreadyGone && cleared == 0) { "$label cleared before content" }

        if (node.id == root.id) {
            scene.nodes[root.id] = node
        } else {
            root.children = intArrayOf(node.id)
            node.parentId = root.id
            scene.nodes[node.id] = node
        }
        val frame = checkNotNull(exit.afterApply(scene)) { "$label missed the first frame" }
        check(exit.afterApply(scene) == null) { "$label armed twice" }
        check(removed == alreadyGone && cleared == 0 && !exit.backgroundCleared) {
            "$label changed the window during apply"
        }
        frame.run()
        check(removed == 1 && cleared == 1 && timeout == null && exit.backgroundCleared) {
            "$label did not release on draw"
        }
        frame.run() // The other window can commit the same scene.
        timer?.run()
        exit.finish()
        check(removed == 1 && cleared == 1 && exit.afterApply(scene) == null)
    }

    checkLaunch("video", SceneNode(1).apply { kind = KIND_VIDEO })
    checkLaunch("field", SceneNode(1).apply { kind = KIND_FIELD })
    checkLaunch("dialog", SceneNode(1).apply { flags = FLAG_DIALOG_ROOT })
    checkLaunch("transparent child", SceneNode(2).apply { opacity = 0f })
    checkLaunch("pending image", SceneNode(2).apply { kind = KIND_IMAGE }, stalled = true)
    checkLaunch("animated icon", SceneNode(2), animated = true)

    var removed = 0
    var clears = 0
    fun exit() = SplashExit({ _, _ -> true }, {}, { clears++ })
    val warm = exit()
    check(warm.afterApply(SceneState()) == null)
    val content = SceneState().apply {
        roots = intArrayOf(1)
        nodes[1] = SceneNode(1).apply { kind = KIND_TEXT }
    }
    warm.afterApply(content)!!.run()
    warm.handoff { removed++ }
    check(removed == 1 && clears == 1)

    val refused = exit()
    refused.finish()
    refused.handoff { removed++ }
    check(removed == 2 && clears == 1)

    val destroyed = exit()
    destroyed.handoff { removed++ }
    destroyed.finish()
    check(removed == 3 && clears == 1)
}
