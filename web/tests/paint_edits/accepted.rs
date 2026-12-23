use super::{app, publish};
use exact_static_web::{Build, Design};
use std::fs;

#[test]
fn a_changed_import_cannot_replace_the_published_comparison() {
    let before = r#"use Label from "./label.contract"
component App
  view
    column opacity=1
      Label()
"#;
    let app = app(before);
    let label = app.path().join("label.contract");
    let component = |text: &str| format!("component Label\n  view\n    text \"{text}\"\n");
    fs::write(&label, component("First")).unwrap();
    let mut design = publish(&app);
    let edited = before.replace("opacity=1", "opacity=0.8");
    let checked = design.prepare_source_edit(edited.clone()).unwrap();
    assert!(checked.table["sites"].is_object());
    design.accept_source(checked).unwrap();
    fs::write(app.path().join("app.contract"), &edited).unwrap();
    fs::write(&label, component("Second")).unwrap();
    let next = edited.replace("opacity=0.8", "opacity=0.7");
    assert!(
        design.prepare_source(&next).is_err(),
        "changed import reached only the rebuild"
    );
    assert_eq!(design.source(), edited);
}

#[test]
fn a_snapshot_named_like_a_design_still_has_to_settle() {
    let products =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/products");
    let source = fs::read_to_string(products.join("app.contract")).unwrap();
    let before = source.replacen(
        "text \"Objects for an invented room\"",
        "text \"Objects for an invented room\" opacity=0.61",
        1,
    );
    assert_ne!(before, source);
    let app = app(&before);
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(products.join("app.json")).unwrap()).unwrap();
    manifest["forma"] = "real.forma".into();
    manifest["web"]["snapshots"]["https://products.example/products"] = "app.forma".into();
    fs::write(app.path().join("app.json"), manifest.to_string()).unwrap();
    fs::write(app.path().join("real.forma"), "forma products\n").unwrap();
    fs::copy(products.join("products.json"), app.path().join("app.forma")).unwrap();
    let design = publish(&app);
    fs::write(app.path().join("app.forma"), "invalid json").unwrap();
    let edited = before.replace("opacity=0.61", "opacity=0.62");
    let error = design.prepare_source(&edited).unwrap_err();
    assert!(error.contains("Snapshot resources failed"), "{error}");
}

#[test]
fn accepting_an_edit_prepared_against_an_older_revision_leaves_the_current_one() {
    let before = r#"component App
  view
    column
      text "First" opacity=1
      text "Second" opacity=1
"#;
    let app = app(before);
    let mut design = publish(&app);
    let first = before.replacen("opacity=1", "opacity=0.8", 1);
    let second = before.replace("\"Second\" opacity=1", "\"Second\" opacity=0.6");
    let a = design.prepare_source_edit(first.clone()).unwrap();
    let b = design.prepare_source_edit(second).unwrap();
    assert!(a.table["sites"].is_object() && b.table["sites"].is_object());
    design.accept_source(a).unwrap();
    assert!(design
        .accept_source(b)
        .unwrap_err()
        .contains("older page revision"));
    assert_eq!(
        design.source(),
        first,
        "stale prepared edit changed accepted source"
    );
    let next = design
        .prepare_source_edit(first.replace("0.8", "0.7"))
        .unwrap();
    assert!(
        next.table["sites"].is_object(),
        "a refusal preserves the accepted paint records"
    );
    design.reset();
    assert!(design
        .accept_source(next)
        .unwrap_err()
        .contains("older page revision"));
    assert_eq!(design.source(), before);
}

#[test]
fn a_conditional_token_edit_cannot_be_a_baseline_for_short_preparation() {
    let before = r#"component App
  state selected = true
  action toggle
    selected = !selected
  view
    column opacity=1
      button press=toggle
        text "Toggle"
      text "Reader" color=(selected ? "note.ink" : "black")
"#;
    let app = app(before);
    fs::write(
        app.path().join("app.forma"),
        "forma paint\n\ntheme\n  note.ink = #225588  scheme=fixed\n",
    )
    .unwrap();
    let mut design = publish(&app);
    let token = design.prepare_token_edit("note.ink", "#a33528").unwrap();
    assert!(token.requires_reopen());
    let mut replacement = design.replacement(&token).unwrap();
    assert!(design
        .accept_token_edit(token)
        .unwrap_err()
        .contains("replacement"));
    let built = replacement.publish(&app.path().join("replacement"));
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let next = replacement
        .prepare_source_edit(before.replace("opacity=1", "opacity=0.8"))
        .unwrap();
    assert!(next.table["sites"].is_object());
}

#[test]
fn forma_refuses_css_colour_names_for_authored_tokens() {
    let app = app("component App\n  view\n    text \"Ink\" color=\"red\"\n");
    fs::write(
        app.path().join("app.forma"),
        "forma paint\n\ntheme\n  red = #112233  scheme=fixed\n",
    )
    .unwrap();
    let mut design = Design::read(app.path()).unwrap();
    let publication = design.publish(&app.path().join("published"));
    assert_eq!(publication.exit_code, 1);
    assert!(publication
        .findings
        .iter()
        .any(|d| d.message.contains("`red` is a CSS word")));
}

#[test]
fn the_accepted_key_matches_a_fresh_development_publication() {
    let before = "component App\n  view\n    text \"Ink\" color=\"note.ink\" opacity=1\n";
    let app = app(before);
    let forma = app.path().join("app.forma");
    fs::write(
        &forma,
        "forma paint\n\ntheme\n  note.ink = #225588  scheme=fixed\n",
    )
    .unwrap();
    let mut design = publish(&app);
    let edited = before.replace("opacity=1", "opacity=0.8");
    let source = design.prepare_source_edit(edited.clone()).unwrap();
    let build = || {
        exact_static_web::build(&Build {
            app: app.path().into(),
            out: app.path().join("fresh"),
            development: true,
            fragment: None,
        })
        .receipt
        .input["inputs_sha256"]
            .clone()
    };
    fs::write(app.path().join("app.contract"), edited).unwrap();
    assert_eq!(
        source.table["inputs_sha256"],
        build(),
        "accepted Contract key"
    );
    design.accept_source(source).unwrap();
    let token = design.prepare_token_edit("note.ink", "#a33528").unwrap();
    fs::write(forma, token.design()).unwrap();
    assert_eq!(token.table["inputs_sha256"], build(), "accepted Forma key");
}

#[test]
fn a_routed_publication_is_its_own_full_comparison() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps");
    for name in ["notes", "studio", "web-fixture"] {
        let app = root.join(name);
        let out = tempfile::tempdir().unwrap();
        let mut design = Design::read(&app).unwrap();
        let built = design.publish(&out.path().join("published"));
        assert_eq!(built.exit_code, 0, "{name}: {:?}", built.findings);
        let same = design.prepare_source(design.source());
        assert!(same.is_ok(), "{name}: {same:?}");
    }
}

#[test]
fn a_signed_literal_expansion_keeps_printed_css_on_full_preparation() {
    let before = "component App\n  view\n    text \"Ink\" opacity=0\n";
    let app = app(before);
    let design = publish(&app);
    let edited = before.replace("opacity=0", "opacity=-0");
    let table = design.prepare_source(&edited).unwrap();
    assert!(table["sites"].is_array());
    assert_eq!(table, super::full(&app, &edited));
    let styles = table["styles"].as_object().unwrap();
    assert_eq!(styles.len(), 1);
    assert_eq!(styles.values().next().unwrap(), "opacity:0;");
}

#[test]
fn a_full_edit_rechecks_the_base_of_a_pending_token_edit() {
    let before = r#"component App
  view
    column gap=0
      text "Ink" color="note.ink"
"#;
    let app = app(before);
    fs::write(
        app.path().join("app.forma"),
        "forma paint\n\ntheme\n  note.ink = #225588  scheme=fixed\n",
    )
    .unwrap();
    let mut design = publish(&app);
    let stale = design.prepare_token_edit("note.ink", "#a33528").unwrap();
    let edited = before.replace("gap=0", "gap=12");
    let length = design.prepare_source_edit(edited.clone()).unwrap();
    assert!(length.table["sites"].is_array());
    design.accept_source(length).unwrap();
    assert!(design
        .accept_token_edit(stale)
        .unwrap_err()
        .contains("older page revision"));
    let retry = design.prepare_token_edit("note.ink", "#a33528").unwrap();
    assert!(retry.table["styles"]
        .as_object()
        .unwrap()
        .values()
        .any(|style| style.as_str().unwrap().contains("color:#a33528")));
    design.accept_token_edit(retry).unwrap();
    assert_eq!(design.source(), edited);
}

#[test]
fn a_superseded_token_candidate_cannot_be_accepted_as_plain_text() {
    let app = app("component App\n  view\n    text \"Ink\" color=\"note.ink\"\n");
    fs::write(
        app.path().join("app.forma"),
        "forma edit\n\ntheme\n  note.ink = #111111  scheme=fixed\n",
    )
    .unwrap();
    let mut installed = publish(&app);
    let stale = installed.prepare_token_edit("note.ink", "#222222").unwrap();
    let current = installed.prepare_token_edit("note.ink", "#333333").unwrap();
    installed.accept_token_edit(current).unwrap();
    assert!(
        installed
            .accept_token_edit(stale)
            .unwrap_err()
            .contains("older page revision"),
        "the public pair cannot install stale text"
    );
}
