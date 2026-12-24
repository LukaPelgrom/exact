use super::*;
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{BindingKind, BindingsId, BindingsRow, NodesId, TypeKind};
use exact_schema::{NodeType, PropId, StyleId};

#[test]
fn the_uikit_viewport_follows_the_presenter_even_with_shared_web_metrics() {
    let web = Some(StyleColumn::Web);
    let ios = Some(StyleColumn::Ios);
    assert!(AdmissionHost::UIKit.uikit_viewport(web));
    assert!(AdmissionHost::Portable.uikit_viewport(ios));
    assert!(!AdmissionHost::Portable.uikit_viewport(web));
    assert!(!AdmissionHost::AppKit.uikit_viewport(ios));
}

#[test]
fn tier2_and_progress_scan_only_the_binding_body() {
    let mut plan = contract::compile(
        r#"component App:
  state expanded = true
  derive alignment = expanded ? "justify" : "left"
  derive amount = (expanded ? some("0.5") : none) ?? "0"
  view:
    column:
      text "Status" text-align=alignment
      progress value=amount
"#,
    )
    .unwrap();
    let classify = |p: &Plan| {
        let missing = DYNAMIC.admit(p).unwrap().missing;
        (
            needs_tier2_text(p),
            missing.contains_key("layout.control-metrics"),
        )
    };
    let mut direct = plan.clone();
    for b in direct.bindings.to_mut() {
        if let Some(id) = crate::direct(&plan.code_at(b.expr), Opcode::LoadDerive) {
            b.expr = plan.derives[id as usize].body;
        }
    }
    assert_eq!(classify(&direct), (true, true));
    for unsettled in [false, true] {
        for row in &mut plan.derives {
            row.unsettled = unsettled;
        }
        assert_eq!(classify(&plan), (false, false), "unsettled {unsettled}");
    }
}

#[test]
fn indexed_repeated_bindings_keep_exact_counts_sites_and_fail_closed_verdicts() {
    let seed = hello();
    let style = |id: StyleId, expr: Code, written: bool| BindingsRow {
        kind: BindingKind::Style,
        id: id as u16,
        written,
        expr,
    };
    let prop = |id: PropId, expr: Code| BindingsRow {
        kind: BindingKind::Prop,
        id: id as u16,
        written: true,
        expr,
    };

    // Build >4096 bindings so Plan::decode indexes p.bindings (Storage::Indexed).
    let build_indexed = |extra_invalid: Option<&str>| -> (Plan, Plan) {
        let mut b = PlanBuilder::new(seed.kernel_schema_digest, seed.compiler_identity);
        let pad_code = b.constant(&Value::str("8px"));
        let bg_code = b.constant(&Value::str("#112233"));
        let bad_safe = b.constant(&Value::str("not-an-edge"));
        let bad_bg_img = b.constant(&Value::str("linear-gradient(#000, #fff)"));
        let bad_rev = b.constant(&Value::str("row-reverse"));
        let text_code = b.constant(&Value::str("hello"));

        let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let pair = [
            style(StyleId::PaddingLeft, pad_code, true),
            style(StyleId::BackgroundColor, bg_code, false),
        ];
        for i in 0..2200 {
            b.node(
                NodeType::View as u8,
                Some(root),
                None,
                i as u32,
                &pair,
                &[],
                None,
            );
        }
        match extra_invalid {
            Some("safe_area") => {
                let row = [style(StyleId::SafeArea, bad_safe, true)];
                for i in 0..3 {
                    b.node(
                        NodeType::View as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            Some("bg_image_on_text") => {
                let rows = [
                    prop(PropId::Text, text_code),
                    style(StyleId::BackgroundImage, bad_bg_img, true),
                ];
                for i in 0..2 {
                    b.node(
                        NodeType::Text as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &rows,
                        &[],
                        None,
                    );
                }
            }
            Some("reverse_scroll") => {
                let row = [style(StyleId::FlexDirection, bad_rev, true)];
                for i in 0..2 {
                    b.node(
                        NodeType::ScrollView as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            Some("bad_overflow_x") => {
                let t_num = b.primitive(TypeKind::Number);
                let init = b.constant(&Value::Number(0.0));
                let s = b.slot("x", t_num, init);
                let mut asm = Asm::new();
                asm.load_slot(s);
                let expr = b.code(asm);
                let row = [style(StyleId::OverflowX, expr, true)];
                for i in 0..2 {
                    b.node(
                        NodeType::View as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            _ => {}
        }
        let owned = b.finish().unwrap();
        let bytes = owned.encode();
        let indexed = Plan::decode(&bytes).unwrap();
        assert!(indexed.bindings.fact_slots().0 < indexed.bindings.len());
        (owned, indexed)
    };

    // 1. Positive parity between Storage::Owned and Storage::Indexed.
    let (owned, indexed) = build_indexed(None);
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert!(a_indexed.missing.is_empty(), "{:?}", a_indexed.missing);
    assert_eq!(a_owned.used, a_indexed.used);
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(a_indexed.used["style.padding_left"], 2200);
    assert_eq!(a_indexed.used["style-binding.implied"], 2200);

    // 2. Repeated invalid SafeArea value reports every wire BindingsId and exact count.
    let (owned, indexed) = build_indexed(Some("safe_area"));
    let mut owned_sites = Vec::new();
    let mut indexed_sites = Vec::new();
    let a_owned = DYNAMIC
        .admit_with_sites(&owned, |s, k| {
            if k == "value.style.safe_area" {
                owned_sites.push(s);
            }
        })
        .unwrap();
    let a_indexed = DYNAMIC
        .admit_with_sites(&indexed, |s, k| {
            if k == "value.style.safe_area" {
                indexed_sites.push(s);
            }
        })
        .unwrap();
    assert_eq!(a_indexed.missing.get("value.style.safe_area"), Some(&6));
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(owned_sites.len(), 6);
    assert_eq!(owned_sites, indexed_sites);
    let distinct_ids: BTreeSet<_> = indexed_sites
        .iter()
        .filter_map(|s| match *s {
            AdmissionSite::Binding(BindingsId(id)) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(distinct_ids.len(), 3);

    // 3. Repeated node-specific refusals (BackgroundImage on Text, row-reverse on ScrollView).
    let (owned, indexed) = build_indexed(Some("bg_image_on_text"));
    let mut sites = Vec::new();
    let a_owned = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &owned, |_, _| {})
        .unwrap();
    let a_indexed = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &indexed, |s, k| {
            if k == "value.style.background_image" {
                sites.push(s);
            }
        })
        .unwrap();
    assert_eq!(
        a_indexed.missing.get("value.style.background_image"),
        Some(&2)
    );
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(sites.len(), 2);
    assert!(sites
        .iter()
        .all(|s| matches!(s, AdmissionSite::NodeBinding(NodesId(_), BindingsId(_)))));

    let (owned, indexed) = build_indexed(Some("reverse_scroll"));
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert_eq!(a_indexed.missing.get("layout.reverse-scroll"), Some(&2));
    assert_eq!(a_owned.missing, a_indexed.missing);

    // 4. Repeated invalid computed OverflowX reports refused_axes per wire BindingsId.
    let (owned, indexed) = build_indexed(Some("bad_overflow_x"));
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert_eq!(a_indexed.missing.get("style-binding.computed"), Some(&2));
    assert_eq!(a_owned.missing, a_indexed.missing);

    // 5. Repeated unlinked product body charges every reference in evaluator.body-unlinked.
    let mut b = PlanBuilder::new(seed.kernel_schema_digest, seed.compiler_identity);
    let t_str = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str("hi"));
    let s = b.slot("label", t_str, init);
    let mut asm = Asm::new();
    asm.load_slot(s);
    let load_label = b.code(asm);
    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let row = [prop(PropId::Text, load_label)];
    for i in 0..10 {
        b.node(NodeType::Text as u8, Some(root), None, i, &row, &[], None);
    }
    let stateful = b.finish().unwrap();
    let a = without_load_slot().admit(&stateful).unwrap();
    assert_eq!(a.missing.get("evaluator.body-unlinked"), Some(&10));
}

fn without_load_slot() -> Links {
    const PROD: Product = Product {
        flex: true,
        grid: true,
        buttons: true,
        bound_edges: &[],
    };
    fn admit_without_load_slot(code: &[u8]) -> bool {
        code.first() != Some(&(Opcode::LoadSlot as u8))
    }
    fn reject_load_slot(code: &[u8]) -> Result<Vec<exact_core_eval::Step>, String> {
        if admit_without_load_slot(code) {
            exact_core_eval::lower(code)
        } else {
            Err("unlinked".into())
        }
    }
    Links {
        product: Some(&PROD),
        body: Bodies {
            admits: Some(admit_without_load_slot),
            lower: reject_load_slot,
        },
        ..DYNAMIC
    }
}

#[test]
fn dormant_tab_checks_shared_styles_once_and_keeps_each_refusal() {
    use std::cell::Cell;
    thread_local! {
        static BINDS: Cell<usize> = const { Cell::new(0) };
    }
    let mut plan = contract::compile(
        r#"routes nav:
  tab home "/"
  tab archive "/archive"
  notfound
component App:
  state wide = false
  view:
    column:
      text "Ready"
      if nav.tab == "archive":
        text "Archived" width=(wide ? 100 : 20)
"#,
    )
    .unwrap();
    let mut node = plan.nodes.iter().last().unwrap();
    assert!(node.arm.is_some());
    let row = node
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|b| b.is_style(StyleId::Width))
        .unwrap();
    const STYLES: StyleUnit = StyleUnit {
        bind: Some(|p, b, parse, at| {
            BINDS.set(BINDS.get() + 1);
            bind_painted_style(p, b, parse, at)
        }),
        ..*DYNAMIC.styles.unwrap()
    };
    let links = Links {
        styles: Some(&STYLES),
        ..DYNAMIC
    };
    for _ in 0..128 {
        node.order += 1;
        node.bindings.start = plan.bindings.len() as u32;
        node.bindings.len = 1;
        plan.bindings.to_mut().push(row);
        plan.nodes.to_mut().push(node);
    }
    BINDS.set(0);
    let report = links.admit(&plan).unwrap();
    assert!(report.missing.is_empty(), "{:?}", report.missing);
    assert_eq!(report.used["style.width"], 129);
    assert_eq!(BINDS.get(), 1);

    let unlinked = without_load_slot().admit(&plan).unwrap();
    // The guard and all 129 widths read a slot.
    assert_eq!(
        unlinked.missing,
        Counts::from([("evaluator.body-unlinked".into(), 130)])
    );

    let id = plan.bindings.len() - 1;
    plan.bindings.to_mut()[id].id = StyleId::Display as u16;
    let report = links.admit(&plan).unwrap();
    assert_eq!(
        report.missing,
        Counts::from([
            ("regions.style-binding.computed".into(), 1),
            ("style-binding.computed".into(), 1),
        ])
    );

    plan.bindings.to_mut()[id] = row;
    let mut body = plan.code_at(row.expr).to_vec();
    body[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
    plan.bindings.to_mut()[id].expr.offset = plan.code_len() as u32;
    plan.code_mut().extend(body);
    let operand = plan.validate().unwrap_err();
    assert_eq!(
        links.admit(&plan).unwrap_err(),
        format!("invalid format-7 plan: {operand}")
    );
}

#[test]
fn a_product_checks_each_nonempty_range_once_and_counts_every_reference() {
    use exact_plan::ArgsRow;
    thread_local! {
        static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let mut plan = contract::compile(include_str!(
        "../../core-link/tests/fixtures/state.contract"
    ))
    .unwrap();
    let offset = plan.code.len() as u32;
    plan.code.to_mut().extend([Opcode::Return as u8; 2]);
    let short = Code { offset, len: 1 };
    let long = Code { offset, len: 2 };
    let other = Code {
        offset: offset + 1,
        len: 1,
    };
    plan.args = [short, long, other, short, long]
        .map(|expr| ArgsRow { expr })
        .to_vec();
    let mut ranges = BTreeSet::new();
    plan.each_code(&mut |c| {
        if c.len != 0 {
            ranges.insert((c.offset, c.len));
        }
    });
    let product = Links {
        body: Bodies {
            admits: Some(|wire| {
                assert!(!wire.is_empty());
                CHECKS.set(CHECKS.get() + 1);
                wire != [Opcode::Return as u8; 2]
            }),
            lower: |_| panic!("inspection must not lower steps"),
        },
        product: Some(&Product {
            flex: false,
            grid: false,
            buttons: false,
            bound_edges: &[],
        }),
        ..DYNAMIC
    };
    let dynamic = DYNAMIC.admit(&plan).unwrap();
    CHECKS.set(0);
    let report = product.admit(&plan).unwrap();
    assert_eq!(CHECKS.get(), ranges.len());
    assert_eq!(report.used["opcode.Return"], dynamic.used["opcode.Return"]);
    assert_eq!(
        report.missing,
        Counts::from([("evaluator.body-unlinked".into(), 2)])
    );
}

#[test]
fn property_words_are_required_for_each_binding_that_reads_them() {
    let missing = |node: &str| {
        let plan = contract::compile(&format!("component App:\n  view:\n    {node}\n")).unwrap();
        DYNAMIC
            .admit_linked::<true, { DYNAMIC.selection() & !PROPERTY_WORDS }>(&plan)
            .unwrap()
            .missing
            .get("property-words.unlinked")
            .copied()
            .unwrap_or(0)
    };
    let button = r#"button "OK""#;
    let dialog = r#"dialog id="sheet""#;
    for (node, attribute, required) in [
        (button, r#"-exact-control-size="small""#, true),
        ("view", r#"-exact-press-haptic="none""#, true),
        (dialog, r#"navigationDetent="medium""#, !cfg!(exact_native)),
        (dialog, r#"navigationGrabber="hidden""#, !cfg!(exact_native)),
        ("view", "width=44", false),
    ] {
        assert_eq!(
            missing(&format!("{node} {attribute}")),
            missing(node) + usize::from(required),
            "{attribute}"
        );
    }
}

#[test]
fn routed_grabbers_are_portable_and_require_closed_values() {
    let source = r#"routes nav:
  home "/":
    detail "/detail" modal-on-compact
component App:
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationGrabber="hidden":
          text "Content"
"#;
    let plan = contract::compile(source).unwrap();
    let missing = |host, plan: &Plan| DYNAMIC.admit_on(host, plan, |_, _| {}).unwrap().missing;
    let key = "prop.navigationGrabber";
    for host in [
        AdmissionHost::UIKit,
        AdmissionHost::AppKit,
        AdmissionHost::AndroidCanvas,
        AdmissionHost::Gtk,
        AdmissionHost::Portable,
    ] {
        assert!(!missing(host, &plan).contains_key(key));
    }
    let mut seeded = plan.clone();
    let index = plan.strings.iter().position(|s| s == "hidden").unwrap();
    seeded.strings.set(index, "shown");
    assert_eq!(
        missing(AdmissionHost::UIKit, &seeded).get("value.prop.navigationGrabber"),
        Some(&1)
    );
}

#[test]
fn adaptive_panel_reserves_detents_for_the_uikit_sheet() {
    let plan = |mode: &str, heights: &str, role: &str| {
        contract::compile(&format!(
            r#"component App:
  view:
    column:
      button "Open" popovertarget="panel"
      column id="panel" popover="{mode}" {role} {heights} navigationGrabber="visible":
        button "Close" popovertarget="panel" popovertargetaction="hide"
"#
        ))
        .unwrap()
    };
    let supports = |p: &Plan, host| {
        let gaps = DYNAMIC.admit_on(host, p, |_, _| {}).unwrap().missing;
        !gaps
            .keys()
            .any(|k| k.contains("navigationDetent") || k.contains("navigationGrabber"))
    };
    use AdmissionHost::*;
    for mode in ["manual", "auto"] {
        let p = plan(mode, r#"navigationDetent="medium large""#, "");
        assert!(supports(&p, UIKit));
        assert_eq!(supports(&p, Portable), !cfg!(exact_native));
        for host in [AppKit, Gtk, AndroidCanvas] {
            assert!(!supports(&p, host));
        }
        for invalid in [
            "",
            r#"navigationDetent="""#,
            r#"navigationDetent="fit-content""#,
        ] {
            for host in [UIKit, Portable] {
                assert!(!supports(&plan(mode, invalid, ""), host));
            }
        }
        assert!(!supports(
            &plan(mode, r#"navigationDetent="large""#, r#"role="menu""#),
            UIKit
        ));
    }
}

#[test]
fn native_dialog_sheets_admit_closed_heights_and_grabbers() {
    let compile = |node: &str, attrs: &str| {
        contract::compile(&format!(
            "component App\n  view\n    column\n      {node} {attrs}\n        text \"Contents\"\n"
        ))
        .unwrap()
    };
    let inspect = |plan: &Plan, host| DYNAMIC.admit_on(host, plan, |_, _| {}).unwrap().missing;
    let dialog = r#"dialog id="sheet""#;
    let sheet_hosts = [
        AdmissionHost::UIKit,
        AdmissionHost::AppKit,
        AdmissionHost::AndroidCanvas,
    ];
    let mask = |attrs| native_tables::selection_for_native(&compile(dialog, attrs), false);
    let reader = mask(r#"closedby="none""#);
    assert_ne!(mask(""), reader);
    assert_eq!(mask(r#"navigationGrabber="visible""#), reader);
    assert_eq!(mask(r#"navigationDetent="large""#), reader);
    for heights in [
        "",
        "medium",
        "large",
        "medium large",
        "  medium   large  ",
        "fit-content",
        "fit-content large",
        "45% large",
        "20% medium 100%",
        "128.5 300 large",
    ] {
        for grabber in ["auto", "visible", "hidden"] {
            let plan = compile(
                dialog,
                &format!(r#"navigationDetent="{heights}" navigationGrabber="{grabber}""#),
            );
            for host in sheet_hosts {
                let gaps = inspect(&plan, host);
                assert!(gaps.is_empty(), "{heights}/{grabber}: {gaps:?}");
            }
        }
    }
    let attrs = r#"navigationDetent="medium large" navigationGrabber="hidden""#;
    let refused = |plan: &Plan, host| {
        let gaps = inspect(plan, host);
        for key in ["prop.navigationDetent", "prop.navigationGrabber"] {
            assert_eq!(gaps.get(key), Some(&1), "{key}: {gaps:?}");
        }
    };
    refused(&compile(dialog, attrs), AdmissionHost::Portable);
    for node in [
        "column",
        r#"column navigationKey="route""#,
        r#"dialog id="sheet" popover="auto""#,
    ] {
        let plan = compile(node, attrs);
        for host in sheet_hosts {
            refused(&plan, host);
        }
    }
    let alert = contract::compile(&format!(
        r#"component App
  view
    dialog id="alert" role="alertdialog" aria-label="Notice" {attrs}
      text "Complete"
      button commandfor="alert" command="close"
        text "OK"
"#
    ))
    .unwrap();
    let titled_alert = contract::compile(&format!(
        r#"component App
  view
    column
      dialog id="sheet" role="alertdialog" {attrs}
        text "Title"
        text "Contents"
        button "OK" commandfor="sheet" command="close"
"#
    ))
    .unwrap();
    for host in sheet_hosts {
        refused(&alert, host);
        refused(&titled_alert, host);
    }
    let mut branch = contract::compile(
        r#"component App
  state compact = false
  action toggle
    compact = !compact
  view
    column
      button "Toggle" press=toggle
      dialog id="sheet" navigationDetent=(compact ? "240" : "medium large")
        text "Contents"
"#,
    )
    .unwrap();
    let index = branch.strings.iter().position(|s| s == "240").unwrap();
    branch.strings.set(index, "-1");
    for host in sheet_hosts {
        assert_eq!(
            inspect(&branch, host).get("value.prop.navigationDetent"),
            Some(&1)
        );
    }
    // Seed malformed plan literals after lowering, which also checks authored literals.
    let plan = compile(dialog, attrs);
    let reject = |word: &str, bad: &str, key: &str| {
        let mut seeded = plan.clone();
        let index = plan.strings.iter().position(|s| s == word).unwrap();
        seeded.strings.set(index, bad);
        for host in sheet_hosts {
            let gaps = inspect(&seeded, host);
            assert_eq!(gaps.get(key), Some(&1), "{bad}: {gaps:?}");
        }
    };
    for bad in [
        "medium, large",
        "300px",
        "300pt",
        "large medium",
        "0%",
        "101%",
        "fit-content medium",
    ] {
        reject("medium large", bad, "value.prop.navigationDetent");
    }
    reject("hidden", "shown", "value.prop.navigationGrabber");
}

#[test]
fn an_action_that_nothing_calls_links_no_haptics() {
    for (press, required) in [(" press=go", true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App:\n  action go:\n    haptic(\"success\")\n  view:\n    button \"Go\"{press}\n"
        ))
        .unwrap();
        assert!(any_command(&plan, |name, _| name == "haptic"));
        assert_eq!(haptic_commands_required(&plan), required);
    }
}

#[test]
fn android_open_url_needs_the_command_drain() {
    let compile = |args: &str| {
        contract::compile(&format!(
            "component App:\n  action go:\n    openURL({args})\n  view:\n    button id=\"status\" press=go:\n      text \"Open\"\n"
        )).unwrap()
    };
    let open = compile("\"app-settings:\"");
    let reply = compile("\"https://example.com\", \"status\"");
    assert!(open_url_required(&open) && !open_url_required(&reply));
    for host in [AdmissionHost::AndroidCanvas, AdmissionHost::Portable] {
        for drain in [false, true] {
            let mut links = DYNAMIC;
            links.property_mask |= TEXT_ROOT | IMAGE_ERRORS | ORIENTATIONLOCK;
            if drain {
                links.property_mask |= HOST_COMMANDS;
            }
            let missing =
                |plan: &exact_plan::Plan| links.admit_on(host, plan, |_, _| {}).unwrap().missing;
            let bridge = host == AdmissionHost::AndroidCanvas && support::URL_ROWS;
            assert_eq!(
                missing(&open).contains_key("command.openURL"),
                !(bridge && drain)
            );
            let refused = missing(&reply);
            assert_eq!(refused.contains_key("command.openURL.reply"), bridge);
            assert_eq!(refused.contains_key("command.openURL"), !bridge);
        }
    }
}

#[test]
fn orientationlock_requires_its_own_consumer_and_a_wired_host() {
    let plan = contract::compile(
        "component App\n  view\n    column orientationlock=\"current\"\n      text \"a\"\n",
    )
    .unwrap();
    assert!(orientationlock_required(&plan));
    assert!(!wakelock_required(&plan));
    check_screen_column(PropId::Orientationlock, support::ORIENTATION_ROWS);
    // A reader cannot consume a column the product omitted.
    let without_columns = DYNAMIC
        .with_orientationlock(true)
        .admit_linked::<false, 0>(&plan)
        .unwrap();
    assert!(without_columns.missing.contains_key("prop.orientationlock"));
    for (name, host) in SCREEN_HOSTS {
        for linked in [false, true] {
            let links = DYNAMIC.with_wakelock(!linked).with_orientationlock(linked);
            let admission = links.admit_on(host, &plan, |_, _| {}).unwrap();
            let allowed = linked
                && support::ORIENTATION_ROWS
                && matches!(host, AdmissionHost::UIKit | AdmissionHost::Portable);
            assert_eq!(
                admission.missing.contains_key("prop.orientationlock"),
                !allowed,
                "{name} linked={linked}"
            );
            assert_eq!(links.selection(), DYNAMIC.selection());
        }
    }
}

#[test]
fn seeded_portable_copy_needs_both_the_command_link_and_the_writer() {
    let plan = contract::compile(
        r#"component App:
  action copy:
    copyText("tea")
  view:
    button "Copy" press=copy
"#,
    )
    .unwrap();
    for linked in [false, true] {
        for command in [None, DYNAMIC.clipboard] {
            let links = Links {
                clipboard: command,
                ..DYNAMIC.with_clipboard_writer(linked)
            };
            let checked = links
                .admit_on(AdmissionHost::Portable, &plan, |_, _| {})
                .unwrap();
            assert_eq!(
                checked.missing.contains_key("command.copyText"),
                !(linked && command.is_some()),
                "linked={linked}, command={}",
                command.is_some()
            );
        }
    }
}

#[cfg(feature = "desktop-audio")]
#[test]
fn seeded_desktop_audio_requires_its_own_presenter() {
    let compile = |leaf: &str| {
        contract::compile(&format!(
            r#"component App:
  state paused = true
  action finish:
    paused = true
  action reject(reason: string):
    paused = true
  action clock(seconds: number):
    paused = seconds == 0
  view:
    column:
      {leaf}
"#
        ))
        .unwrap()
    };
    let audio = r#"audio "track" paused=paused ended=finish error=reject"#;
    let links = Links {
        native: Some(&native_tables::NativeTables::DESKTOP_AUDIO),
        ..DYNAMIC
    };
    let admits = |links: Links, leaf: &str| {
        links
            .admit_on(AdmissionHost::Portable, &compile(leaf), |_, _| {})
            .unwrap()
            .missing
            .is_empty()
    };
    assert!(!admits(DYNAMIC, audio));
    assert!(admits(links, audio));
    assert!(admits(links, r#"audio "track""#));
    let movies = Links {
        native: Some(&native_tables::NativeTables::DESKTOP_VIDEO),
        ..DYNAMIC
    };
    assert!(admits(movies, audio));
    let video = audio.replace("audio ", "video ");
    assert!(admits(movies, &video));
    let speed = Links {
        native: Some(&const { native_tables::NativeTables::DESKTOP_VIDEO.with_media_rate(true) }),
        ..DYNAMIC
    };
    let adjustable = Links {
        native: Some(&const { native_tables::NativeTables::DESKTOP_VIDEO.with_media_volume(true) }),
        ..DYNAMIC
    };
    assert!(!admits(speed, r#"button "Go" ratechange=finish"#));
    for leaf in [audio, &video] {
        let quiet = format!("{leaf} volume=0.25 muted=paused");
        assert!(!admits(movies, &quiet));
        assert!(admits(adjustable, &quiet));
        assert!(!admits(adjustable, &format!("{quiet} loop=true")));
        let fast = format!("{leaf} playbackRate=1.5");
        assert!(!admits(adjustable, &fast));
        assert!(admits(speed, &fast));
        let reported = format!("{fast} ratechange=finish");
        assert!(admits(speed, &reported));
        assert!(!admits(adjustable, &reported));
        assert!(!admits(speed, &quiet));
    }
    let timed = Links {
        native: Some(&const { native_tables::NativeTables::DESKTOP_VIDEO.with_media_time(true) }),
        ..DYNAMIC
    };
    let seek = contract::compile(
        r#"component App:
  action jump:
    fastSeek("track", 10)
  view:
    column:
      audio "music" id="track"
      button "Jump" press=jump
"#,
    )
    .unwrap();
    let seeking = Links {
        native: Some(
            &const {
                native_tables::NativeTables::DESKTOP_AUDIO
                    .with_media_time(true)
                    .with_media_seek(true)
            },
        ),
        ..DYNAMIC
    };
    for (presenter, allowed) in [(links, false), (timed, false), (seeking, true)] {
        let checked = presenter
            .admit_on(AdmissionHost::Portable, &seek, |_, _| {})
            .unwrap();
        assert_eq!(checked.missing.contains_key("command.fastSeek"), !allowed);
    }
    for handler in ["timeupdate", "durationchange"] {
        for leaf in [audio, &video] {
            let element = format!("{leaf} {handler}=clock");
            assert!(!admits(movies, &element));
            assert!(!admits(links, &element));
            assert!(admits(timed, &element));
        }
    }
    for option in ["controls=true", "loop=true", "muted=true", "playbackRate=2"] {
        assert!(!admits(movies, &format!("{video} {option}")));
    }
    for leaf in [
        &format!("{audio} controls=true"),
        &format!("{audio} volume=0.5"),
        &format!("{audio} loop=true"),
        r#"video "track""#,
        &audio.replace("audio ", "video "),
        r#"image "plant.png" error=reject"#,
    ] {
        assert!(!admits(links, leaf), "{leaf}");
    }
}

#[test]
fn android_pan_needs_one_drag_owner() {
    let source = r#"component App:
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  view:
    view pan=shift
"#;
    for extra in [
        "",
        r#" gesture="swipe(both, knee=28, commit=56)""#,
        r#" reorderFor="items""#,
        r#" heightDragFor="sheet""#,
        r#" transformDragFor="photo""#,
    ] {
        let plan =
            contract::compile(&source.replace("pan=shift", &format!("pan=shift{extra}"))).unwrap();
        let check = DYNAMIC
            .admit_on(AdmissionHost::AndroidCanvas, &plan, |_, _| {})
            .unwrap();
        if extra.is_empty() {
            assert!(check.missing.is_empty(), "{:?}", check.missing);
            assert_eq!(presentation::resolve(&plan)[0].1.touch, 4);
        } else {
            assert_eq!(
                check.missing.get("handlers.pan-target"),
                Some(&1),
                "{extra}"
            );
        }
    }
}

#[cfg(exact_native)]
#[test]
fn viewport_fit_can_follow_the_top_route_only_with_valid_results() {
    let missing = |yes: &str, no: &str| {
        let plan = contract::compile(&format!(
            r#"routes nav
  contained "/"
  covered "/covered"
component App
  view
    main viewport-fit=(top(nav).name == "covered" ? "{yes}" : "{no}")
      text "Reading"
"#
        ))
        .unwrap();
        DYNAMIC
            .admit_on(AdmissionHost::UIKit, &plan, |_, _| {})
            .unwrap()
            .missing
    };
    for fallback in ["auto", "contain"] {
        let gaps = missing("cover", fallback);
        assert!(gaps.is_empty(), "{gaps:?}");
    }
    for (yes, no) in [("unknown", "auto"), ("cover", "unknown")] {
        assert_eq!(missing(yes, no).get("value.prop.viewportFit"), Some(&1));
    }
}

/// A size can matter to the host when no layout box moves. The node it is mounted at decides
/// that. Each bind gets a plan whose nodes name no binding, so a search of them for a
/// rectangle panics. The plan is searched for datasets once in a mount and never in admission.
#[test]
fn a_mounted_node_decides_whether_its_width_and_height_are_tracked() {
    use crate::native_tables::DATASET_SCANS;
    const STYLES: StyleUnit = StyleUnit {
        bind: Some(|p, b, parse, at| {
            let mut p = p.clone();
            let past_the_end = p.bindings.len() as u32;
            for node in p.nodes.to_mut() {
                node.node_type = NodeType::SvgRect as u8;
                node.bindings.start = past_the_end;
                node.bindings.len = 1;
            }
            bind_painted_style(&p, b, parse, at)
        }),
        ..*DYNAMIC.styles.unwrap()
    };
    let links = Links {
        styles: Some(&STYLES),
        ..DYNAMIC
    };
    let compile = |handle: &str, tall: u32| {
        contract::compile(&format!(
            r#"theme:
  short = "5px"
  tall = "{tall}px"

component App:
  state wide = 10
  action grow:
    wide = 20
  view:
    column testId="root":
      button "Grow" testId="grow" press=grow
      view testId="handle" height=20 {handle}
      svg width=40 height=40 viewBox="0 0 40 40":
        rect testId="rectangle" width=(wide + 1) height=(wide == 10 ? "short" : "tall") fill="red"
      view testId="first" width=(wide + 1) height=(wide + 2)
      view testId="second" width=(wide == 10 ? 3 : 4) height=(wide == 10 ? "short" : "tall")
"#
        ))
        .unwrap()
    };
    let tracked = |session: &Session| {
        ["rectangle", "first", "second"].map(|name| {
            let slot = session.target(name).unwrap();
            let node = session.reader().get(slot).unwrap();
            [StyleId::Width, StyleId::Height].map(|id| {
                node.properties
                    .style_choice(id as u16)
                    .map(|units| units / 64)
            })
        })
    };
    let gesture = "gesture=\"height-drag(min=0,max=300,detents=0 180)\"";
    for (handle, any_height) in [("", false), (gesture, true)] {
        let plan = compile(handle, 6);
        let height = |points| any_height.then_some(points);
        DATASET_SCANS.set(0);
        let admitted = Admitted::<true, { u32::MAX }>::new(&plan, links).unwrap();
        assert_eq!(DATASET_SCANS.get(), 0, "admission");
        let mut session = admitted
            .boot(1, Constraints::new(20480, 40960), "/", 0.)
            .unwrap();
        assert_eq!(DATASET_SCANS.get(), 1, "boot");
        let sizes = |wide: u32, token: u32| {
            [
                [Some(wide + 1), Some(token)],
                [None, height(wide + 2)],
                [None, height(token)],
            ]
        };
        assert_eq!(tracked(&session), sizes(10, 5), "boot, {handle:?}");
        let grow = session.target("grow").unwrap();
        session
            .dispatch(grow, exact_plan::EventKind::Press, None)
            .unwrap();
        assert_eq!(tracked(&session), sizes(20, 6), "turn, {handle:?}");
        let root = session.target("root").unwrap();
        session
            .replace_design_plan(PlanRef::new(compile(handle, 9)), links, &[root])
            .unwrap();
        assert_eq!(tracked(&session), sizes(20, 9), "edit, {handle:?}");
        assert_eq!(DATASET_SCANS.get(), 2, "edit");
    }
}

/// The host draws a rectangle at its size whatever the plan's datasets are, and a product whose
/// sizes all move a layout box binds them without the tracking.
#[test]
fn a_boot_searches_for_datasets_only_with_a_style_that_tracks_a_height() {
    use crate::native_tables::DATASET_SCANS;
    const STYLES: StyleUnit = StyleUnit {
        bind: Some(bind_style),
        ..*DYNAMIC.styles.unwrap()
    };
    let links = Links {
        styles: Some(&STYLES),
        ..DYNAMIC
    };
    let view = "view width=(wide ? 1 : 2) height=(wide ? 3 : 4)";
    let rectangle = "svg width=40 height=40 viewBox=\"0 0 40 40\":
        rect width=(wide ? 1 : 2) height=(wide ? 3 : 4)";
    for (content, links, scans) in [
        (view, DYNAMIC, 1),
        (view, links, 0),
        (rectangle, DYNAMIC, 0),
    ] {
        let compile = |color: &str| {
            contract::compile(&format!(
                r#"theme:
  ink = "{color}"

component App:
  state wide = true
  view:
    column testId="root" color="ink":
      {content}
"#
            ))
            .unwrap()
        };
        let plan = compile("#111111");
        let admitted = Admitted::<true, { u32::MAX }>::new(&plan, links).unwrap();
        DATASET_SCANS.set(0);
        let mut session = admitted
            .boot(1, Constraints::new(20480, 40960), "/", 0.)
            .unwrap();
        assert_eq!(DATASET_SCANS.get(), scans, "boot, {content}");
        let root = session.target("root").unwrap();
        session
            .replace_design_plan(PlanRef::new(compile("#222222")), links, &[root])
            .unwrap();
        assert_eq!(DATASET_SCANS.get(), 2 * scans, "edit, {content}");
    }
}

#[test]
fn appkit_wheel_events_require_native_rows_in_products() {
    let lookup = DYNAMIC.target_lookup::<UNREAD_ROWS>(AdmissionHost::AppKit);
    for key in APPKIT_WHEEL_KEYS.split_whitespace() {
        assert_eq!(
            lookup(key).is_some(),
            cfg!(any(not(exact_core_product), exact_native)),
            "{key}"
        );
    }
}

#[test]
fn android_controls_cannot_present_motion_on_an_overlay() {
    for (node, leaf) in [("view", true), (r#"input aria-label="Title""#, false)] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    {node} rotate=\"30deg\" -exact-layout-transition=\"1s linear\"\n"
        ))
        .unwrap();
        for controls in [0, CONTROLS] {
            let mut links = DYNAMIC;
            links.property_mask |= controls;
            let report = links
                .admit_on(AdmissionHost::AndroidCanvas, &plan, |_, _| {})
                .unwrap();
            for key in [
                "value.style.rotate",
                "value.style.rotate_axis",
                "value.style.layout_transition",
            ] {
                assert_eq!(
                    report.missing.contains_key(key),
                    !leaf,
                    "{node} {controls} {key}"
                );
            }
        }
    }
}

#[cfg(any(not(exact_core_product), exact_vectors))]
#[test]
fn android_bakes_only_literal_transforms_inside_an_svg() {
    let plan = contract::compile(
        r#"component App:
  state matrix = "scale(2)"
  view:
    svg width=24 height=24 transform="scale(2)":
      g transform="scale(2)":
        path transform="skewX(20)" d="M0 0L4 4"
        rect width=2 height=2 transform=matrix
"#,
    )
    .unwrap();
    for controls in [0, CONTROLS] {
        let mut sites = Vec::new();
        let mut links = DYNAMIC;
        links.property_mask |= controls;
        let report = links
            .admit_on(AdmissionHost::AndroidCanvas, &plan, |site, key| {
                if let (AdmissionSite::NodeBinding(node, _), "value.style.transform") = (site, key)
                {
                    sites.push(node.0);
                }
            })
            .unwrap();
        assert_eq!(report.used["style.transform"], 4);
        assert!(!report.missing.contains_key("style.transform"));
        assert_eq!(report.missing["value.style.transform"], 2);
        assert_eq!(sites, [0, 3]);
    }
}

#[test]
fn page_target_needs_a_declared_platform_and_a_matching_provider() {
    let source = r#"type Facts = { platform: string }
component App:
  resource page = exactPage() as shape Facts
  view:
    text "Ready"
"#;
    let mut plan = contract::compile(source).unwrap();
    plan.bind_page_target(exact_plan::page::HOST_PLATFORM)
        .unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(plan.page_platform(), Some(std::env::consts::OS));
    assert_eq!(DYNAMIC.admit(&plan).unwrap().used["table.page_targets"], 1);
    let mut foreign = contract::compile(source).unwrap();
    let target = if cfg!(target_os = "android") {
        "ios"
    } else {
        "android"
    };
    foreign.bind_page_target(target).unwrap();
    assert_eq!(DYNAMIC.admit(&foreign).is_err(), cfg!(exact_core_product));
    let links = Links {
        data: Some(SOURCES),
        ..DYNAMIC
    };
    assert_eq!(links.admit(&plan).unwrap().missing["table.page_targets"], 1);

    let mut builder = PlanBuilder::from_plan(
        contract::compile(&source.replace("platform: string", "onLine: bool")).unwrap(),
    );
    let platform = builder.str("android");
    let mut stray = builder.finish().unwrap();
    stray
        .page_targets
        .push(exact_plan::PageTargetsRow { platform });
    assert!(matches!(
        Plan::decode(&stray.encode()),
        Err(exact_plan::PlanError::BadReference {
            table: "page_targets",
            ..
        })
    ));
}

#[test]
fn a_portable_page_refuses_an_incompatible_target_before_binding() {
    let mut plan = contract::compile(
        r#"enum Browser = *"web" | "ios"
type Facts = { platform: Browser }
component App:
  resource page = exactPage() as shape Facts
  view:
    text page.platform
"#,
    )
    .unwrap();
    let bytes = plan.encode();
    assert!(plan.bind_page_target("android").is_err());
    assert_eq!(bytes, plan.encode());
    assert!(
        PlanInput::decode::<{ exact_plan::table_id::BASE_MASK }>(&bytes)
            .unwrap()
            .for_page_target("android")
            .is_err()
    );
}
