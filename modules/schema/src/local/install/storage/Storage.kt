package exact.local.storage

import android.system.Os
import exact.android.ExactModuleContext
import java.io.File
import java.io.RandomAccessFile

private fun File.item(name: String): File {
    require(name.matches(Regex("[A-Za-z0-9_-][A-Za-z0-9._-]{0,190}")))
    val file = File(this, name)
    require(file.canonicalFile == file && (!file.exists() || file.isFile))
    return file
}

private fun <T> files(context: ExactModuleContext, cache: Boolean, use: (File) -> T): T {
    val app = checkNotNull(context.androidContext).applicationContext
    val base = if (cache) app.cacheDir else app.filesDir
    val root = File(base.canonicalFile, "source-files")
    return synchronized(app) {
        check(root.canonicalFile == root && (root.mkdirs() || root.isDirectory))
        RandomAccessFile(File(root, ".lock"), "rw").use { lock ->
            lock.channel.lock().use { use(root) }
        }
    }
}

suspend fun listFiles(context: ExactModuleContext, cache: Boolean): List<String> =
    files(context, cache) { root ->
        checkNotNull(root.list()).filter { runCatching { root.item(it).isFile }.getOrDefault(false) }.sorted()
    }

suspend fun readFile(context: ExactModuleContext, name: String, cache: Boolean): ByteArray =
    files(context, cache) { it.item(name).readBytes() }

suspend fun writeFile(
    context: ExactModuleContext, name: String, cache: Boolean, data: ByteArray, append: Boolean
): Boolean = files(context, cache) { root ->
    val item = root.item(name)
    val next = File.createTempFile(".next", null, root)
    try {
        next.outputStream().use { output ->
            if (append && item.exists()) item.inputStream().use { it.copyTo(output) }
            output.write(data)
            output.fd.sync()
        }
        Os.rename(next.path, item.path)
        true
    } finally {
        next.delete()
    }
}

suspend fun removeFile(context: ExactModuleContext, name: String, cache: Boolean): Boolean =
    files(context, cache) { root ->
        val item = root.item(name)
        if (!item.exists()) false else item.delete().also { check(it) }
    }
