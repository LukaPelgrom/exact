#[test]
fn uikit_blurs_standalone_text_and_refuses_other_filter_surfaces() {
    let source = "component App:\n  state active = true\n  view:\n    text \"a\" filter=(active ? \"blur(2px)\" : \"none\")\n";
    let emit = |src: &str| {
        exact_core_link::emit_uikit(&contract::compile(src).unwrap(), false, false, true, false)
    };
    let plan = contract::compile(source).unwrap();
    assert!(exact_core_link::plan_uses_foreground_blur(&plan));
    for quiet in [
        r#""none""#,
        r#""blur(0px)""#,
        r#""""#,
        r#"(active ? "none" : "unset")"#,
        r#"(active ? "none" : "blur(0px)")"#,
    ] {
        let quiet = contract::compile(&source.replace(r#"(active ? "blur(2px)" : "none")"#, quiet))
            .unwrap();
        assert!(!exact_core_link::plan_uses_foreground_blur(&quiet));
        let product = exact_core_link::emit_uikit(&quiet, false, false, false, false).unwrap();
        assert!(product.contains("filter_checks"));
    }
    assert!(emit(source).unwrap().contains("PaintOp::foreground_blur("));
    for transform in [
        r#"rotate="90deg""#,
        r#"scale=1.4"#,
        r#"translate="12px 4px""#,
        r#"scale=1.4 transform-origin="left top""#,
        r#"translate="12px 4px" transition="translate 200ms linear""#,
        r#"-exact-layout-transition="250ms ease-in-out""#,
    ] {
        let transformed = source.replace(" filter=", &format!(" {transform} filter="));
        assert!(
            emit(&transformed)
                .unwrap_or_else(|e| panic!("{transform}: {e}"))
                .contains("PaintOp::foreground_blur("),
            "{transform}"
        );
    }
    for refused in [
        source.replace("blur(2px)", "brightness(2)"),
        source.replace("blur(2px)", "blur(65px)"),
        source.replace("text \"a\"", "column"),
        source.replace("text \"a\"", "text \"a\" background-color=\"#ff0000\""),
    ] {
        assert!(emit(&refused).is_err(), "{refused}");
    }
    assert!(exact_core_link::emit_appkit(
        &contract::compile(source).unwrap(),
        false,
        false,
        true,
        false
    )
    .is_err());
}

#[test]
fn a_product_checks_filter_surfaces_only_with_styles_or_host_controls() {
    use exact_core_plan::{native_tables::NativeTables, StyleColumn, CONTROLS};

    let plan = contract::compile(
        "component App:\n  view:\n    view filter=\"blur(2px)\":\n      text \"Child\"\n",
    )
    .unwrap();
    let mut links = exact_core_link::dynamic(StyleColumn::Ios);
    links.native = Some(&NativeTables::UIKIT_TEST);
    links.property_mask &= !CONTROLS;
    let styled = links.admit(&plan).unwrap().missing;
    links.property_mask |= CONTROLS;
    let plain = links.admit_linked::<false, 0>(&plan).unwrap().missing;
    let controls = links
        .admit_linked::<false, CONTROLS>(&plan)
        .unwrap()
        .missing;
    let filter = exact_core_link::FILTER_VALUE;
    assert_eq!(controls.get(filter), Some(&1), "{controls:?}");
    assert_eq!(styled.get(filter), Some(&1), "{styled:?}");
    assert_eq!(plain.get("style.unlinked"), Some(&1), "{plain:?}");
    assert!(!plain.contains_key(filter), "{plain:?}");

    links.styles = None;
    let stripped = links
        .admit_linked::<false, CONTROLS>(&plan)
        .unwrap()
        .missing;
    assert_eq!(stripped.get("paint.unlinked"), Some(&1), "{stripped:?}");
}

#[test]
fn a_style_reader_without_filters_cannot_mount_a_literal_blur() {
    use exact_core_plan::{native_tables::NativeTables, paint, StyleUnit};

    let source = "component App:\n  view:\n    text \"Lake\" filter=\"blur(2px)\"\n";
    let plan = contract::compile(source).unwrap();
    let mut links = exact_core_link::ios_target();
    links.native = Some(&NativeTables::UIKIT_TEST);
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    links.styles = Some(
        &const {
            StyleUnit {
                paint: Some(&paint::BOUND),
                ..*exact_core_link::ios_target().styles.unwrap()
            }
        },
    );
    let gaps = links.admit(&plan).unwrap().missing;
    assert_eq!(gaps.get("paint.unlinked"), Some(&1), "{gaps:?}");
    let emit = |source: &str| {
        let plan = contract::compile(source).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap()
    };
    assert!(emit(source).contains("filter_checks::<false, false, false>"));
    let opacity = source.replace(r#"filter="blur(2px)""#, "opacity=0.5");
    assert!(!emit(&opacity).contains("filter_checks"));
}

#[test]
fn a_filtered_label_must_stand_alone_at_each_component_mount() {
    use exact_core_plan::{vocab::NodeType, AdmissionSite::NodeBinding};
    use exact_plan::{NodesId, Plan};

    let mut p = contract::compile_at_tier(
        r#"component App:
  state query = " "
  view:
    let cleaned = query.trim()
    column:
      text "Title" filter="blur(1px)"
      button appearance="auto":
        text "Apply"
      input aria-label="Search"
      button appearance="none":
        text "Custom"
      Panel(query=cleaned):
        text "Lake" filter=(cleaned.isEmpty() ? "none" : "blur(2px)")
      Panel(query=""):
        text "Peak" filter="blur(2px)"
component Panel(query: string):
  slot
  view:
    column:
      text "Shared" filter=(query.trim().isEmpty() ? "none" : "blur(2px)")
      children
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let sibling = p.component_use_frames[1].slot_arm.unwrap();
    for kind in [
        NodeType::View,
        NodeType::Pressable,
        NodeType::Control,
        NodeType::Text,
        NodeType::TextInput,
    ] {
        let parent = p
            .nodes
            .iter()
            .position(|n| n.node_type == kind as u8)
            .unwrap();
        p.component_uses[0].parent = Some(NodesId(parent as u32));
        let plan = Plan::decode(&p.encode()).unwrap();
        let mut gaps = exact_core_link::ProductGaps::default();
        let admission = exact_core_link::admit_ios_with_sites(&plan, false, false, &mut gaps);
        let product = exact_core_link::emit_uikit(&plan, false, false, true, false);
        if matches!(kind, NodeType::View | NodeType::Pressable) {
            admission.unwrap();
            assert!(product
                .unwrap()
                .contains("filter_checks::<true, true, false>"));
            continue;
        }

        assert!(admission.is_err() && product.is_err(), "{kind:?}");
        // The shared label and the first fill move together. A filtered parent
        // also loses its own leaf status when it gains the component.
        let expected = 2 + usize::from(kind == NodeType::Text);
        assert_eq!(gaps.paint.len(), expected, "{kind:?} {:?}", gaps.paint);
        for (key, site) in gaps.paint {
            assert_eq!(key, exact_core_link::FILTER_VALUE);
            assert!(matches!(site, NodeBinding(n, _) if plan.node(n).arm != Some(sibling)));
        }
    }
}

#[test]
fn blur_guards_choose_only_supported_filter_literals() {
    let source = r#"component App:
  state query = " "
  view:
    text "Lake" filter=(query.trim().isEmpty() ? "none" : "blur(64px)")
"#;
    let emit = |src: &str| {
        let plan = contract::compile(src).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false)
    };
    for guard in [
        "query.isEmpty()",
        r#"query.trim() == """#,
        "query.trim().isEmpty()",
    ] {
        let links = emit(&source.replace("query.trim().isEmpty()", guard)).unwrap();
        assert_eq!(links.matches("PaintOp::foreground_blur(").count(), 2);
    }
    for refused in [
        r#"component App:
  state query = "none"
  action edit(next: string):
    query = next
  view:
    column:
      input type="text" aria-label="Filter" value=query input=edit
      text "Lake" filter=query
"#
        .to_owned(),
        source.replace(r#""blur(64px)""#, "query.trim()"),
        source.replace("query.trim().isEmpty()", r#"query.includes("a")"#),
        source.replace("blur(64px)", "blur(65px)"),
        source.replace("blur(64px)", "brightness(2)"),
        source
            .replace("none", "blur(65px)")
            .replace("blur(64px)", "blur(65px)"),
    ] {
        let p = contract::compile(&refused).unwrap();
        assert!(exact_core_link::admit_ios(&p, false).is_err(), "{refused}");
        assert!(
            exact_core_link::emit_uikit(&p, false, false, true, false).is_err(),
            "{refused}"
        );
    }
    for value in ["none", "blur(0px)", "blur(64px)"] {
        let same = source.replace("blur(64px)", value).replace("none", value);
        assert_eq!(
            emit(&same)
                .unwrap()
                .matches("PaintOp::foreground_blur(")
                .count(),
            1
        );
    }
    let derived = source
        .replace(
            "  view:",
            r#"  derive effect = query.trim().isEmpty() ? "none" : "none"
  view:"#,
        )
        .replace(
            r#"query.trim().isEmpty() ? "none" : "blur(64px)""#,
            r#"query == "" ? effect : "none""#,
        );
    assert!(emit(&derived).unwrap().contains("style_in_scope"));
}

#[test]
fn ios_preflight_reports_open_and_invalid_filters_together() {
    let p = contract::compile(
        r#"component App:
  state query = "Lake"
  state x = 1
  view:
    column:
      text "Peak" filter=(query.trim().isEmpty() ? "none" : "blur(65px)")
      text "Lake" filter=(query.trim().isEmpty() ? "none" : query.trim()) opacity=(x / 2)
"#,
    )
    .unwrap();
    for account in [false, true] {
        let mut gaps = exact_core_link::ProductGaps::default();
        let err = exact_core_link::admit_ios_with_sites(&p, false, account, &mut gaps).unwrap_err();
        assert!(gaps.other.is_empty());
        let sites = gaps.paint;
        assert!(err.contains("paint reader for filter"), "{err}");
        assert_eq!(sites.len(), 2, "{sites:?}");
        assert_ne!(sites[0], sites[1]);
        let sites: Vec<_> = sites
            .into_iter()
            .map(|(key, site)| {
                assert_eq!(key, "style-binding.computed");
                site
            })
            .collect();
        assert_eq!(
            exact_core_link::uikit_filter_repair(&p, 2, &sites).as_deref(),
            Some(exact_core_link::UIKIT_FILTER_REPAIR)
        );
        assert!(exact_core_link::uikit_filter_repair(&p, 2, &sites[..1]).is_none());
        assert!(exact_core_link::uikit_filter_repair(&p, 0, &sites[..0]).is_none());
    }
}

#[test]
fn a_filter_refusal_preserves_other_missing_paint_readers() {
    let p = contract::compile(
        r#"component App:
  state query = "none"
  state x = 1
  view:
    column:
      text "Lake" filter=(query.trim())
      text "Peak" color-scheme=(query.trim()) opacity=(x / 2)
      view background-image=(query == "day" ? "radial-gradient(red, green)" : "none")
      text "Sky" color-scheme=(query == "day" ? "light" : "dark")
"#,
    )
    .unwrap();
    let mut gaps = exact_core_link::ProductGaps::default();
    let err = exact_core_link::admit_ios_with_sites(&p, false, false, &mut gaps).unwrap_err();
    assert!(gaps.other.is_empty());
    let sites = gaps.paint;
    assert!(
        err.contains("paint reader for background-image, color-scheme, filter."),
        "{err}"
    );
    assert_eq!(sites.len(), 3, "{sites:?}");
    let sites = sites.iter().map(|(_, site)| site);
    assert!(exact_core_link::uikit_filter_repair(&p, 3, sites).is_none());
}

#[test]
fn recovered_paint_refusals_match_the_uikit_emitter() {
    let p = contract::compile(
        r#"component App:
  state query = "none"
  state x = 1
  view:
    column:
      text "Lake" filter="none"
      text "Peak" color-scheme=(query.trim()) opacity=(x / 2)
      view background-image=(query.trim())
      text "Sky" color-scheme=(query == "day" ? "light" : "dark")
      view width=12 height=12 rotate="2deg"
"#,
    )
    .unwrap();
    let mut emitted = exact_core_link::ProductGaps::default();
    let error = exact_core_link::emit_apple_with_sites(
        &p,
        false,
        false,
        exact_core_plan::AdmissionHost::UIKit,
        Some(true),
        false,
        &mut emitted,
    )
    .unwrap_err();
    assert!(emitted.other.is_empty());
    assert_eq!(emitted.paint.len(), 2, "{error}: {:?}", emitted.paint);
    let recovered =
        exact_core_link::unlinked_uikit_paint(&p, &Default::default()).collect::<Vec<_>>();
    assert_eq!(recovered, emitted.paint);
}

#[test]
fn a_filter_without_calls_checks_its_inputs_before_linking() {
    use exact_plan::Plan;

    let check = |p: &Plan, valid| {
        let p = Plan::decode(&p.encode()).unwrap();
        let admission = exact_core_link::admit_ios(&p, false);
        let product = exact_core_link::emit_uikit(&p, false, false, true, false);
        if valid {
            admission.unwrap();
            let product = product.unwrap();
            assert!(!product.contains("style_in_scope"));
            assert_eq!(exact_core_plan::guard_calls(&p), 0);
        } else {
            assert!(admission.is_err_and(|message| message.contains("filter")));
            assert!(product.is_err());
        }
    };

    let mut rows = contract::compile(
        r#"component App:
  state names = ["Lake"]
  state wrong = 2
  view:
    column:
      for name, i in names key=i:
        text "Lake" filter=(i == 0 ? "none" : "blur(2px)")
"#,
    )
    .unwrap();
    check(&rows, true);
    rows.regions[0].subject = rows.slots[1].init;
    check(&rows, false);

    let mut caller = contract::compile_at_tier(
        r#"component App:
  state show = false
  state invalid = [2]
  view:
    column:
      Panel(items=["Lake"])
      if show:
        Panel(items=["Peak"])
component Panel(items: string[]):
  view:
    column:
      for name, i in items key=i:
        text name filter=(i > 0 ? "none" : "blur(2px)")
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    check(&caller, true);
    let hidden = caller
        .component_uses
        .iter()
        .find(|u| u.arm.is_some())
        .unwrap();
    caller.args[hidden.args.start as usize].expr = caller.slots[1].init;
    check(&caller, false);

    let mut named = contract::compile(
        r#"component App:
  state query = ""
  derive empty = query == ""
  view:
    text "Lake" filter=(empty ? "none" : "blur(2px)")
"#,
    )
    .unwrap();
    check(&named, true);
    named.slots[0].late = true;
    check(&named, false);
}

#[test]
fn a_settled_input_chain_does_not_nest_the_filter_choice() {
    for count in [31, 32, 128] {
        let mut source = String::from(
            "component App:\n  state offset = 2\n  state wrong = true\n  derive d0 = offset\n",
        );
        for n in 1..count {
            source.push_str(&format!("  derive d{n} = d{}\n", n - 1));
        }
        source.push_str(&format!(
            "  view:\n    text \"Lake\" filter=(d{} > 0 ? \"none\" : \"blur(2px)\")\n",
            count - 1
        ));
        let mut p = contract::compile(&source).unwrap();
        let emit = |p: &exact_plan::Plan| {
            let p = exact_plan::Plan::decode(&p.encode()).unwrap();
            exact_core_link::emit_uikit(&p, false, false, true, false)
        };
        assert!(!emit(&p).unwrap().contains("style_in_scope"));
        p.derives[0].body = p.slots[1].init;
        assert!(emit(&p).is_err());
    }
}

#[test]
fn an_arithmetic_filter_without_calls_keeps_its_paint_table() {
    let plan = contract::compile(
        r#"component App:
  state offset = 2
  view:
    text "Lake" filter=(offset + 1 > 2 ? "none" : "blur(2px)")
"#,
    )
    .unwrap();
    let product = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    assert!(!product.contains("style_in_scope"));
    assert_eq!(exact_core_plan::guard_calls(&plan), 0);
}

#[test]
fn an_unrelated_display_condition_does_not_select_a_filter_reader() {
    let source = r#"component App:
  state query = " "
  view:
    column display=(query.trim().isEmpty() ? "flex" : "none"):
      text "Lake" filter=(query == " " ? "none" : "blur(4px)")
"#;
    let emit = |src: &str| {
        let plan = contract::compile(src).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false)
    };
    let links = emit(source).unwrap();
    assert!(links.contains("display_in_scope::<false>"));
    assert!(!links.contains("style_in_scope"));
    let opacity = source.replace(
        r#"filter=(query == " " ? "none" : "blur(4px)")"#,
        r#"opacity=(query == " " ? 0.5 : 1)"#,
    );
    assert!(!emit(&opacity).unwrap().contains("filter_checks"));
    let calls = source.replace(r#"query == " ""#, "query.trim().isEmpty()");
    let both = emit(&calls).unwrap();
    assert!(both.contains("style_in_scope::<false, true, 0>"));
    assert!(both.contains("filter_checks::<false, true, false>"));
    let equal = source
        .replace(r#"query == " ""#, "1 + 1 == 2")
        .replace("blur(4px)", "none");
    assert!(!emit(&equal).unwrap().contains("style_in_scope"));
}

#[test]
fn a_direct_row_reader_counts_subject_and_label_calls_separately() {
    let aliases = |prefix: &str, first: &str, indent: &str| {
        let mut chain = format!("{indent}let {prefix}0 = {first}\n");
        for i in 1..40 {
            chain.push_str(&format!("{indent}let {prefix}{i} = {prefix}{}\n", i - 1));
        }
        chain
    };
    let lists = aliases("list", "places", "      ");
    let labels = aliases("label", "place", "        ");
    let source = format!(
        r#"component App:
  state places = ["Lake"]
  view:
    column:
{lists}      for place in list39 key=place:
{labels}        text place filter=(label39.trim().isEmpty() ? "none" : "blur(2px)")
"#
    );
    let plan = contract::compile(&source).unwrap();
    let links = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    assert!(links.contains("style_in_scope::<false, false, 1>"));
}

#[test]
fn a_blur_selects_only_the_row_inputs_its_condition_reads() {
    use exact_core_plan::{native_tables::NativeTables, style_in_scope, StyleColumn, StyleUnit};

    let source = r#"component App:
  state query = " "
  state places = ["Lake"]
  view:
    column:
      text "Lake" filter=(query.trim().isEmpty() ? "none" : "blur(2px)")
"#;
    let emit = |src: &str| {
        let p = contract::compile(src).unwrap();
        exact_core_link::emit_uikit(&p, false, false, true, false).unwrap()
    };
    assert!(emit(source).contains("style_in_scope::<false, false, 0>"));
    let factored = source.replace("query.trim().isEmpty()", "empty").replace(
        "      text",
        "      let empty = query.trim().isEmpty()\n      text",
    );
    let settled = source.replace("query.trim().isEmpty()", "empty").replace(
        "  view:",
        "  derive blank = query.trim().isEmpty()\n  derive empty = blank\n  view:",
    );
    let counted = settled
        .replace("  state places", "  state count = 2\n  state places")
        .replace("empty ?", "empty && count + 1 > 2 ?");
    assert!(emit(&counted).contains("style_in_scope::<false, false, 0>"));
    let mut direct = exact_core_link::ios_target();
    direct.native = Some(&NativeTables::UIKIT_TEST);
    direct.styles = Some(
        &const {
            StyleUnit {
                paint: Some(
                    &exact_core_plan::paint::bound_with::<{ exact_core_plan::GUARD_CALLS }>()
                        .filter_checks::<false, true, false>(),
                ),
                ..*exact_core_link::ios_target().styles.unwrap()
            }
        },
    );
    let gaps = |src| {
        direct
            .admit(&contract::compile(src).unwrap())
            .unwrap()
            .missing
    };
    assert!(gaps(source).is_empty());
    for condition in [&factored, &settled] {
        assert_eq!(gaps(condition).get("style-binding.computed"), Some(&1));
        for value in ["none", "blur(2px)"] {
            let generated = emit(&condition.replace("blur(2px)", value));
            assert!(generated.contains("style_in_scope::<false, false, 0>"));
            assert!(generated.contains("filter_checks::<false, true, true>"));
        }
        let simple = condition.replace("query.trim().isEmpty()", r#"query == """#);
        assert!(!emit(&simple).contains("style_in_scope"));
    }
    let unrelated = format!(
        r#"{source}      if true:
        text "Peak" filter="blur(3px)"
      for place in places key=place:
        text place display=(place.trim().isEmpty() ? "none" : "flex")
"#
    );
    let generated = emit(&unrelated);
    assert!(generated.contains("style_in_scope::<false, true, 0>"));
    let mut links = exact_core_link::dynamic(StyleColumn::Ios);
    links.native = Some(&NativeTables::UIKIT_TEST);
    links.styles = Some(
        &const {
            StyleUnit {
                display_scope: Some(style_in_scope::<false, true, 0>),
                ..*exact_core_link::dynamic(StyleColumn::Ios).styles.unwrap()
            }
        },
    );
    let missing = |source| {
        links
            .admit(&contract::compile(source).unwrap())
            .unwrap()
            .missing
    };
    assert!(missing(&unrelated).is_empty());
    let conditional = unrelated.replace(
        r#"filter="blur(3px)""#,
        r#"filter=(query.trim().isEmpty() ? "none" : "blur(3px)")"#,
    );
    assert!(missing(&conditional).is_empty());
    assert!(emit(&conditional).contains("style_in_scope::<false, true, 0>"));
    let keyed = source
        .replace(
            "      text",
            "      for place, i in places key=place:\n        text",
        )
        .replace("query.trim()", "i == 0 && query.trim()");
    let item = keyed.replace("i == 0 && query.trim()", "place.trim()");
    let sliced = keyed.replace("in places key", "in places.slice(0, 1) key");
    let offset = keyed
        .replace(
            "  view:",
            "  derive empty = query.trim().isEmpty()\n  view:",
        )
        .replace("i == 0 && query.trim().isEmpty()", "empty && i + 1 > 2");
    for direct in [&keyed, &item, &offset] {
        assert!(emit(direct).contains("style_in_scope::<false, false, 1>"));
        assert_eq!(missing(direct).get("style-binding.computed"), Some(&1));
    }
    assert!(emit(&sliced).contains("style_in_scope::<false, false, 2>"));
    let shared = keyed.replace("i == 0 && ", "");
    assert!(missing(&shared).is_empty());
    assert!(emit(&shared).contains("::style_in_scope::<false, false, 0>"));

    links.styles = Some(
        &const {
            StyleUnit {
                display_scope: Some(style_in_scope::<false, false, 1>),
                ..*exact_core_link::dynamic(StyleColumn::Ios).styles.unwrap()
            }
        },
    );
    let missing = |p: &exact_plan::Plan| links.admit(p).unwrap().missing;
    for direct in [&keyed, &item, &offset] {
        assert!(missing(&contract::compile(direct).unwrap()).is_empty());
    }
    let mut wrong = contract::compile(&keyed).unwrap();
    let subject = wrong.regions[0].subject;
    assert_eq!(wrong.str(wrong.slots[0].name), "query");
    assert_eq!(
        wrong.code_at(subject)[0],
        exact_plan::Opcode::LoadSlot as u8
    );
    wrong.code.to_mut()[subject.offset as usize + 1] = 0;
    let wrong = exact_plan::Plan::decode(&wrong.encode()).unwrap();
    for invalid in [wrong, contract::compile(&sliced).unwrap()] {
        assert_eq!(missing(&invalid).get("style-binding.computed"), Some(&1));
    }
}

#[test]
fn a_computed_row_source_does_not_relax_a_sibling_filter_guard() {
    let source = r#"component App:
  state query = " "
  state names = ["Lake"]
  resource item = get() as shape bool
  derive empty = query.trim().isEmpty()
  derive effect = item ? "none" : "blur(2px)"
  view:
    column:
      text "Peak" filter=(empty ? "none" : "blur(2px)")
"#;
    let sibling = r#"      for name, i in names.slice(0, 1) key=i:
        text name filter=(i > 0 && query.trim().isEmpty() ? "none" : "blur(2px)")
"#;
    for suffix in ["", sibling] {
        let app = format!("{source}{suffix}");
        let emit = |src: &str| {
            let plan = contract::compile(src).unwrap();
            exact_core_link::emit_uikit(&plan, false, false, true, false)
        };
        let control = emit(&app).unwrap();
        let rows = if suffix.is_empty() { 0 } else { 2 };
        assert!(control.contains(&format!("style_in_scope::<false, false, {rows}>")));
        for invalid in [
            app.replace("empty ?", "empty && pending(item) ?"),
            app.replace(r#"(empty ? "none" : "blur(2px)")"#, "effect"),
        ] {
            assert!(emit(&invalid).unwrap_err().contains("filter"), "{invalid}");
        }
    }
}

#[test]
fn a_filter_can_read_a_scalar_computed_from_a_list() {
    let source = r#"component App:
  state names = ["Lake"]
  state shown = true
  derive value = names.isEmpty()
  view:
    text "Lake" filter=(value ? "none" : "blur(2px)")
"#;
    let emit = |src: &str| {
        let p = contract::compile(src).unwrap();
        exact_core_link::emit_uikit(&p, false, false, true, false)
    };
    for (expr, test) in [
        ("names.isEmpty()", "value"),
        ("names.length", "value == 0"),
        ("names.length", "value + 1 > 2"),
        (r#"names.join(",")"#, r#"value == """#),
        (r#"names.join(",")"#, r#"(shown ? value : "") == """#),
    ] {
        let app = source
            .replace("names.isEmpty()", expr)
            .replace("value ?", &format!("{test} ?"));
        let generated = emit(&app).unwrap();
        assert!(generated.contains("style_in_scope::<false, false, 2>"));
    }
    assert!(emit(&source.replace("value ?", "names.length + 1 > 2 ?")).is_err());
    let choice = r#"names.isEmpty() ? "none" : "blur(2px)""#;
    let effect = source
        .replace("names.isEmpty()", choice)
        .replace(r#"(value ? "none" : "blur(2px)")"#, "value");
    assert!(emit(&effect).is_err());
    assert!(emit(&effect.replace("filter=value", r#"filter=(true ? value : "none")"#)).is_err());
}

#[test]
fn a_component_can_construct_a_blur_input_without_a_loop() {
    let source = r#"type Entry = { name: string }
component App:
  state query = "Lake"
  state row = Entry(name=query)
  view:
    column:
      Panel(value=row)
      Panel(value=Entry(name=query))
component Panel(value: Entry):
  view:
    text "Lake" filter=(value.name.trim().isEmpty() ? "none" : "blur(2px)")
"#;
    let emit = |src: &str| {
        let p = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
        exact_core_link::emit_uikit(&p, false, false, true, false).unwrap()
    };
    assert!(emit(source).contains("style_in_scope::<true, false, 2>"));
    let direct = source.replace("value=Entry(name=query)", "value=row");
    assert!(emit(&direct).contains("style_in_scope::<true, false, 0>"));
}

#[test]
fn a_blur_reads_the_row_supplied_by_any_component_caller() {
    let source = r#"component App:
  state query = " "
  state places = ["Lake"]
  view:
    column:
      Panel(value=query)
      for place in places key=place:
        Panel(value=place)
component Panel(value: string):
  state local = value
  view:
    text "Lake" filter=(local.trim().isEmpty() ? "none" : "blur(4px)")
"#;
    let links = |source| {
        let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap()
    };
    assert!(links(source).contains("style_in_scope::<true, false, 1>"));
    let shared = source.replace("value=place", "value=query");
    assert!(links(&shared).contains("style_in_scope::<true, false, 0>"));
}

#[test]
fn a_blur_guard_reads_a_component_slot_only_with_its_frame_reader() {
    use exact_core_plan::{style_in_scope, StyleColumn, StyleUnit};
    use exact_plan::{Code, Opcode, Plan};

    let plan = contract::compile_at_tier(
        r#"component App:
  view:
    column:
      Panel()
      Panel()
component Panel:
  state query = "Lake"
  view:
    text "Lake" filter=(query.trim().isEmpty() ? "none" : "blur(4px)")
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert!(plan.slots[0].owner.is_some());
    let generated = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    assert!(generated.contains("style_in_scope::<true, false, 0>"));
    let mut links = exact_core_link::dynamic(StyleColumn::Ios);
    links.native = Some(&exact_core_plan::native_tables::NativeTables::UIKIT_TEST);
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    // Neither caller supplies a list item for the local query's initializer.
    let mut orphan = plan.clone();
    let init = [Opcode::LoadItem as u8, 0, 0, Opcode::Return as u8];
    orphan.slots[0].init = Code {
        offset: orphan.code.len() as u32,
        len: init.len() as u32,
    };
    orphan.code.to_mut().extend_from_slice(&init);
    let orphan = Plan::decode(&orphan.encode()).unwrap();
    let refusal = exact_core_plan::boot_selected(&orphan, 7, Default::default(), "/", 0., links)
        .err()
        .unwrap();
    assert!(refusal.contains("style-binding.computed"), "{refusal}");
    assert!(exact_core_link::emit_uikit(&orphan, false, false, true, false).is_err());

    const COMPONENT: StyleUnit = StyleUnit {
        display_scope: Some(style_in_scope::<true, false, 0>),
        ..*exact_core_link::dynamic(StyleColumn::Ios).styles.unwrap()
    };
    links.styles = Some(&COMPONENT);
    assert!(links.admit(&plan).unwrap().missing.is_empty());
    const NO_COMPONENTS: StyleUnit = StyleUnit {
        display_scope: Some(style_in_scope::<false, false, 0>),
        ..COMPONENT
    };
    links.styles = Some(&NO_COMPONENTS);
    let gaps = links.admit(&plan).unwrap().missing;
    assert_eq!(gaps.get("style-binding.computed"), Some(&1), "{gaps:?}");
}

#[test]
fn dynamic_sessions_can_evaluate_blur_conditions_outside_the_text_reader() {
    use exact_core_plan::{native_tables::NativeTables, StyleColumn};

    for guard in [
        r#"query.includes("a")"#,
        "names.isEmpty()",
        r#"["Lake"].isEmpty()"#,
        "query.trim().isEmpty() && 1 + 2 == 3",
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state names: string[] = []
  state query = " "
  view:
    text "Lake" filter=({guard} ? "none" : "blur(2px)")
"#
        ))
        .unwrap();
        for mut links in [
            exact_core_link::dynamic(StyleColumn::Ios),
            exact_core_link::dynamic_images(StyleColumn::Ios),
            exact_core_link::development(&plan, StyleColumn::Ios, false),
            exact_core_link::development(&plan, StyleColumn::Web, false),
        ] {
            links.native = Some(&NativeTables::UIKIT_TEST);
            exact_core_plan::boot_selected(&plan, 7, Default::default(), "/", 0., links)
                .unwrap_or_else(|e| panic!("{guard}: {e}"));
        }
        let product = exact_core_link::emit_uikit(&plan, false, false, true, false);
        assert!(product.is_err(), "{guard}");
    }
}

#[test]
fn foreground_blur_preserves_passive_label_styles() {
    let emit = |styles: &str| {
        let source = format!(
            r#"component App:
  view:
    text "Meal" {styles} filter="blur(2px)"
"#
        );
        let plan = contract::compile(&source).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false)
    };
    assert!(emit(r#"user-select="none" outline-style="none""#)
        .unwrap()
        .contains("PaintOp::foreground_blur("));
    assert!(emit(r#"user-select="text""#)
        .unwrap_err()
        .contains("value.style.filter"));
}

#[test]
fn uikit_blurs_a_static_decorative_fill() {
    let emit = |extra: &str| {
        let source = format!(
            r#"component App:
  view:
    column:
      column width=30 height=30 filter="blur(10px)"{extra}
      textarea outline="none" aria-label="Note"
"#
        );
        let plan = contract::compile(&source).unwrap();
        exact_core_link::emit_uikit(&plan, false, false, true, false)
    };
    for extra in [
        "",
        r##" background-color="#ff0000" border-radius=15"##,
        r#" testId="halo" aria-hidden=true"#,
    ] {
        assert!(emit(extra).unwrap().contains("PaintOp::foreground_blur("));
    }
    for extra in [
        ":\n        text \"Child\"",
        " border-width=1",
        " border-top-left-radius=5",
        r#" border-radius="50%""#,
    ] {
        assert!(emit(extra).unwrap_err().contains("value.style.filter"));
    }
}
