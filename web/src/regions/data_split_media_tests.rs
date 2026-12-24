//! The media events that a split document holds until its activation.
use super::*;

/// The documents of a route share a module, whichever of them record media events, and the boot
/// of those that do holds the events. The module that fills a frame can be done before theirs.
/// Each logs the edits of its fields when one of them records, and a boot marks where they are
/// with all that it holds.
/// A document that keeps its script inline has no boot, and no log that only another one needs.
#[test]
fn media_events_are_held_for_the_documents_that_record_them() {
    const ROUTE: &str = "page/one/index.html page/three/index.html page/two/index.html";
    const PAGES: &str = "page/one/index.html page/three/index.html";
    let all = &format!("404.html index.html {ROUTE}");
    let pages = "top(nav).name == \"page\" && top(nav).params.slug != \"two\"";
    let press = "button \"Hear\" press=hear";
    let elsewhere = &format!("if top(nav).name != \"page\":\n        {press}");
    let edits = "input value=name input=write aria-label=\"Name\"";
    let sends = &format!("{edits} submit=hear");
    let page = |slug: &str, field: &str| {
        let test = format!("top(nav).name == \"page\" && top(nav).params.slug == \"{slug}\"");
        format!("if {test}:\n        {field}")
    };
    let once = &page("one", sends);
    let apart = &page("two", edits);
    let image = r#"image "https://example.com/a.svg" alt="" load=hear"#;
    let frame = r#"iframe src="https://example.com/a" sandbox="" title="A" load=hear"#;
    // Only the first page has an image.
    let beside = &format!("{}\n      {apart}", page("one", image));
    // The number of rows decides whether their style is a class, also in the script.
    let rows = "for i in range(top(nav).params.slug == \"one\" ? 1 : 9) key=i:\n        text \"Row\" padding=8 color=\"#223344\"";
    for (element, test, press, field, recording, logging, split) in [
        (
            image,
            "top(nav).name == \"home\"",
            press,
            sends.as_str(),
            "index.html",
            all.as_str(),
            5,
        ),
        (image, "heard > 0", press, "", "", all, 5),
        (image, pages, press, "", PAGES, all, 5),
        (
            image,
            pages,
            elsewhere,
            once,
            PAGES,
            "404.html index.html page/one/index.html",
            2,
        ),
        (
            image,
            pages,
            elsewhere,
            apart,
            PAGES,
            "404.html index.html",
            2,
        ),
        (image, pages, "", edits, PAGES, ROUTE, 5),
        (frame, pages, "", edits, PAGES, ROUTE, 5),
        (frame, "heard > 0", "", edits, "", "", 5),
        // A frame's event is never too early for an inline script.
        (frame, pages, elsewhere, apart, "", "404.html index.html", 2),
        (frame, pages, elsewhere, rows, "", "404.html index.html", 2),
        (
            frame,
            pages,
            elsewhere,
            beside,
            "page/one/index.html",
            "404.html index.html",
            2,
        ),
    ] {
        let app = tempfile::tempdir().unwrap();
        let source = format!(
            r#"routes nav:
  home "/" render=build
  page "/page/:slug" render=build pages=["one", "two", "three"]
  notfound render=build

component App:
  state heard = 0
  state name = ""
  action hear:
    heard = heard + 1
  action write(value: string):
    name = value
  view:
    column:
      if {test}:
        {element}
      text `${{heard}} ${{name}}`
      {press}
      {field}
"#
        );
        std::fs::write(app.path().join("app.contract"), source).unwrap();
        std::fs::write(
            app.path().join("app.json"),
            r#"{"app": {"id": "test.media", "name": "Media"}, "web_previews": {"origin": "https://example.com"}}"#,
        )
        .unwrap();
        let (regions, files) = published(app.path(), Default::default());
        assert_eq!(regions["entries"].as_object().unwrap().len(), split);
        let naming = |word: &str| -> String {
            files
                .iter()
                .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains(word))
                .map(|(path, _)| path.to_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let runtime = &regions["continuation"].as_str().unwrap()[1..];
        // With two boots, the route's documents keep their scripts. One without a log sends its events.
        let unlogged = recording.split(' ').filter(|page| !logging.contains(page));
        let unlogged = unlogged.collect::<Vec<_>>().join(" ");
        let (holding, sender) = match (split, recording) {
            (2, _) => ("", unlogged.as_str()),
            (_, "") => ("", ""),
            _ => (recording, runtime),
        };
        let holds = |word| if field.contains(word) { holding } else { "" };
        for (word, documents) in [
            ("_log=[];", logging),
            ("log.push([n,send]);", recording),
            (crate::media::HELD, holding),
            (crate::media::HELD_SUBMIT, holds("submit")),
            (
                "{end:r._log.length}",
                if logging == ROUTE {
                    ROUTE
                } else {
                    holds("input")
                },
            ),
            ("r._boot=", holding),
            ("early=r._media;", sender),
            ("/*media.", ""),
        ] {
            assert_eq!(naming(word), documents, "{test} {press} {field}: {word}");
        }
    }
}
