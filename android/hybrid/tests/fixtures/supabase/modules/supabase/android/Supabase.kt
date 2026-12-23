package exact.local.supabase

import java.io.IOException
import java.net.URL
import javax.net.ssl.HttpsURLConnection
import org.json.JSONArray
import org.json.JSONObject

internal class Supabase(project: String, private val key: String) : Service {
    private val origin = "https://$project.supabase.co"

    init {
        require(project.matches(Regex("[a-z0-9]+")) && key.startsWith("sb_publishable_"))
    }

    override fun authenticate(refresh: String?, started: Long): Tokens {
        val response = if (refresh == null) {
            post("/auth/v1/signup", """{"data":{}}""")
        } else {
            post("/auth/v1/token?grant_type=refresh_token", JSONObject().put("refresh_token", refresh).toString())
        }
        val reply = JSONObject(response)
        val user = reply.getJSONObject("user")
        check(user.get("is_anonymous") == true)
        val expires = if (reply.isNull("expires_at")) {
            val lifetime = reply.getLong("expires_in")
            require(lifetime > 0)
            Math.addExact(started, lifetime)
        } else {
            reply.getLong("expires_at")
        }
        return Tokens(
            user.get("id") as String,
            reply.get("access_token") as String,
            reply.get("refresh_token") as String,
            expires,
        )
    }

    override fun insert(access: String, bodies: List<String>) {
        val rows = JSONArray()
        for (body in bodies) rows.put(JSONObject().put("body", body))
        post("/rest/v1/notes", rows.toString(), access)
    }

    override fun revoke(access: String) {
        post("/auth/v1/logout?scope=local", "{}", access)
    }

    private fun post(path: String, body: String, access: String? = null): String {
        val connection = URL(origin + path).openConnection() as HttpsURLConnection
        try {
            connection.instanceFollowRedirects = false
            connection.connectTimeout = 10000
            connection.readTimeout = 10000
            connection.useCaches = false
            connection.requestMethod = "POST"
            connection.doOutput = true
            connection.setRequestProperty("Content-Type", "application/json")
            connection.setRequestProperty("apikey", key)
            if (access != null) connection.setRequestProperty("Authorization", "Bearer $access")
            val bytes = body.encodeToByteArray()
            connection.setFixedLengthStreamingMode(bytes.size)
            connection.outputStream.use { it.write(bytes) }
            val status = connection.responseCode
            if (status !in 200..299) throw IOException("Supabase returned HTTP $status")
            return connection.inputStream.use { input ->
                val bytes = ByteArray(64 * 1024)
                var size = 0
                while (size < bytes.size) {
                    val count = input.read(bytes, size, bytes.size - size)
                    if (count < 0) break
                    size += count
                }
                if (access != null) return ""
                check(size < bytes.size)
                bytes.decodeToString(0, size, throwOnInvalidSequence = true)
            }
        } finally {
            connection.disconnect()
        }
    }
}
