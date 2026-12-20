package exact.modules.exact_oauth

import exact.runtime.CallContext
import exact.runtime.CallOrigin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExactOAuthSignOutTest {
    private val context = CallContext(1, 1, 1, 1, CallOrigin.APP, false, true)
    private val args = ExactOauth_SignInArgs("https://issuer.example")

    private class Provider(
        private val refreshToken: String?,
        private val accessToken: String = "access",
    ) : OAuthTransport {
        val revoked = mutableListOf<String>()

        override fun signIn(issuer: String, codeChallenge: String, codeVerifier: String, state: String) =
            ExchangeOutcome(TokenBundle(accessToken, 1), refreshToken, state)

        override fun refresh(issuer: String, refreshToken: String) =
            ExchangeOutcome(TokenBundle("next", 2), "")

        override fun revoke(issuer: String, token: String) {
            revoked.add(token)
        }
    }

    @Test
    fun signOutWithNoTokenSendsNothing() = runBlocking {
        val provider = Provider(null, accessToken = "")
        val session = ExactOAuthSession(provider)
        session.signIn(context, args)
        val result = session.signOut(SignOutOptions())
        assertTrue("a sign-out with no token sent a revocation", provider.revoked.isEmpty())
        assertFalse(result.revoked)
    }

    @Test
    fun anEmptyReplacementKeepsTheRefreshTokenForRevocation() = runBlocking {
        val provider = Provider("refresh")
        val session = ExactOAuthSession(provider)
        session.signIn(context, args)
        session.refresh(context, ExactOauth_RefreshArgs)
        val result = session.signOut(SignOutOptions())
        assertEquals("an empty replacement refresh token displaced the stored one", listOf("refresh"), provider.revoked)
        assertTrue(result.revoked)
    }

    @Test
    fun signOutRevokesTheRefreshOrAccessTokenOnce() = runBlocking {
        for ((refresh, expected) in listOf(null to "access", "" to "access", "refresh" to "refresh")) {
            val provider = Provider(refresh)
            val session = ExactOAuthSession(provider)
            session.signIn(context, args)
            val first = session.signOut(SignOutOptions())
            val second = session.signOut(SignOutOptions())
            assertEquals("two sign-outs must revoke exactly one token", listOf(expected), provider.revoked)
            assertTrue(first.revoked)
            assertFalse(second.revoked)
        }
    }
}
