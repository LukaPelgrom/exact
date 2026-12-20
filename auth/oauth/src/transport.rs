use crate::{config::parse_endpoint, AuthError};
use serde::Deserialize;
use std::{borrow::Cow, time::Duration};
use ureq::tls::{RootCerts, TlsConfig};
use url::Url;

const BODY_LIMIT: u64 = 32 * 1024;

/// Opaque token endpoint reply. Account projections and diagnostics never carry it.
pub struct TokenResponse(pub(crate) TokenFields, pub(crate) Option<Duration>);

#[derive(Deserialize)]
pub(crate) struct TokenFields {
    pub(crate) access_token: String,
    pub(crate) refresh_token: Option<String>,
    #[serde(default, alias = "sub")]
    pub(crate) subject: String,
    #[serde(default, alias = "iss")]
    pub(crate) issuer: String,
    pub(crate) expires_in: Option<u64>,
    token_type: String,
}

impl TokenResponse {
    pub fn from_json(body: &[u8]) -> Result<Self, AuthError> {
        Self::checked(Self::bearer(body)?)
    }

    /// Read identity only from a configured provider. The host must refuse redirects.
    pub fn with_user_info(
        body: &[u8],
        issuer: &str,
        fetch: impl FnOnce(&str) -> Result<Vec<u8>, AuthError>,
    ) -> Result<Self, AuthError> {
        #[derive(Deserialize)]
        struct Profile {
            sub: String,
            iss: Option<String>,
        }
        let mut reply = Self::bearer(body)?;
        if !reply.issuer.is_empty() && reply.issuer != issuer {
            return Err(AuthError::IssuerMismatch);
        }
        let profile: Profile = bounded(&fetch(&reply.access_token)?)?;
        if profile.iss.as_deref().is_some_and(|iss| iss != issuer)
            || !reply.subject.is_empty() && reply.subject != profile.sub
        {
            return Err(AuthError::InvalidTokenResponse);
        }
        reply.subject = profile.sub;
        reply.issuer = issuer.to_owned();
        Self::checked(reply)
    }

    fn bearer(body: &[u8]) -> Result<TokenFields, AuthError> {
        let reply: TokenFields = bounded(body)?;
        let bearer = reply.access_token.trim_end_matches('=');
        let ok = reply.token_type.eq_ignore_ascii_case("Bearer")
            && !bearer.is_empty()
            && bearer
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._~+/".contains(&c))
            && !reply.refresh_token.as_ref().is_some_and(String::is_empty);
        ok.then_some(reply).ok_or(AuthError::InvalidTokenResponse)
    }

    fn checked(reply: TokenFields) -> Result<Self, AuthError> {
        let ok = !reply.subject.is_empty()
            && !reply.issuer.is_empty()
            && !contains_credential(
                &reply.issuer,
                &reply.subject,
                &reply.access_token,
                reply.refresh_token.as_deref(),
            );
        ok.then_some(Self(reply, None))
            .ok_or(AuthError::InvalidTokenResponse)
    }

    /// The access token's lifetime in seconds, as the provider gave it.
    pub fn expires_in(&self) -> Option<u64> {
        self.0.expires_in
    }

    /// This reply, whose answer arrived at `at` (since the Unix epoch) on the host's thread:
    /// the token's lifetime counts from then, not from when the controller reads it.
    pub fn received_at(self, at: Option<Duration>) -> Self {
        Self(self.0, self.1.or(at))
    }

    /// The error of a token request answered `status`, with `body`: the provider's refusal
    /// of the grant itself, which no retry mends, only when a 400 or 401 names
    /// `invalid_grant` as the one `error` of an OAuth error object. Any other status or body
    /// (an array, a string, text, an object naming `error` twice) is the endpoint's, whatever
    /// it says.
    pub fn refusal(status: u16, body: &[u8]) -> AuthError {
        if matches!(status, 400 | 401)
            && bounded::<Refusal>(body).is_ok_and(|r| r.error == "invalid_grant")
        {
            AuthError::InvalidGrant
        } else {
            AuthError::TokenHttp(status)
        }
    }
}

/// Deserializes a JSON string borrowing directly from the input when unescaped.
#[derive(Deserialize)]
#[serde(transparent)]
pub(crate) struct BorrowStr<'a>(#[serde(borrow)] pub Cow<'a, str>);

impl AsRef<str> for BorrowStr<'_> {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

fn bounded<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, AuthError> {
    if body.len() > BODY_LIMIT as usize {
        return Err(AuthError::InvalidTokenResponse);
    }
    serde_json::from_slice(body).map_err(|_| AuthError::InvalidTokenResponse)
}

// Flattening requires an object and decodes every field. Only a well-formed
// refusal with exactly one error may sign an account out.
#[derive(Deserialize)]
struct Refusal {
    error: String,
    #[serde(flatten)]
    _fields: std::collections::BTreeMap<String, serde_json::Value>,
}

pub(crate) fn contains_credential(iss: &str, sub: &str, acc: &str, refr: Option<&str>) -> bool {
    let has = |id: &str| id.contains(acc) || refr.is_some_and(|t| id.contains(t));
    has(sub) || has(iss) || has(std::str::from_utf8(&crate::account_key_hex(iss, sub)).unwrap())
}

/// A trusted transport posts a form containing the one-use code and its verifier.
pub trait TokenTransport {
    fn exchange(&self, endpoint: &Url, form: &str) -> Result<TokenResponse, AuthError>;
}

/// Plain HTTP over a direct TCP stream to the development fixture.
#[derive(Clone, Copy, Default)]
pub struct LoopbackHttpTransport;

impl TokenTransport for LoopbackHttpTransport {
    fn exchange(&self, endpoint: &Url, form: &str) -> Result<TokenResponse, AuthError> {
        let mut endpoint = parse_endpoint(endpoint.as_str())
            .filter(|url| url.scheme() == "http")
            .ok_or(AuthError::InvalidConfig(
                "Use a loopback HTTP token URL for the fixture.",
            ))?;
        let host = endpoint.authority().to_owned();
        endpoint
            .set_host(Some("127.0.0.1"))
            .map_err(|_| AuthError::TokenTransport)?;
        post(&endpoint, form, Some(&host))
    }
}

/// HTTPS with platform trust verification and direct connections.
#[derive(Clone, Copy, Default)]
pub struct HttpsTokenTransport;

impl TokenTransport for HttpsTokenTransport {
    fn exchange(&self, endpoint: &Url, form: &str) -> Result<TokenResponse, AuthError> {
        let endpoint = parse_endpoint(endpoint.as_str())
            .filter(|url| url.scheme() == "https")
            .ok_or(AuthError::InvalidConfig("Use an HTTPS token URL."))?;
        post(&endpoint, form, None)
    }
}

fn post(endpoint: &Url, form: &str, host: Option<&str>) -> Result<TokenResponse, AuthError> {
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .max_response_header_size(16 * 1024)
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent();
    let mut request = agent
        .post(endpoint.as_str())
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json");
    if let Some(host) = host {
        request = request.header("Host", host);
    }
    let mut response = request
        .send(form.as_bytes())
        .map_err(|_| AuthError::TokenTransport)?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(BODY_LIMIT)
        .read_to_vec();
    match (response.status().is_success(), body) {
        (true, Ok(body)) => TokenResponse::from_json(&body),
        (true, Err(_)) => Err(AuthError::InvalidTokenResponse),
        (false, body) => Err(TokenResponse::refusal(status, &body.unwrap_or_default())),
    }
}
