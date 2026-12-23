package exact.local.supabase

import java.io.File
import java.io.IOException
import java.nio.file.Files
import javax.crypto.KeyGenerator

object SupabaseTest {
    @JvmStatic
    fun main(args: Array<String>) {
        val root = Files.createTempDirectory("guest").toFile()
        try {
            exercise(root)
        } finally {
            root.deleteRecursively()
        }
    }

    private fun exercise(root: File) {
        val key = KeyGenerator.getInstance("AES").generateKey()
        val calls = mutableListOf<String>()
        val batch = listOf("first", "second")
        var now = 100L
        var next: Tokens? = Tokens("guest", "access-1", "refresh-1", 160)
        var refuseSave = false
        var loseReply = false
        val api = object : Service {
            override fun authenticate(refresh: String?, started: Long): Tokens {
                check(started == now)
                calls.add(refresh ?: "signup")
                return next ?: throw IOException()
            }

            override fun insert(access: String, bodies: List<String>) {
                check(bodies == batch)
                calls.add("insert $access")
                if (loseReply) throw IOException()
            }

            override fun revoke(access: String) {
                calls.add("logout $access")
                if (loseReply) throw IOException()
            }
        }
        fun launch() = BatchSession(root, { writing ->
            if (writing && refuseSave) throw IOException()
            key
        }, api) { now }

        val login = launch().open(false)
        check(login.isNotEmpty() && login !in listOf("guest", "access-1", "refresh-1"))
        check(launch().open(false) == login)
        check(calls == listOf("signup"))
        val file = File(root, "session")
        check(!file.readBytes().decodeToString().contains("refresh-1"))

        next = Tokens("other", "access-2", "refresh-2", 300)
        check(runCatching { launch().push(login, batch) }.isFailure)
        next = Tokens("guest", "access-2", "refresh-2", 300)
        refuseSave = true
        check(runCatching { launch().push(login, batch) }.isFailure)
        check(calls == listOf("signup", "refresh-1", "refresh-1"))
        refuseSave = false
        calls.clear()

        // Losing the write reply must not lose the rotated session or replay the write.
        loseReply = true
        check(runCatching { launch().push(login, batch) }.isFailure)
        check(calls == listOf("refresh-1", "insert access-2"))
        loseReply = false
        launch().push(login, batch)
        check(calls.last() == "insert access-2" && calls.size == 3)
        now = 301
        next = Tokens("guest", "access-3", "refresh-3", 600)
        launch().push(login, batch)
        check(calls.takeLast(2) == listOf("refresh-2", "insert access-3"))

        check(launch().signOut(login))
        check(calls.last() == "logout access-3")
        calls.clear()
        check(launch().open(false).isEmpty())
        check(runCatching { launch().push(login, batch) }.isFailure)
        check(calls.isEmpty())
        val replacement = launch().open(true)
        check(replacement != login)
        check(runCatching { launch().push(login, batch) }.isFailure)
        check(runCatching { launch().signOut(login) }.isFailure)
        check(calls == listOf("signup"))
        now = 601
        next = Tokens("guest", "access-4", "refresh-4", 900)
        check(launch().signOut(replacement))
        check(calls.takeLast(2) == listOf("refresh-3", "logout access-4"))

        loseReply = true
        val unconfirmed = launch().open(true)
        check(!launch().signOut(unconfirmed))
        check(calls.last() == "logout access-4")
        check(launch().open(false).isEmpty())
        loseReply = false
        val offline = launch().open(true)
        now = 901
        next = null
        check(!launch().signOut(offline))
        check(calls.last() == "refresh-4")
        check(launch().open(false).isEmpty())

        file.writeBytes(file.readBytes().apply { this[0] = (this[0] + 1).toByte() })
        calls.clear()
        check(runCatching { launch().open(true) }.isFailure)
        check(calls.isEmpty())
    }
}
