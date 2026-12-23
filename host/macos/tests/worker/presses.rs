use super::*;

#[test]
fn only_worker_windows_with_test_ids_link_the_dropped_press_count() {
    let config = MacosAppConfig::defaults_for("Bursts");
    for (id, release, linked) in [
        (r#" testId="go""#, true, true),
        (r#" testId="go""#, false, false),
        ("", true, false),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state n = 0
  action go:
    n = n + 1
  view:
    column width="100%" height="100%":
      button press=go{id}:
        text `Go ${{n}}`
      list virtualized=true width="100%" height=200:
        for i in range(40) key=i:
          row width="100%" height=40:
            text `Row ${{i}}`
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, release);
        assert_eq!(selected.worker_engine, release);
        // The archive exports the count only with native inputs.
        assert!(selected.native_hints);
        let (header, swift) = emit_links(&selected);
        for source in [header, swift] {
            assert_eq!(source.contains("exact_worker_take_dropped_presses"), linked);
        }
    }
}

#[test]
fn fieldbook_workspace_links_the_dropped_press_count() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let (plan, _) = compile_app_plan(&app).unwrap();
    let config = MacosAppConfig::load(&app).unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.worker_engine && selected.native_hints);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("exact_worker_take_dropped_presses"));
}
