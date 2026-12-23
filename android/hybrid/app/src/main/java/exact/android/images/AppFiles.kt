package exact.android.images

import java.io.File
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.Path
import java.nio.file.attribute.BasicFileAttributes

/**
 * The app's own files that an `image` or a `video` can show (LLP 1069.002 D7), named as on Apple:
 * `app:/data/<p>` under [data] (kept), `app:/cache/<p>` under [cache] (refetchable) and
 * `app:/tmp/<p>` under [tmp] (scratch). [forApp] places them in the app's private storage.
 *
 * A name is literal path components: no `%`, backslash or NUL, and no empty, `.` or `..`
 * component. Each component below the root is read without following a link, so a link
 * anywhere below the root is refused, as `O_NOFOLLOW_ANY` refuses it on Apple.
 *
 * Only the app writes under its roots. A player reopens the checked path. The image
 * reader also refuses a link in the last component when it opens the file.
 */
internal class AppFiles(private val data: File, private val cache: File, private val tmp: File) {
    /** The regular file [url] names, or null when it is refused or missing. */
    fun path(url: String): Path? {
        val parts = url.split('/')
        if (parts.size < 3 || parts[0] != "app:") return null
        if (url.any { it == '\u0000' || it == '\\' || it == '%' }) return null
        val names = parts.subList(2, parts.size)
        if (names.any { it.isEmpty() || it == "." || it == ".." }) return null
        val root = when (parts[1]) {
            "data" -> data
            "cache" -> cache
            "tmp" -> tmp
            else -> return null
        }
        return try {
            // A link above the root belongs to the system, so the walk starts at the root's real path.
            var path: Path = root.toPath().toRealPath()
            for ((index, name) in names.withIndex()) {
                path = path.resolve(name)
                val attributes =
                    Files.readAttributes(path, BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)
                val expected = if (index == names.size - 1) attributes.isRegularFile else attributes.isDirectory
                if (!expected) return null
            }
            path
        } catch (_: Exception) {
            null
        }
    }

    companion object {
        fun forApp(filesDir: File, cacheDir: File) =
            AppFiles(File(filesDir, "data"), File(cacheDir, "cache"), File(cacheDir, "tmp"))
    }
}
