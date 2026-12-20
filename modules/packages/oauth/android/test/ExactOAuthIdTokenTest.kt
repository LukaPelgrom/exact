package exact.modules.exact_oauth

import android.net.Uri
import exact.runtime.CallContext
import exact.runtime.CallOrigin
import java.util.Base64
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val ISSUER = "https://idp.example"
private const val CLIENT = "client"
private const val YEAR_2100 = 4_102_444_800L

/**
 * An ID token is stored, and later sent as the logout hint, only when its claims pass the checks
 * of OpenID Connect Core 1.0 §3.1.3.7 and, for one a refresh returned, §12.2. A refused
 * response stores nothing.
 */
@RunWith(RobolectricTestRunner::class)
class ExactOAuthIdTokenTest {
    private val context = CallContext(1, 1, 1, 1, CallOrigin.USER_GESTURE, true, true)
    private val alice: Map<String, Any> =
        mapOf("iss" to ISSUER, "sub" to "alice", "aud" to listOf(CLIENT, "api"), "exp" to YEAR_2100)

    /** A provider that answers each exchange with a new refresh token and the ID token set. */
    private class Provider : OAuthTransport {
        var idToken: String? = null
        var refreshToken: String? = null
        private var exchanges = 0
        private var revoked: String? = null
        private var hint: String? = null

        private fun exchange(state: String? = null): ExchangeOutcome {
            exchanges += 1
            refreshToken = "rt-$exchanges"
            return ExchangeOutcome(TokenBundle("access-$exchanges", YEAR_2100), refreshToken, state, idToken)
        }

        override fun signIn(issuer: String, codeChallenge: String, codeVerifier: String, state: String) =
            exchange(state)

        override fun refresh(issuer: String, refreshToken: String) = exchange()

        override fun revoke(issuer: String, token: String) {
            revoked = token
        }

        override fun endSession(logoutUrl: String, postLogoutRedirectUri: String?, state: String) {
            hint = Uri.parse(logoutUrl).getQueryParameter("id_token_hint")
        }

        /** The refresh token and ID token [session] holds: what its sign-out revokes and hints. */
        fun stored(session: ExactOAuthSession): Pair<String?, String?> {
            revoked = null
            hint = null
            session.signOut(
                SignOutOptions(endSession = true, endSessionEndpoint = "$ISSUER/logout", grantedOrigins = setOf(ISSUER)),
            )
            return revoked to hint
        }
    }

    private fun jwt(claims: Map<String, Any>): String {
        val payload = JSONObject(claims).toString().toByteArray()
        return "hdr.${Base64.getUrlEncoder().withoutPadding().encodeToString(payload)}.sig"
    }

    /** The code a call was refused with, or `accepted`. */
    private suspend fun refusal(call: suspend () -> Any?): String =
        runCatching { call() }.fold({ "accepted" }, { it.message.orEmpty().substringBefore(':') })

    private suspend fun ExactOAuthSession.signIn() = signIn(context, ExactOauth_SignInArgs(ISSUER))

    private suspend fun ExactOAuthSession.refresh() = refresh(context, ExactOauth_RefreshArgs)

    @Test
    fun anIdTokenIsHeldToItsIssuerClientAndExpiryBeforeItIsStored() = runBlocking {
        val good = jwt(alice)
        val refused = listOf(
            Triple("from another issuer", jwt(alice + ("iss" to "https://other.example")), "IssuerMismatch"),
            Triple("for another client", jwt(alice + ("aud" to listOf("other", "api"))), "InvalidIdToken"),
            Triple("that expired", jwt(alice + ("exp" to 10)), "TokenExpired"),
            Triple("without an expiry", jwt(alice - "exp"), "InvalidIdToken"),
            Triple("with a fractional expiry", jwt(alice + ("exp" to YEAR_2100 + 0.5)), "InvalidIdToken"),
            Triple("that is no compact JWS", good.substringBeforeLast('.'), "InvalidIdToken"),
        )
        for ((what, token, code) in refused) {
            val provider = Provider()
            val session = ExactOAuthSession(provider, clientId = CLIENT)
            provider.idToken = token
            assertEquals("sign-in accepted an ID token $what", code, refusal { session.signIn() })
            assertEquals("a refused sign-in stored its tokens", null to null, provider.stored(session))

            provider.idToken = good
            session.signIn()
            val kept = provider.refreshToken
            provider.idToken = token
            assertEquals("a refresh accepted an ID token $what", code, refusal { session.refresh() })
            assertEquals("a refused refresh changed the session", kept to good, provider.stored(session))
        }

        val provider = Provider().apply { idToken = good }
        assertEquals(
            "a session without a client accepted an ID token",
            "InvalidIdToken",
            refusal { ExactOAuthSession(provider).signIn() },
        )

        // An expiry up to 60 s past is accepted, as the web adapter and the Rust client accept it.
        val expiring = jwt(alice + ("exp" to 1_000))
        ExactOAuthSession.validateIdTokenClaims(expiring, ISSUER, CLIENT, nowSecs = 1_060)
        assertEquals(
            "an ID token 61 s past its expiry was accepted",
            "TokenExpired",
            refusal { ExactOAuthSession.validateIdTokenClaims(expiring, ISSUER, CLIENT, nowSecs = 1_061) },
        )
    }

    @Test
    fun aRefreshedIdTokenIsHeldToItsLoginsSubjectAndAudiences() = runBlocking {
        val provider = Provider()
        val session = ExactOAuthSession(provider, clientId = CLIENT)
        provider.idToken = jwt(alice)
        session.signIn()

        // The same subject is accepted with a wider audience, with the original one and with no
        // ID token, which keeps the last one accepted.
        provider.idToken = jwt(alice + ("aud" to listOf("reports", "api", CLIENT)))
        assertEquals("access-2", session.refresh().accessToken)
        val renewed = jwt(alice + ("exp" to YEAR_2100 + 60))
        provider.idToken = renewed
        session.refresh()
        provider.idToken = null
        assertEquals("access-4", session.refresh().accessToken)
        val kept = provider.refreshToken

        val refused = listOf(
            "for another subject" to alice + ("sub" to "mallory"),
            "without a subject" to alice - "sub",
            "without an original audience" to alice + ("aud" to CLIENT),
            "with another audience in place of an original one" to alice + ("aud" to listOf(CLIENT, "reports")),
        )
        for ((what, claims) in refused) {
            provider.idToken = jwt(claims)
            assertEquals("a refresh accepted an ID token $what", "InvalidIdToken", refusal { session.refresh() })
        }
        assertEquals("a refused refresh changed the session", kept to renewed, provider.stored(session))
    }

    @Test
    fun aLoginWithoutAnIdTokenIsHeldToTheFirstOneARefreshReturns() = runBlocking {
        val provider = Provider()
        val session = ExactOAuthSession(provider, clientId = CLIENT)
        session.signIn()
        provider.idToken = jwt(alice)
        session.refresh()
        val mallory = jwt(alice + ("sub" to "mallory"))
        provider.idToken = mallory
        assertEquals(
            "a login without a sign-in ID token was not held to the first one refreshed",
            "InvalidIdToken",
            refusal { session.refresh() },
        )

        // A new sign-in starts over: another subject signs in and refreshes.
        session.signIn()
        session.refresh()
        assertEquals(provider.refreshToken to mallory, provider.stored(session))
    }
}
