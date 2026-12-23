use super::*;
use exact_plan::Plan;
use std::sync::LazyLock;

static FIELDBOOK: LazyLock<(Plan, MacosAppConfig)> = LazyLock::new(|| {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let config = MacosAppConfig::load(&app).unwrap();
    (compile_app_plan(&app).unwrap().0, config)
});

#[test]
fn fieldbook_workspace_waits_for_engine_and_store_before_discard() {
    let (plan, mut config) = (&FIELDBOOK.0, FIELDBOOK.1.clone());
    assert!(config.worker_engine);
    for (release, worker) in [(true, true), (true, false), (false, true)] {
        config.worker_engine = worker;
        let selected = select_for_plan(plan, &config, release);
        assert!(selected.workspace && selected.scroll && selected.multi_window);
        assert!(!selected.tier2 && !selected.no_std);
        assert_eq!(selected.worker_engine, release && worker);
        let (header, swift) = emit_links(&selected);
        assert_eq!(
            header.contains("exact_worker_field_settled"),
            release && worker
        );
        assert!(header.contains("exact_mac_calls_idle"));
        assert!(swift.contains("exact_mac_calls_idle(worker.raw)"));
        assert_eq!(
            swift.contains("exact_worker_mac_calls_pump"),
            release && worker
        );
        assert_eq!(swift.contains("exact_worker_settled"), release && worker);
        let mut single = selected;
        single.router = false;
        single.multi_window = false;
        single.material = false;
        single.nav_chrome = false;
        let (_, swift) = emit_links(&single);
        assert!(swift.contains("reg.register(win, sessionId:"));
        assert!(swift.contains("MacWorkspace.review(windows:"));
    }
}

#[test]
fn fieldbook_workspace_links_the_dropped_press_count() {
    let selected = select_for_plan(&FIELDBOOK.0, &FIELDBOOK.1, true);
    assert!(selected.worker_engine && selected.native_hints);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("exact_worker_take_dropped_presses"));
}
