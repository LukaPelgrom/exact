use super::*;

#[test]
fn seeded_bundle_includes_only_declared_siblings_at_the_original_site() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("deck")).unwrap();
    fs::write(root.join("deck/index.html"), "Hello").unwrap();
    fs::write(root.join("deck/app.mjs"), "export default 1").unwrap();
    fs::write(root.join("deck/details.json"), "{}").unwrap();
    let source = r#"component App:
  state label = ""
  action received(payload):
    label = payload
  view:
    column:
      text label
      iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=received
"#;
    let plan = contract::compile(source).unwrap();
    let paths = ["deck/index.html", "deck/app.mjs"];
    let read = |plan: &exact_plan::Plan, names: &[&str]| Assets::read(plan, root, names);
    let (sites, bundle) = read(&plan, &paths).unwrap();
    assert_eq!(sites, [3]);
    assert_eq!(bundle.entry, "/deck/index.html");
    assert_eq!(
        bundle.get("/deck/index.html"),
        Some(("Hello".as_bytes(), "text/html"))
    );
    assert!(bundle.get("/deck/details.json").is_none());
    fs::write(root.join(paths[1]), "changed").unwrap();
    assert_eq!(bundle.get("/deck/app.mjs").unwrap().0, b"export default 1");
    assert!(read(&plan, &paths[1..]).is_err());
    for other in [
        paths[0],
        "deck/../app.mjs",
        "deck/app.mjs#",
        "app.json",
        "lib/app.mjs",
    ] {
        assert!(read(&plan, &[paths[0], other]).is_err(), "{other}");
    }
    std::os::unix::fs::symlink(root.join(paths[1]), root.join("deck/link.js")).unwrap();
    assert!(read(&plan, &[paths[0], "deck/link.js"]).is_err());
    for changed in [
        source.replace("allow-scripts ", ""),
        source.replace(" allow-same-origin", ""),
        source.replace("allow-scripts", "allow-scripts allow-forms"),
        source.replace("\"/deck/index.html\"", "label"),
    ] {
        assert!(read(&contract::compile(&changed).unwrap(), &paths).is_err());
    }
    fs::write(root.join("delivery.json"), "{}").unwrap();
    assert!(read(&plan, &paths).is_err());
}
