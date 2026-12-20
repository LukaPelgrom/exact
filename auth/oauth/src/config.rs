use crate::AuthError;
use std::collections::BTreeSet;
use url::Url;

const ACCESS_NAME_HELP: &str =
    "Use an access secret name matching [a-z0-9._-]{1,64} without a leading period.";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthConfig {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub callback_uri: String,
    pub access_secret: String,
}

pub(crate) struct Endpoints {
    pub(crate) authorization: Url,
    pub(crate) token: Url,
    pub(crate) callback: Url,
}

impl Endpoints {
    pub(crate) fn resource(&self) -> Option<(&'static str, String)> {
        self.authorization
            .query_pairs()
            .find(|(name, _)| name == "resource")
            .map(|(_, value)| ("resource", value.into_owned()))
    }
}

fn ensure(ok: bool, help: &'static str) -> Result<(), AuthError> {
    ok.then_some(()).ok_or(AuthError::InvalidConfig(help))
}

fn checked_url(
    url: Option<Url>,
    help: &'static str,
    reserved: impl Fn(&str) -> bool,
) -> Result<Url, AuthError> {
    url.filter(|u| {
        u.query().is_none() || {
            let mut keys = BTreeSet::new();
            u.query_pairs()
                .all(|(n, _)| !reserved(&n) && keys.insert(n))
        }
    })
    .ok_or(AuthError::InvalidConfig(help))
}

impl AuthConfig {
    pub fn validate(&self) -> Result<(), AuthError> {
        self.endpoints().map(|_| ())
    }

    pub(crate) fn endpoints(&self) -> Result<Endpoints, AuthError> {
        ensure(
            parse_endpoint(&self.issuer).is_some(),
            "Use an HTTPS or loopback HTTP URL without credentials or fragments.",
        )?;
        let authorization = checked_url(
            parse_endpoint(&self.authorization_endpoint),
            "Use a valid authorization URL and omit OAuth parameters from its query.",
            |k| {
                matches!(k, "response_type" | "client_id" | "redirect_uri" | "scope")
                    || matches!(k, "state" | "code_challenge" | "code_challenge_method")
            },
        )?;
        let token = checked_url(
            parse_endpoint(&self.token_endpoint),
            "Use a valid token URL and omit OAuth parameters from its query.",
            |k| {
                matches!(k, "grant_type" | "code" | "client_id" | "redirect_uri")
                    || matches!(k, "code_verifier" | "refresh_token" | "resource")
            },
        )?;
        let callback = callback_url(&self.callback_uri)?;
        let bad_scope = self
            .scopes
            .iter()
            .any(|s| s.is_empty() || s.chars().any(|c| c.is_whitespace() || c.is_control()));
        ensure(
            !self.client_id.trim().is_empty() && !self.client_id.chars().any(char::is_control),
            "Configure a valid OAuth client ID without control characters.",
        )?;
        ensure(
            !bad_scope,
            "Configure OAuth scopes without whitespace or control characters.",
        )?;
        ensure(
            exact_secrets::check_app_name(&self.access_secret).is_ok(),
            ACCESS_NAME_HELP,
        )?;
        Ok(Endpoints {
            authorization,
            token,
            callback,
        })
    }
}

/// The scheme a system sign-in sheet waits on for `callback_uri`, by the rule
/// [`AuthConfig::validate`] applies to the callback.
pub fn callback_scheme(callback_uri: &str) -> Result<String, AuthError> {
    callback_url(callback_uri).map(|url| url.scheme().to_owned())
}

fn callback_url(raw: &str) -> Result<Url, AuthError> {
    checked_url(
        parse_callback(raw),
        "Use a custom callback scheme and omit OAuth parameters from its query.",
        |k| {
            matches!(k, "code" | "state" | "iss" | "error")
                || matches!(k, "error_description" | "error_uri")
        },
    )
}

pub fn parse_endpoint(raw: &str) -> Option<Url> {
    let (_, address) = raw.split_once(':')?;
    let authority = address.strip_prefix("//")?.split(['/', '?', '#']).next()?;
    let url = parse_url(raw)?;
    if authority.is_empty() || url.host().is_none() || url.port() == Some(0) {
        return None;
    }
    let raw_host = authority.split(':').next()?;
    match url.scheme() {
        "https" => Some(url),
        "http" if raw_host == "127.0.0.1" || raw_host.eq_ignore_ascii_case("localhost") => {
            Some(url)
        }
        _ => None,
    }
}

pub(crate) fn parse_callback(raw: &str) -> Option<Url> {
    let url = parse_url(raw)?;
    let s = url.scheme();
    let forbidden = matches!(s, "http" | "https" | "ws" | "wss" | "javascript" | "data")
        || matches!(
            s,
            "file" | "ftp" | "about" | "blob" | "mailto" | "tel" | "sms"
        );
    (!url.cannot_be_a_base() && !forbidden && (url.host().is_some() || !url.path().is_empty()))
        .then_some(url)
}

fn parse_url(raw: &str) -> Option<Url> {
    if raw.trim() != raw || raw.contains('\\') || raw.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let (_, after_scheme) = raw.split_once(':')?;
    let authority = after_scheme
        .strip_prefix("//")
        .and_then(|part| part.split(['/', '?', '#']).next());
    (url.fragment().is_none() && authority.is_none_or(|part| !part.contains('@'))).then_some(url)
}
