use super::*;

#[test]
fn seeded_rich_resolves_quoted_sources_once_in_document_order() {
    let photos = super::super::tests::catalogue();
    let html = r#"<b>Tea</b><picture><source srcset="other"><IMG alt="src='assets/a.png'" SRC='assets/b &amp; c.png' srcset="not-allowed"></picture><img src="assets/a.png">"#;
    let paths = "assets%2Fb%20%26%20c.png\n";
    let doc = Document::read(html, Some(paths), &photos).unwrap();
    let expected = glib::base64_encode(&photos.get("assets/b & c.png").unwrap());
    let first = String::from_utf8(doc.bytes()).unwrap();
    assert_eq!(first.as_bytes(), doc.bytes());
    assert_eq!(first.matches("data:image/png;base64,").count(), 1);
    assert!(first.contains(expected.as_str()));
    assert!(first.contains("alt="));
    assert!(!first.contains("srcset"));
    assert!(!first.contains("<source"));
    let cleared = Document::read(html, Some(""), &photos).unwrap();
    assert!(!String::from_utf8(cleared.bytes()).unwrap().contains("<img"));
    assert_eq!(
        Document::read(html, None, &photos).unwrap().bytes(),
        html.as_bytes()
    );
    assert!(Document::read("<p><img src='assets/gone.png'></p>", Some(paths), &photos).is_none());
}
