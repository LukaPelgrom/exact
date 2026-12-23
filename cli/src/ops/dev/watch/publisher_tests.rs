use super::*;
use crate::ops::dev::server::DevServer;

fn rebuild(watch: &mut InputWatch, server: &mut DevServer, manual: bool) -> Vec<bool> {
    let mut results = Vec::new();
    watch.rebuild(manual, |watch| {
        let out = server.rebuild();
        results.push(out.passed);
        // As if every input changed after the build began.
        watch.captured = SystemTime::UNIX_EPOCH;
        watch.observe(SourceTarget::Web, out.source_paths, out.passed);
    });
    results
}

#[test]
fn published_files_follow_edits_refusals_and_removed_edges() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir_all(app.join("assets/.media")).unwrap();
    let asset = app.join("assets/.media/cover.png");
    let snapshot = app.join(".items.json");
    let manifest = app.join("app.json");
    let entry = app.join("app.contract");
    let with_asset = "routes nav:\n  home \"/\" render=build\ncomponent App:\n  view:\n    image \"/assets/.media/cover.png\" alt=\"Cover\"\n";
    let json = |file: &str| {
        serde_json::json!({
            "name": "Files", "app": {"id": "org.example.files", "name": "Files"},
            "web": {"url_states": ["/"], "snapshots": {"https://example.test/items": file}}
        })
        .to_string()
    };
    fs::write(&entry, with_asset).unwrap();
    fs::write(&manifest, json(".items.json")).unwrap();
    fs::write(&snapshot, "[]").unwrap();
    let mut watch = InputWatch::new(&app);
    let mut server = DevServer::bind(app.clone(), Some(0), false).unwrap();
    let mut run = |manual| rebuild(&mut watch, &mut server, manual);
    assert_eq!(
        run(true),
        [false, false],
        "the missing asset must be watched"
    );
    fs::write(&asset, "image one").unwrap();
    assert_eq!(
        run(false),
        [true, true],
        "the repaired build discovers the snapshot"
    );
    fs::write(&snapshot, "[1,2]").unwrap();
    assert_eq!(run(false), [true]);
    let staged = asset.with_file_name("replacement");
    fs::write(&staged, "image two").unwrap();
    fs::rename(&staged, &asset).unwrap();
    assert_eq!(run(false), [true]);
    fs::remove_file(&snapshot).unwrap();
    assert_eq!(run(false), [false]);
    fs::write(&snapshot, "[]").unwrap();
    assert_eq!(run(false), [true]);
    fs::remove_file(&asset).unwrap();
    assert_eq!(run(false), [false]);
    fs::write(&asset, "restored").unwrap();
    assert_eq!(run(false), [true]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let inside = app.join(".cover.png");
        let outside = temp.path().join("outside.png");
        fs::write(&inside, "inside bytes").unwrap();
        fs::write(&outside, "outside bytes").unwrap();
        for (target, expected) in [(&inside, true), (&outside, false), (&inside, true)] {
            symlink(target, &staged).unwrap();
            fs::rename(&staged, &asset).unwrap();
            assert_eq!(
                run(false),
                [expected],
                "authored asset symlink must be observed"
            );
        }
        let first = app.join(".first.json");
        let second = app.join(".second.json");
        fs::write(&first, "[1]").unwrap();
        fs::write(&second, "[2]").unwrap();
        for target in [&first, &second] {
            symlink(target, &staged).unwrap();
            fs::rename(&staged, &snapshot).unwrap();
            assert_eq!(
                run(false),
                [true],
                "snapshot symlink must follow its current target"
            );
        }
        fs::write(first, "[3]").unwrap();
        assert!(
            run(false).is_empty(),
            "the retired snapshot target must be ignored"
        );
    }

    fs::write(&entry, "component App:\n  view:\n    text \"Standalone\"\n").unwrap();
    fs::write(
        &manifest,
        r#"{"name":"Files","app":{"id":"org.example.files","name":"Files"}}"#,
    )
    .unwrap();
    assert_eq!(run(false), [true]);
    fs::remove_file(&asset).unwrap();
    fs::remove_file(&snapshot).unwrap();
    assert!(run(false).is_empty());

    fs::write(app.join("assets/visible.png"), "ordinary image").unwrap();
    fs::write(app.join("items.json"), "[]").unwrap();
    fs::write(&entry, with_asset.replace(".media/cover", "visible")).unwrap();
    fs::write(&manifest, json("items.json")).unwrap();
    assert_eq!(
        run(false),
        [true],
        "ordinary publication inputs need only one build"
    );
    assert!(run(false).is_empty());
}

#[test]
fn web_preview_tracks_hidden_typescript_imports_through_repair_and_removal() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Labels","app":{"id":"org.example.labels","name":"Labels"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        "component App:\n  resource title = load() as shape string\n  view:\n    text title\n",
    )
    .unwrap();
    let entry = app.join("app.ts");
    fs::write(
        &entry,
        "import { label } from './.shared/label'; export function load() { return label(); }",
    )
    .unwrap();
    let helper = app.join(".shared/label.ts");
    fs::create_dir(app.join(".shared")).unwrap();
    let mut watch = InputWatch::new(&app);
    let mut server = DevServer::bind(app, Some(0), false).unwrap();
    let mut run = |manual| rebuild(&mut watch, &mut server, manual);
    assert_eq!(run(true), [false, false]);
    fs::write(&helper, "export function label() { return 'Ready'; }").unwrap();
    assert_eq!(run(false), [true]);
    fs::write(&helper, "export function label() { return 'Updated'; }").unwrap();
    assert_eq!(run(false), [true]);
    fs::write(entry, "export function load() { return 'Local'; }").unwrap();
    assert_eq!(run(false), [true]);
    fs::remove_file(helper).unwrap();
    assert!(run(false).is_empty());
}

#[test]
fn reached_drawer_reports_its_missing_authored_path() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    canvas surface=paint() width=120 height=64\n",
    )
    .unwrap();
    fs::write(app.join("app.json"), r#"{"app":{"id":"org.example.drawer","name":"Drawer"},"web_drawers":{"paint":{"wasm":".paint.wasm","memory_pages":1}}}"#).unwrap();
    let mut server = DevServer::bind(app.clone(), Some(0), false).unwrap();
    let out = server.rebuild();
    assert!(!out.passed);
    assert!(out.source_paths.contains(&app.join(".paint.wasm")));
}

#[test]
fn provider_entry_and_declaration_recover_and_retire() {
    use crate::ops::dev::dev_tests::http_get;
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap();
    let entry = app.join("app.contract");
    fs::write(&entry, "use calibrate from \"instrument\"\ncomponent App\n  action adjust\n    calibrate()\n  view\n    button \"Calibrate\" press=adjust\n").unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.instrument","name":"Instrument"},"packages":["instrument"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("package.json"),
        r#"{"dependencies":{"instrument":"1.0.0","instrument-web":"1.0.0"}}"#,
    )
    .unwrap();
    let names = json!([{"send":"calibrate","answers":null}]);
    let interface = json!({"name":"instrument","kind":"interface","names":names});
    let mut implementation = json!({"kind":"implementation","implements":"instrument@1.x","targets":["web"],"names":names,"sources":{"javascript":["live.mjs"]}});
    for (name, declaration) in [
        ("instrument", &interface),
        ("instrument-web", &implementation),
    ] {
        let pkg = app.join("node_modules").join(name);
        fs::create_dir_all(&pkg).unwrap();
        let manifest = json!({"name":name,"version":"1.0.0","exports":"./exact.json"});
        fs::write(pkg.join("package.json"), manifest.to_string()).unwrap();
        fs::write(pkg.join("exact.json"), declaration.to_string()).unwrap();
    }
    let provider = app.join("node_modules/instrument-web");
    let first = provider.join("live.mjs");
    let next = provider.join("next.mjs");
    let mut watch = InputWatch::new(&app);
    let mut server = DevServer::bind(app, Some(0), false).unwrap();
    let port = server.port();
    let mut run = |manual| rebuild(&mut watch, &mut server, manual);
    assert_eq!(run(true), [false, false]);
    fs::write(&first, "export const version = 1;").unwrap();
    assert_eq!(run(false), [true, true]);
    let served = || http_get(port, "/exact-pkg/instrument.mjs").2;
    assert_eq!(served(), "export const version = 1;");
    fs::write(&first, "export const version = 21;").unwrap();
    assert_eq!(run(false), [true]);
    assert_eq!(served(), "export const version = 21;");
    implementation["sources"]["javascript"][0] = "next.mjs".into();
    fs::write(provider.join("exact.json"), implementation.to_string()).unwrap();
    assert_eq!(run(false), [false, false]);
    fs::write(&next, "export const version = 3;").unwrap();
    assert_eq!(run(false), [true]);
    assert_eq!(served(), "export const version = 3;");
    fs::remove_file(&first).unwrap();
    assert!(run(false).is_empty());
}

#[test]
fn package_design_watches_default_and_required_files() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap();
    let pkg = app.join("node_modules/cards");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        app.join("app.contract"),
        "use Card from \"cards\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.cards","name":"Cards"}}"#,
    )
    .unwrap();
    let package = pkg.join("package.json");
    let mut declaration = json!({"name":"cards","version":"1.0.0","exports":"./card.contract"});
    fs::write(&package, declaration.to_string()).unwrap();
    fs::write(
        pkg.join("card.contract"),
        "component Card\n  view\n    text \"Card\"\n",
    )
    .unwrap();
    let mut watch = InputWatch::new(&app);
    let mut server = DevServer::bind(app, Some(0), false).unwrap();
    let mut run = |manual| rebuild(&mut watch, &mut server, manual);
    assert_eq!(run(true), [true, true]);
    let implicit = pkg.join("cards.forma");
    fs::write(&implicit, "not a design").unwrap();
    assert_eq!(run(false), [false]);
    fs::write(&implicit, "forma cards").unwrap();
    assert_eq!(run(false), [true]);
    fs::remove_file(&implicit).unwrap();
    assert_eq!(run(false), [true]);
    declaration["forma"] = "appearance.forma".into();
    fs::write(package, declaration.to_string()).unwrap();
    assert_eq!(run(false), [false, false]);
    fs::write(pkg.join("appearance.forma"), "forma cards").unwrap();
    assert_eq!(run(false), [true]);
    fs::write(implicit, "unused").unwrap();
    assert!(run(false).is_empty());
}

#[test]
fn surface_admission_rebuilds_on_creation_repair_and_removal() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().canonicalize().unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Surface","app":{"id":"org.example.surface","name":"Surface"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Surface\"\n",
    )
    .unwrap();
    let mut watch = InputWatch::new(&app);
    let mut server = DevServer::bind(app.clone(), Some(0), false).unwrap();
    let mut run = |manual| rebuild(&mut watch, &mut server, manual);
    assert_eq!(run(true), [true], "first success publishes once");
    let shells = app.join(".shells");
    fs::create_dir(&shells).unwrap();
    let declarations = shells.join("surfaces.json");
    fs::write(&declarations, "[]").unwrap();
    assert_eq!(run(false), [false], "a malformed declaration refuses");
    fs::write(&declarations, "{}").unwrap();
    assert_eq!(run(false), [true], "repair clears the refusal");
    fs::remove_file(declarations).unwrap();
    assert_eq!(run(false), [true], "removal restores absent declarations");
    fs::write(shells.join("other.json"), "[]").unwrap();
    assert!(run(false).is_empty(), "unrelated build files are ignored");
}
