use super::redact_text;

#[test]
fn masks_short_header_credentials() {
    let report = redact_text(
        "X-API-Key: demo\nAuthorization: Bearer  test\nProxy-Authorization: Basic   YTpi ok",
    );
    assert_eq!(report.redacted, "X-API-Key: [redacted]\nAuthorization: Bearer  [redacted]\nProxy-Authorization: Basic   [redacted] ok");
    assert_eq!(report.secret_matches, 3);
    assert_eq!(redact_text(&report.redacted).secret_matches, 0);
    assert_eq!(
        redact_text("--api-key=demo").redacted,
        "--api-key=[redacted]"
    );
}

#[test]
fn masks_a_token_that_ends_a_sentence() {
    let key = concat!("AKIA", "IOSFODNN7EXAMPLE");
    let jwt = concat!("eyJ", "hbGciOiJI.eyJzdWIiOiIx.dozjgNryP4J3");
    for (token, dots) in [(key, "."), (jwt, "."), (key, "...")] {
        let report = redact_text(&format!("Upload failed with {token}{dots} Retried..."));
        assert_eq!(
            report.redacted,
            format!("Upload failed with [redacted]{dots} Retried...")
        );
        assert_eq!(report.secret_matches, 1);
    }
}

#[test]
fn malformed_pem_lines_do_not_hide_later_blocks_or_swallow_the_log() {
    let report = redact_text(
        "-----BEGIN broken\n-----BEGIN PRIVATE KEY-----\ndemo\n-----END broken\n-----END EC PRIVATE KEY-----\ndone",
    );
    assert_eq!(report.redacted, "-----BEGIN broken\n[redacted]\ndone");
    assert_eq!(report.secret_matches, 1);
}

#[test]
fn a_dash_before_a_flag_keeps_the_flag_visible() {
    let report = redact_text("---token demo");
    assert_eq!(report.redacted, "---token [redacted]");
    assert_eq!(report.secret_matches, 1);
}

#[test]
fn a_mask_does_not_open_a_quoted_value() {
    let report = redact_text("token=[redacted]\" next");
    assert_eq!(report.redacted, "token=[redacted]\" next");
    assert_eq!(report.secret_matches, 0);
}
