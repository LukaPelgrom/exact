use super::*;

fn config() -> AuthConfig {
    AuthConfig {
        issuer: "https://id.example".into(),
        authorization_endpoint: "https://id.example/authorize".into(),
        token_endpoint: "https://id.example/token".into(),
        client_id: "notebook-ios".into(),
        scopes: vec!["openid".into(), "profile".into()],
        callback_uri: "com.exact.notebook:/oauth".into(),
        access_secret: "auth.access_token".into(),
    }
}

#[test]
fn a_record_reads_back_its_configuration_and_grants() {
    let record = write_record(&config(), &["notes.key".into()]);
    let (read, grants) = read_record(&record).unwrap();
    assert_eq!(format!("{read:?}"), format!("{:?}", config()));
    assert_eq!(grants, ["notes.key", "auth.access_token"]);
}

#[test]
fn a_record_missing_a_field_or_with_a_bad_endpoint_is_refused() {
    let record = write_record(&config(), &[]);
    let short: Vec<_> = record.lines().take(4).collect();
    let refused = read_record(&short.join("\n")).unwrap_err();
    assert!(refused.contains("`callback`"), "{refused}");
    let bad = record.replace("https://id.example/token", "ftp://id.example/token");
    assert!(read_record(&bad).is_err());
}

#[test]
fn record_refuses_newline_and_control_character_injection() {
    let mut injected = config();
    injected.client_id = "legit\ncom.hijack.example:/cb\nevil.secret\nopenid\nevil.grant".into();
    assert!(injected.validate().is_err());

    // Even if crafted directly into the record text, extra/injected lines fail validation.
    let crafted = write_record(&injected, &[]);
    assert!(read_record(&crafted).is_err());

    // CR and NUL bytes in records must also be refused fail-closed.
    let with_cr = write_record(&config(), &[]).replace('\n', "\r\n");
    assert!(read_record(&with_cr).is_err());
    let with_nul = format!("{}\0", write_record(&config(), &[]));
    assert!(read_record(&with_nul).is_err());

    // Malformed grant lines must be refused fail-closed.
    let bad_grant = write_record(&config(), &["../invalid grant".into()]);
    assert!(read_record(&bad_grant).is_err());
}

#[test]
fn provider_endpoint_is_separate_from_grants_and_validated_at_launch() {
    let record = write_record(&config(), &[]);
    let read = |url: &str| read_provider(&format!("{record}\nuserinfo {url}\nnotes.key"));
    let (_, grants, url) = read("https://id.example/me").unwrap();
    assert_eq!(url.unwrap().as_str(), "https://id.example/me");
    assert_eq!(grants, ["notes.key", "auth.access_token"]);
    for bad in [
        "http://id.example",
        "https://alice@id.example",
        "https://id.example/#fragment",
        "https://id.example/\nuserinfo https://other.example/",
    ] {
        assert!(read(bad).is_err());
    }
}
