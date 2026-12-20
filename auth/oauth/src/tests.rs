use super::*;
use exact_secrets::OAuthMemoryStore;

fn settings() -> AuthConfig {
    AuthConfig {
        issuer: "https://issuer.test".into(),
        authorization_endpoint: "https://issuer.test/authorize".into(),
        token_endpoint: "https://issuer.test/token".into(),
        client_id: "fixture".into(),
        scopes: Vec::new(),
        callback_uri: "fixture://login/callback".into(),
        access_secret: "auth.access".into(),
    }
}

struct Reply;

impl TokenTransport for Reply {
    fn exchange(&self, _: &Url, _: &str) -> Result<crate::TokenResponse, AuthError> {
        crate::TokenResponse::from_json(
            br#"{"access_token":"fixture-access","token_type":"Bearer","subject":"alice","issuer":"https://issuer.test"}"#,
        )
    }
}

fn expect_state_refusal(result: Result<AuthOutcome, AuthError>) -> Result<(), &'static str> {
    match result {
        Err(AuthError::StateMismatch) => Ok(()),
        Ok(_) => Err("wrong-state callback was accepted"),
        Err(_) => Err("wrong-state callback failed for another reason"),
    }
}

#[test]
fn seeded_skips_state_check() {
    let backend = OAuthMemoryStore::new();
    let config = settings();
    let mut checked = AuthSessionController::new(config.clone(), &backend, Reply).unwrap();
    let mut seeded = AuthSessionController::new(config, &backend, Reply).unwrap();
    let check = checked.begin_sign_in().unwrap();
    let seed = seeded.begin_sign_in().unwrap();
    let callback = "fixture://login/callback?state=incorrect-state&code=fixture-code";
    expect_state_refusal(checked.complete_callback(check.nonce_generation, callback)).unwrap();
    let result = seeded.complete_callback_with(seed.nonce_generation, callback, |_, _| true);
    assert_eq!(
        expect_state_refusal(result),
        Err("wrong-state callback was accepted")
    );
    assert_eq!(seeded.snapshot().subject, "alice");
}

/// The link takes every callback `app.json` admits, on its scheme, and refuses each callback
/// the manifest refuses for a name in its query. The corpus is the one the manifest's own
/// checks answer to, so the two cannot part unseen.
#[test]
fn the_link_and_the_manifest_agree_on_the_callback_corpus() {
    let cases: Vec<(String, bool, serde_json::Value)> = serde_json::from_str(include_str!(
        "../../../contract/tests/fixtures/account/pkce-cases.json"
    ))
    .unwrap();
    let (mut hosts, mut queries) = (0, 0);
    for (field, valid, callback) in &cases {
        if !(field == "callback" && *valid || field == "callback-query") {
            continue;
        }
        let callback = callback.as_str().unwrap();
        let config = AuthConfig {
            callback_uri: callback.into(),
            ..settings()
        };
        if !valid {
            assert!(
                matches!(config.validate(), Err(AuthError::InvalidConfig(_))),
                "{callback}"
            );
            queries += 1;
            continue;
        }
        assert_eq!(config.validate(), Ok(()), "{callback}");
        let scheme = callback.split_once(':').unwrap().0.to_ascii_lowercase();
        assert_eq!(crate::callback_scheme(callback), Ok(scheme), "{callback}");
        hosts += usize::from(callback.contains("://"));
    }
    assert!(hosts > 0, "the corpus admits no callback with a host");
    assert!(queries > 0, "the corpus refuses no callback for its query");
}

/// A callback with a host returns only to its own scheme, host, port and path, compared as
/// the URL parser reads them. Another spelling the parser reads as the same URL returns too.
#[test]
fn a_callback_with_a_host_returns_only_to_its_own_scheme_host_port_and_path() {
    let code = |callback: &str, returned: &str| {
        let expected = parse_callback(callback).unwrap();
        callback_code(
            &format!("{returned}?state=s&code=c"),
            &expected,
            "s",
            "https://issuer.test",
            |state, received| state == received,
        )
    };
    for (callback, returned) in [
        ("com.example.app://oauth", "com.example.app://oauth"),
        ("com.example.app://oauth", "COM.Example.App://oauth"),
        ("com.example.app://oauth", "com.example.app://oauth:"),
        (
            "com.example.app://auth/callback",
            "com.example.app://auth/callback",
        ),
        (
            "com.example.app://auth/callback",
            "com.example.app://auth/./other/../callback",
        ),
    ] {
        assert_eq!(code(callback, returned), Ok("c".into()), "{returned}");
    }
    for (callback, returned) in [
        ("com.example.app://oauth", "com.example.app://other"),
        ("com.example.app://oauth", "com.example.app://OAuth"),
        ("com.example.app://oauth", "com.example.app://oauth/"),
        (
            "com.example.app://oauth",
            "com.example.app://oauth/callback",
        ),
        ("com.example.app://oauth", "com.example.app://oauth:8080"),
        ("com.example.app://oauth", "com.example.app://user@oauth"),
        ("com.example.app://oauth", "com.example.app:/oauth"),
        ("com.example.app://oauth", "com.example.app:///oauth"),
        ("com.example.app://oauth", "com.example.other://oauth"),
        ("com.example.app://auth/callback", "com.example.app://auth"),
        (
            "com.example.app://auth/callback",
            "com.example.app://auth/other",
        ),
        (
            "com.example.app://auth/callback",
            "com.example.app://auth/Callback",
        ),
        (
            "com.example.app://auth/callback",
            "com.example.app://callback/auth",
        ),
        (
            "com.example.app://auth/callback",
            "com.example.app:/auth/callback",
        ),
    ] {
        assert_eq!(
            code(callback, returned),
            Err(AuthError::InvalidCallback),
            "{returned}"
        );
    }
}

#[path = "tests/expiry.rs"]
mod expiry;

#[path = "tests/refresh.rs"]
mod refresh;

#[test]
fn rfc_9207_rejects_a_different_or_duplicate_issuer_before_exchange() {
    struct NoExchange;
    impl TokenTransport for NoExchange {
        fn exchange(&self, _: &Url, _: &str) -> Result<TokenResponse, AuthError> {
            panic!("unexpected exchange")
        }
    }
    for (issuer, expected) in [
        ("https%3A%2F%2Fother.test", AuthError::IssuerMismatch),
        ("https%3A%2F%2Fissuer.test%2F", AuthError::IssuerMismatch),
        (
            "https%3A%2F%2Fissuer.test&iss=https%3A%2F%2Fissuer.test",
            AuthError::InvalidCallback,
        ),
    ] {
        let backend = OAuthMemoryStore::new();
        let mut session = AuthSessionController::new(settings(), &backend, NoExchange).unwrap();
        let step = session.begin_sign_in().unwrap();
        assert!(step.authorize_url.contains("code_challenge_method=S256"));
        let callback = format!(
            "fixture://login/callback?state={}&code=fixture-code&iss={issuer}",
            step.state
        );
        assert_eq!(
            session
                .complete_callback(step.nonce_generation, &callback)
                .unwrap_err(),
            expected
        );
    }
}

#[test]
fn resource_follows_the_code_and_refresh_but_prompt_stays_in_the_browser() {
    struct Provider;
    impl TokenTransport for Provider {
        fn exchange(&self, _: &Url, form: &str) -> Result<TokenResponse, AuthError> {
            assert!(!form.contains("prompt"));
            assert_eq!(
                form.matches("resource=https%3A%2F%2Fapi.example%2Fnotes")
                    .count(),
                1
            );
            TokenResponse::from_json(br#"{"access_token":"fixture-access","refresh_token":"fixture-refresh","token_type":"Bearer","subject":"alice","issuer":"https://issuer.test"}"#)
        }
    }
    let mut config = settings();
    config
        .authorization_endpoint
        .push_str("?resource=https%3A%2F%2Fapi.example%2Fnotes&prompt=login");
    let backend = OAuthMemoryStore::new();
    let mut session = AuthSessionController::new(config, &backend, Provider).unwrap();
    let step = session.begin_sign_in().unwrap();
    assert!(step.authorize_url.contains("prompt=login"));
    let callback = format!(
        "fixture://login/callback?state={}&code=fixture-code&iss=https%3A%2F%2Fissuer.test",
        step.state
    );
    session
        .complete_callback(step.nonce_generation, &callback)
        .unwrap();
    assert_eq!(session.refresh_access().unwrap(), Refreshed::Committed);
}

fn slot_keys(s: &str, slot: u8) -> [String; 2] {
    let (mut a, mut r) = ([0u8; 32], [0u8; 32]);
    [
        slot_key(&mut a, false, s, slot).into(),
        slot_key(&mut r, true, s, slot).into(),
    ]
}

fn access_tag(metadata: &str, access: &str) -> String {
    tagged_access(metadata, access)[..64].to_owned()
}

#[test]
fn user_info_binds_a_standard_bearer_to_the_configured_provider() {
    let token = br#"{"access_token":"fixture-access","token_type":"Bearer","id_token":"ignored"}"#;
    assert!(TokenResponse::from_json(token).is_err());
    let user_info = |body: &[u8], identity: &[u8]| {
        TokenResponse::with_user_info(body, "https://issuer.test", |bearer| {
            assert_eq!(bearer, "fixture-access");
            Ok(identity.to_vec())
        })
    };
    let reply = user_info(token, br#"{"sub":"alice"}"#).unwrap();
    assert_eq!(reply.0.subject, "alice");
    assert_eq!(reply.0.issuer, "https://issuer.test");
    for profile in [
        r#"{"sub":"alice","iss":"https://other.test"}"#,
        r#"{"sub":"alice","sub":"bob"}"#,
        r#"{"sub":"fixture-access"}"#,
        r#"{"sub":""}"#,
        r#"{"email":"a@example.org"}"#,
    ] {
        assert!(user_info(token, profile.as_bytes()).is_err());
    }
    let conflict = br#"{"access_token":"fixture-access","token_type":"Bearer","subject":"bob"}"#;
    assert!(user_info(conflict, br#"{"sub":"alice"}"#).is_err());
    let bad = br#"{"access_token":"fixture-access\n","token_type":"Bearer"}"#;
    assert!(TokenResponse::with_user_info(bad, "https://issuer.test", |_| unreachable!()).is_err());
}
