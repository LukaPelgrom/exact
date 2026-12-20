use super::*;

type Headers = Vec<(String, String)>;

/// Whether every pair, a value with a newline included, crosses as itself.
fn crosses(
    encode: fn(&[(String, String)]) -> Vec<u8>,
    decode: fn(&[u8]) -> Option<Headers>,
) -> bool {
    let headers = vec![
        ("X-Note".to_owned(), "one\nInjected: two".to_owned()),
        ("Authorization".to_owned(), "Bearer t".to_owned()),
        ("Empty".to_owned(), String::new()),
    ];
    decode(&encode(&headers)) == Some(headers)
}

#[test]
fn a_header_value_with_a_newline_stays_one_header() {
    assert!(crosses(encode_headers, decode_headers));
    let encoded = encode_headers(&[("A".into(), "b".into())]);
    assert_eq!(decode_headers(&encoded[..encoded.len() - 1]), None);
    assert_eq!(decode_headers(&[]), Some(Vec::new()));
}

#[test]
fn seeded_newline_separated_headers_are_refused() {
    // The seed: `name: value` lines, split on newlines at the host.
    fn lines(headers: &[(String, String)]) -> Vec<u8> {
        let lines: String = headers.iter().map(|(n, v)| format!("{n}: {v}\n")).collect();
        lines.into_bytes()
    }
    fn split(bytes: &[u8]) -> Option<Headers> {
        let text = std::str::from_utf8(bytes).ok()?;
        let pair = |line: &str| {
            let (name, value) = line.split_once(':')?;
            Some((name.to_owned(), value.trim_start().to_owned()))
        };
        text.lines().map(pair).collect()
    }
    assert!(!crosses(lines, split), "the check passed split headers");
}

#[test]
fn user_info_uses_a_new_cancellable_request_and_never_revokes_on_a_profile_error() {
    struct Provider(u16);
    impl Carrier for Provider {
        fn authorize(&self, _: &str, _: &str, _: SheetDone) {
            unreachable!()
        }
        fn cancel(&self, _: u64) {
            unreachable!()
        }
        fn send(&self, request: Request, done: SendDone) {
            let (status, body) = match request.method.as_str() {
                "POST" => {
                    assert_eq!(request.id, 7);
                    (
                        200,
                        r#"{"token_type":"Bearer","access_token":"provider-token"}"#,
                    )
                }
                "GET" => {
                    assert_eq!(request.id, 8);
                    assert_eq!(request.url, "https://id.example/profile");
                    assert!(request.body.is_empty());
                    assert!(request
                        .headers
                        .contains(&("Authorization".into(), "Bearer provider-token".into())));
                    (
                        self.0,
                        if self.0 == 200 {
                            r#"{"sub":"alice"}"#
                        } else {
                            r#"{"error":"invalid_grant"}"#
                        },
                    )
                }
                _ => unreachable!(),
            };
            done(Answer::Response {
                status,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            });
        }
    }
    for status in [200, 302, 401] {
        let gate = Arc::new(ExchangeGate::default());
        let profile = (
            "https://id.example".to_owned(),
            Url::parse("https://id.example/profile").unwrap(),
        );
        let transport =
            HostTransport::gated(Arc::new(Provider(status)), 7, gate.clone(), Some(profile));
        let result =
            transport.exchange(&Url::parse("https://id.example/token").unwrap(), "code=one");
        assert_eq!(result.is_ok(), status == 200);
        assert!(!matches!(result, Err(AuthError::InvalidGrant)));
        assert_eq!(gate.cancel(), Some(8));
    }
}
