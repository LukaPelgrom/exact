package exact.android

import android.content.Context
import android.graphics.Rect
import android.graphics.SurfaceTexture
import android.media.MediaPlayer
import android.view.TextureView
import android.view.View
import android.widget.FrameLayout
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files

/** Sends `EXVD` rows to the video host and checks what its player is told. */
internal object VideoPlaybackTest {
    private const val PAUSED = 1
    private const val PLAYING = 0
    private const val CONTROLS = 1 shl 5

    private class Clip(beforeShown: Clip.() -> Unit = { row(PAUSED) }) {
        private val scene = SceneState()
        val context = Context().apply { resources.displayMetrics.density = 1f }
        val layout = FrameLayout(context)
        private val canvas = ExactCanvasView(context).apply { setSizeForTest(200, 200) }
        val host = ExactVideoHost(context, layout, scene, canvas) { it }
        lateinit var player: MediaPlayer
            private set

        init {
            layout.addView(canvas)
            scene.nodes[1] = SceneNode(1).apply {
                kind = KIND_VIDEO
                width = 100f
                height = 100f
            }
            beforeShown()
            show()
        }

        private fun show() {
            scene.roots = intArrayOf(1)
            host.sync()
            val view = layout.getChildAt(0) as TextureView
            view.surfaceTextureListener.onSurfaceTextureAvailable(SurfaceTexture(), 100, 100)
            player = MediaPlayer.latest
        }

        /** Takes the video off screen and back, which gives it another player. */
        fun leaveAndReturn(leaving: () -> Unit = host::sync, offScreen: () -> Unit = {}) {
            scene.roots = intArrayOf()
            leaving()
            offScreen()
            show()
        }

        fun row(
            flags: Int, volume: Float = 1f, rate: Float = 1f, position: Float = -1f, whole: Boolean = false,
            file: String = "clip.mp4",
        ) {
            val src = (if (':' in file) file else "https://example.org/$file").toByteArray()
            val tail = ByteBuffer.allocate(64 + src.size).order(ByteOrder.LITTLE_ENDIAN)
            tail.putInt(0x45585644).put(if (whole) 1 else 0).putInt(0).putInt(1)
            tail.putInt(1).putInt(flags).put(0).putFloat(volume).putFloat(rate).putFloat(position)
            tail.putInt(src.size).put(src).flip()
            host.applyTail(tail)
            check(!tail.hasRemaining()) { "the host left ${tail.remaining()} bytes of the row" }
            host.sync()
        }

        fun told(expected: String, label: String) {
            val calls = player.take()
            check(calls == expected) { "$label: expected <$expected>, got <$calls>" }
        }
    }

    @JvmStatic
    fun main(args: Array<String>) {
        whilePaused()
        whilePlaying()
        afterTheEnd()
        replayFromTheEnd()
        beforePreparation()
        fromTheAppsFolders()
        if (ExactVideoControls.ENABLED) {
            fromTheControls()
            levelsFromTheControls()
        }
        println("VideoPlaybackTest passed")
    }

    private fun whilePaused() {
        val clip = Clip()
        clip.player.prepare()
        clip.told("volume 1.0,1.0 seek 0 closest", "open")
        clip.row(PAUSED, volume = 0.2f, rate = 2f, position = 12.5f)
        clip.told("volume 0.2,0.2 seek 12500 closest", "levels and a time")
        clip.row(PAUSED, volume = 0.2f, rate = 2f, position = 12.5f)
        clip.row(PAUSED, volume = 0.2f, rate = 2f)
        clip.told("", "the same time, then none")
        clip.row(PLAYING, volume = 0.2f, rate = 2f)
        clip.told("start speed 2.0", "play")
    }

    private fun whilePlaying() {
        val clip = Clip()
        clip.player.prepare()
        clip.player.take()
        // The player has not reported either start yet.
        clip.row(PLAYING)
        clip.row(PAUSED)
        clip.row(PLAYING)
        clip.host.onPause()
        clip.host.onResume()
        clip.told("start pause start pause start", "a pause before the player reports its start")
        clip.player.playing = true
        clip.row(PLAYING, rate = 0.5f)
        clip.told("speed 0.5", "a new speed during playback")
        // A stream can still report the playback from before a pause.
        clip.row(PAUSED, rate = 0.5f)
        clip.row(PAUSED, rate = 2f)
        clip.told("pause", "a new speed after a pause")
        clip.row(PLAYING, rate = 2f)
        clip.told("start speed 2.0", "resume before the player reports the pause")
    }

    /** As in HTML, a video that reached its end stays stopped after a seek until the next Play. */
    private fun afterTheEnd() {
        val clip = Clip()
        clip.player.prepare()
        clip.row(PLAYING)
        clip.player.take()
        clip.player.complete()
        clip.row(PLAYING, position = 3f)
        clip.host.onPause()
        clip.host.onResume()
        clip.told("seek 3000 closest", "a new time after the end")
        clip.leaveAndReturn()
        clip.player.prepare()
        clip.told("volume 1.0,1.0 seek 3000 closest", "back on screen")
        clip.row(PAUSED, position = 3f)
        clip.row(PLAYING, position = 3f)
        clip.told("start", "the next Play")
        clip.player.complete()
        clip.row(PLAYING, position = 5f)
        clip.leaveAndReturn()
        clip.row(PAUSED, position = 5f)
        clip.row(PLAYING, position = 5f)
        clip.player.prepare()
        clip.told("volume 1.0,1.0 seek 5000 closest start", "Play while the next player prepares")
        clip.player.complete()
        clip.leaveAndReturn()
        clip.row(PAUSED, position = 5f)
        clip.row(PLAYING, position = 5f)
        clip.player.prepare()
        clip.told("volume 1.0,1.0 start", "a finished video starts over")
        clip.player.complete()
        clip.leaveAndReturn(offScreen = {
            clip.row(PAUSED, position = 5f)
            clip.row(PLAYING, position = 5f, whole = true)
        })
        clip.player.prepare()
        clip.told("volume 1.0,1.0 start", "Play in a whole snapshot while off screen")
        clip.player.complete()
        clip.row(PAUSED, position = 5f)
        clip.host.onPause()
        clip.row(PLAYING, position = 5f)
        clip.leaveAndReturn()
        clip.host.onResume()
        clip.player.prepare()
        clip.told("volume 1.0,1.0 start", "Play in the background before the surface is lost")
    }

    private fun replayFromTheEnd() {
        val clip = Clip { row(PLAYING) }
        clip.player.prepare()
        clip.player.take()
        for (millis in listOf(60_000, 75_000, 59_999)) {
            val target = millis / 1000f
            clip.player.complete()
            clip.row(PAUSED, position = target)
            clip.told("seek $millis closest", "seek after completion")
            clip.row(PLAYING, position = target)
            val replay = millis >= clip.player.duration
            clip.told(if (replay) "seek 0 start" else "start", "Play after seeking to $target")
        }
        fun playOffScreen(target: Float, expected: String) {
            clip.player.complete()
            clip.leaveAndReturn(offScreen = {
                clip.row(PAUSED, position = target)
                clip.row(PLAYING, position = target)
            })
            clip.player.prepare()
            clip.told("volume 1.0,1.0 $expected", "Play after seeking to $target off screen")
        }
        playOffScreen(75f, "start")
        playOffScreen(5f, "seek 5000 closest start")
    }

    private fun beforePreparation() {
        val clip = Clip()
        clip.row(PAUSED, volume = 0.5f, rate = 4f, position = 7f)
        // The app clears the time again as it starts playback.
        clip.row(PLAYING, volume = 0.5f, rate = 4f)
        clip.told("", "a player that is not ready")
        clip.player.prepare()
        clip.told("volume 0.5,0.5 seek 7000 closest start speed 4.0", "ready")
        clip.row(PLAYING, volume = 0.5f, rate = 4f, position = 7f)
        clip.told("seek 7000 closest", "the same time after the app cleared it")
        val below = Clip {
            row(PAUSED, position = 7f)
            row(PLAYING)
        }
        below.player.prepare()
        below.told("volume 1.0,1.0 seek 7000 closest start", "before the video is on screen")
        val leaving = Clip()
        leaving.row(PAUSED, position = 7f)
        leaving.row(PLAYING)
        leaving.leaveAndReturn()
        leaving.player.prepare()
        leaving.told("volume 1.0,1.0 seek 7000 closest start", "off screen before the player is ready")
        leaving.leaveAndReturn(
            leaving = { leaving.row(PAUSED, position = 9f, file = "next.mp4") },
            offScreen = { leaving.row(PLAYING, file = "next.mp4") },
        )
        leaving.player.prepare()
        leaving.told("volume 1.0,1.0 seek 9000 closest start", "another source as the video leaves")
    }

    private fun fromTheAppsFolders() {
        val storage = Files.createTempDirectory("exact-video").toFile()
        try {
            val clip = Clip()
            clip.context.storage = storage
            val data = File(storage, "files/data").apply { mkdirs() }
            File(data, "clip.mp4").writeText("a saved clip")
            File(storage, "files/clip.mp4").writeText("outside the folders")
            clip.row(PAUSED, file = "app:/data/clip.mp4")
            val opened = MediaPlayer.latest
            check(opened.source == "a saved clip" && !opened.released) { "a saved clip opened ${opened.source}" }
            // An image of this size is refused.
            val size = (16 shl 20) + 1
            RandomAccessFile(File(data, "long.mp4"), "rw").use { it.setLength(size.toLong()) }
            clip.row(PAUSED, file = "app:/data/long.mp4")
            check(MediaPlayer.latest.source?.length == size) { "a long clip did not open" }
            for (name in listOf("missing.mp4", "../clip.mp4")) {
                clip.row(PAUSED, file = "app:/data/$name")
                val refused = MediaPlayer.latest
                check(refused !== opened && refused.source == null && refused.released) {
                    "$name opened ${refused.source}"
                }
            }
        } finally {
            storage.deleteRecursively()
        }
    }

    private fun fromTheControls() {
        val clip = Clip()
        clip.player.prepare()
        clip.row(PLAYING or CONTROLS)
        clip.player.take()
        val controls = ExactVideoControls.latest
        check(controls.readPlaying() == true) { "the controls offer Play during playback" }
        clip.player.playing = true
        controls.onTogglePlayPause()
        clip.told("pause", "Pause in the controls")
        check(controls.readPlaying() == false) { "the controls offer Pause after a pause" }
        controls.onTogglePlayPause()
        clip.told("start", "Play in the controls")
        clip.player.complete()
        controls.onSeekTo(4_000)
        clip.row(PAUSED or CONTROLS)
        clip.host.onPause()
        clip.row(PLAYING or CONTROLS)
        clip.host.onResume()
        clip.told("seek 4000 start", "an authored Play while the app is in the background")
        clip.player.complete()
        clip.host.onPause()
        controls.onTogglePlayPause()
        clip.host.onResume()
        clip.told("seek 0 start", "a tap on Play that arrives after the app pauses")
        clip.player.complete()
        controls.onSeekTo(4_000)
        controls.onSeekTo(60_000)
        controls.onTogglePlayPause()
        clip.told("seek 4000 seek 60000 seek 0 start", "scrub back to the end before Play")
    }

    private fun levelsFromTheControls() {
        val clip = Clip()
        clip.player.prepare()
        clip.row(PAUSED or CONTROLS, volume = 0.2f, rate = 2f)
        clip.player.take()
        val controls = ExactVideoControls.latest
        controls.onTogglePlayPause()
        clip.told("start speed 2.0", "Play in the controls at the app's speed")
        controls.onToggleMute()
        controls.onToggleMute()
        clip.told("volume 0.0,0.0 volume 0.2,0.2", "sound off and on again in the controls")
    }
}

/** Stands in for the control bar and keeps what the host gave it. */
internal class ExactVideoControls(
    context: Context,
    rootLayout: FrameLayout,
    scene: SceneState,
    nodeId: Int,
    canvasView: ExactCanvasView,
    val onTogglePlayPause: () -> Unit,
    val onSeekTo: (Int) -> Unit,
    val onToggleMute: () -> Unit,
    val readPlaying: () -> Boolean?,
    readMuted: () -> Boolean,
    readCompleted: () -> Boolean,
    readPositionMs: () -> Int,
    readDurationMs: () -> Int,
) : VideoTouch {
    init {
        latest = this
    }

    override fun hitsBar(fromBottomDp: Float) = false
    override fun tap() {}
    fun syncGeometry(video: View, clip: Rect?) {}
    fun syncState() {}
    fun setInteractive(interactive: Boolean) {}
    fun onPlaybackCompleted() {}
    fun onLifecyclePause() {}
    fun onLifecycleResume() {}
    fun detach() {}

    companion object {
        const val ENABLED = true
        lateinit var latest: ExactVideoControls
    }
}
