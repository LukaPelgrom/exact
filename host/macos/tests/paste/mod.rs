use super::*;
use exact_macos::{
    admit_plan,
    build::{emit_links, preview_recipe_args},
    MacosAppConfig,
};

#[test]
fn mac_editor_reports_a_paste_only_where_it_can() {
    let app = |field: &str| {
        contract::compile(&format!(
            r#"component App:
  state hidden = true
  state log = ""
  action pasted(e: ClipboardEvent):
    log = e.text
  action selected(e: InputEvent):
    hidden = e.selectionStart == 0
  view:
    column:
      {field}
"#
        ))
        .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("Paste");
    for (field, admitted) in [
        (r#"textarea aria-label="Note" paste=pasted"#, true),
        (r#"input aria-label="Title" paste=pasted"#, true),
        (
            r#"input type="email" multiple=false aria-label="Mail" paste=pasted"#,
            true,
        ),
        (
            r#"input type="password" aria-label="Key" paste=pasted"#,
            false,
        ),
        (
            r#"input type="SEARCH" aria-label="Find" paste=pasted"#,
            false,
        ),
        (
            r#"input type=(hidden ? "password" : "text") aria-label="Key" paste=pasted"#,
            false,
        ),
        (
            r#"input type="email" multiple=true aria-label="To" paste=pasted"#,
            false,
        ),
        (r#"button "Save" paste=pasted"#, false),
        (r#"column paste=pasted"#, false),
    ] {
        let plan = app(field);
        match admit_plan(&plan, dir.path(), false) {
            Ok(_) => assert!(admitted, "{field}"),
            Err(refusals) => {
                assert!(!admitted, "{field}: {refusals:?}");
                let refusal = (refusals.iter())
                    .find(|r| r.key.as_deref() == Some("handlers.event.paste"))
                    .unwrap();
                assert_eq!(refusal.sites.len(), 1);
                assert!(refusal.guidance.is_some());
            }
        }
        assert!(exact_core_link::admit_ios(&plan, false).is_err());
    }
    let area = app(r#"textarea aria-label="Note" paste=pasted"#);
    let refusals = admit_plan(&area, dir.path(), true).err().unwrap();
    assert!(
        refusals.iter().any(|r| r.message.contains("Origin")),
        "{refusals:?}"
    );
    for (field, linked) in [
        (r#"textarea aria-label="Note" paste=pasted"#, true),
        (r#"textarea aria-label="Note""#, false),
        (
            r#"input aria-label="Title" selectionchange=selected"#,
            false,
        ),
    ] {
        let (selected, args) = preview_recipe_args(&app(field), &config, true).unwrap();
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            args.join(" ").contains("exact_mac_paste"),
            linked,
            "{field}"
        );
        assert_eq!(swift.contains("class MacPastes"), linked, "{field}");
    }
}

/// Reads a private board in place of the reader's clipboard.
#[test]
#[ignore = "pastes files, pictures and text into AppKit editors"]
fn paste_hands_over_files_and_types_text() {
    let ws = workspace_root();
    let contract = include_str!("paste.contract");
    let markdown = contract.replace("textarea ", "textarea markup=\"markdown\" ");
    for (name, worker, source) in [("Paste", true, contract), ("PasteDirect", false, &markdown)] {
        let app = tempfile::tempdir().unwrap();
        fs::write(app.path().join("app.contract"), source).unwrap();
        fs::write(
            app.path().join("app.json"),
            serde_json::json!({
                "app": {"name": name, "id": format!("org.example.{}", name.to_lowercase())},
                "host": {"macos": {"workerEngine": worker}}
            })
            .to_string(),
        )
        .unwrap();
        exercise_window(
            app.path(),
            &ws.join(format!("target/macos-{}", name.to_lowercase())),
            name,
            &format!(
                "private let expectsWorker = {worker}\n{}",
                include_str!("PasteWindow.swift")
            ),
            false,
        );
    }
}
