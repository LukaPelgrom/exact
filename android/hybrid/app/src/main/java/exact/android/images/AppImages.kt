package exact.android.images

import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.LinkOption
import java.nio.file.StandardOpenOption
import java.util.concurrent.ConcurrentHashMap

/**
 * Decodes of the app's own files, held while the scene shows them. The app may write or
 * replace a file after its image mounts, so, as on Apple, no decode outlives the images that
 * show it, and a miss is read again once the scene's images are next counted.
 */
internal class AppImages<K : Any, B : Any>(private val files: AppFiles, private val urlOf: (K) -> String) {
    private val held = ConcurrentHashMap<K, B>()
    private val missed = ConcurrentHashMap.newKeySet<K>()

    /** The bytes of the file [url] names, or null when it is refused, missing or not 1..[limit] bytes. */
    fun read(url: String, limit: Int): ByteArray? {
        val path = files.path(url) ?: return null
        return try {
            FileChannel.open(path, StandardOpenOption.READ, LinkOption.NOFOLLOW_LINKS).use { channel ->
                val size = channel.size()
                if (size <= 0 || size > limit) return null
                val buffer = ByteBuffer.allocate(size.toInt())
                while (buffer.hasRemaining() && channel.read(buffer) >= 0) Unit
                if (buffer.hasRemaining()) null else buffer.array()
            }
        } catch (_: Exception) {
            null
        }
    }

    operator fun get(key: K): B? = held[key]

    /** True unless [key] is held or was missed since the last [sync]. */
    fun wanted(key: K): Boolean = !held.containsKey(key) && !missed.contains(key)

    /** Reads [key]'s file of 1..[limit] bytes and holds its decode; false on a miss. */
    fun load(key: K, limit: Int, current: () -> Boolean, decode: (ByteArray) -> B?): Boolean {
        val image = read(urlOf(key), limit)?.let(decode)
        // A retired worker cannot repopulate the cache after sync has dropped its URL.
        synchronized(this) {
            if (!current()) return false
            if (image == null) {
                missed.add(key)
                return false
            }
            held[key] = image
            return true
        }
    }

    /** Drops the decodes of files that no image in [shown] names, and forgets every miss. */
    @Synchronized
    fun sync(shown: Set<String>) {
        held.keys.retainAll { urlOf(it) in shown }
        missed.clear()
    }
}
