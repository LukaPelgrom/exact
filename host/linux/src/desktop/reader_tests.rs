use super::*;

#[test]
fn seeded_reader_rejects_invalid_viewport_metrics() {
    assert_eq!(height(312. / 790., 790), Some(312));
    assert_eq!(height(27.5 / 400., 800), Some(55));
    for ratio in [f64::NAN, f64::INFINITY, -1., 0., f64::MAX] {
        assert_eq!(height(ratio, 530), None);
    }
}

#[test]
fn seeded_reader_sources_accept_only_inline_html() {
    for (url, text) in [
        ("data:text/html,Short%20message", "Short message"),
        ("data:text/html;charset=utf-8,Reply%20%E2%9C%93", "Reply ✓"),
        ("data:text/html;base64,UmVzZXQ=", "Reset"),
    ] {
        assert_eq!(inline(url).as_deref(), Some(text));
    }
    for url in [
        "/note.html",
        "https://example.invalid/",
        "data:text/plain,Hi",
        "data:text/html,%ff",
        "data:text/html,%00",
        "data:text/html,%",
        "data:text/html;base64,SGk=!",
    ] {
        assert!(inline(url).is_none(), "{url}");
    }
}

#[test]
fn seeded_reader_reports_load_once_after_the_first_accepted_measurement() {
    use super::super::backend::Backend as _;
    let plan = contract::compile(
        r#"component App:
  state loads = 0
  state page = "data:text/html,One"
  action loaded:
    loads = loads + 1
  action replace:
    page = "data:text/html,Two"
  view:
    column:
      button "Replace" press=replace testId="replace"
      iframe src=page sandbox="" load=loaded width=240 testId="page"
      text `Loads ${loads}` testId="count"
"#,
    )
    .unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, "/", (), (), (300, 400)).unwrap();
    host.frame().unwrap();
    let page = host.find("page").unwrap();
    let count = host.find("count").unwrap();
    let (target, resource, source) = host.engine().webview_grant(page).unwrap();
    let grant = Grant {
        visit: 1,
        session: host.snapshot().header.session,
        target,
        resource,
        source,
    };
    let mount = Arc::new(AtomicBool::new(false));
    let measure = |receipt: &Arc<AtomicBool>, width| Measurement {
        delivered: Arc::downgrade(receipt),
        grant: grant.clone(),
        width,
        height: 120.,
    };
    let check = |host: &crate::Host, expected: &str| {
        let (_, value) = host.snapshot().row::<exact_scene::Text>(count).unwrap();
        assert_eq!(value, expected);
    };
    let detached = measure(&Arc::default(), 240.);
    host.size_document(detached).unwrap();
    host.size_document(measure(&mount, 180.)).unwrap();
    check(&host, "Loads 0");
    let staged = host.stage();
    host.hold_presentation();
    host.size_document(measure(&mount, 240.)).unwrap();
    assert!(grant.current(&host.surface(), 1));
    assert!(!grant.current(&host.surface(), 2));
    host.present(staged).unwrap();
    check(&host, "Loads 1");
    host.size_document(measure(&mount, 240.)).unwrap();
    check(&host, "Loads 1");
    let pending = Arc::default();
    host.press(host.find("replace").unwrap()).unwrap();
    assert!(!grant.current(&host.surface(), 1));
    host.size_document(measure(&pending, 240.)).unwrap();
    check(&host, "Loads 1");
}
