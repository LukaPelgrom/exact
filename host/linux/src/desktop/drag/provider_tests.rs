use super::*;

pub(super) fn catalogue() -> Photos {
    let plan = contract::compile(
        r#"component App:
  view:
    link href="/" draggable=true dataTransfer=DataTransfer(files=["assets/a.png"], names=["First"]):
      text "Album"
"#,
    )
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    for name in ["a.png", "b & c.png"] {
        std::fs::write(
            assets.join(name),
            include_bytes!("../../../../../apps/apple-images/assets/sample.png"),
        )
        .unwrap();
    }
    exact_linux_api::describe(root.path(), &plan, false)
        .unwrap()
        .images
        .photos
}

#[test]
#[ignore = "needs an isolated GTK display"]
fn seeded_rich_advertises_only_the_public_formats() {
    gtk4::init().unwrap();
    let photos = catalogue();
    let offer = prepare(
        PublicOffer::Card {
            text: "Card",
            html: "<img src='assets/a.png'>",
            pictures: Some("assets%2Fa.png\n"),
        },
        &photos,
    )
    .unwrap();
    let formats = offer.formats().union_serialize_mime_types();
    assert!(formats.contain_mime_type("text/html"));
    assert!(formats.contain_mime_type("text/plain;charset=utf-8"));
    assert!(!formats.contain_mime_type("image/png"));
    let files = prepare(
        PublicOffer::Files {
            paths: "assets%2Fa.png\n",
            names: "Photo\n",
        },
        &photos,
    )
    .unwrap();
    let types = files.formats();
    assert!(types.contain_mime_type("text/uri-list"));
    assert!(!types.contain_mime_type("text/plain;charset=utf-8"));
    assert!(!types.contain_mime_type("text/html"));
    assert!(prepare(
        PublicOffer::Card {
            text: "",
            html: "<img src='assets/a.png'>",
            pictures: Some("")
        },
        &photos
    )
    .is_none());
}
