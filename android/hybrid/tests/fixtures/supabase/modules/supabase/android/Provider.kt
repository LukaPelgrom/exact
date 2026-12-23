package exact.local.supabase

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import exact.android.ExactModuleContext
import java.io.File
import java.io.RandomAccessFile
import java.security.KeyStore
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

private const val PROJECT = "replace-with-project-ref"
private const val PUBLISHABLE_KEY = "replace-with-publishable-key"

private fun sessionKey(create: Boolean): SecretKey {
    val alias = "supabase-$PROJECT"
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    store.getKey(alias, null)?.let { return it as SecretKey }
    check(create)
    val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    val spec = KeyGenParameterSpec.Builder(alias, purposes)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    return KeyGenerator.getInstance("AES", "AndroidKeyStore").run {
        init(spec)
        generateKey()
    }
}

private fun <T> ExactModuleContext.withSession(block: BatchSession.() -> T): T {
    val api = Supabase(PROJECT, PUBLISHABLE_KEY)
    val app = checkNotNull(androidContext).applicationContext
    val root = File(app.noBackupFilesDir, "supabase-$PROJECT")
    // Coordinate workers in this app and take a file lock against other processes.
    return synchronized(app) {
        check(root.mkdirs() || root.isDirectory)
        RandomAccessFile(File(root, "lock"), "rw").use { lock ->
            lock.channel.lock().use {
                checkNotNull(androidContext)
                BatchSession(root, ::sessionKey, api) { System.currentTimeMillis() / 1000 }.block()
            }
        }
    }
}

suspend fun openSession(context: ExactModuleContext, createAfterSignOut: Boolean): String =
    context.withSession { open(createAfterSignOut) }

suspend fun pushNotes(context: ExactModuleContext, login: String, bodies: List<String>): Boolean {
    context.withSession { push(login, bodies) }
    return true
}

suspend fun signOut(context: ExactModuleContext, login: String): Boolean =
    context.withSession { signOut(login) }
