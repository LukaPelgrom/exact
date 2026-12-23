use super::{compile, Plan};
use exact_core_plan::{
    guard_calls, presentation::VIEWPORT_GUARD, AdmissionHost, BOUND_STYLE, CONTROLS, GUARD_CALLS,
};
use AdmissionHost::{AndroidCanvas, AppKit, UIKit};

const ARROW: &str = r#"component App:
  state query = " "
  action edit(value: string):
    query = value
  view:
    text "Next" rotate=(query.trim().isEmpty() ? "none" : "90deg")
"#;

#[track_caller]
fn check(plan: &Plan, host: AdmissionHost, accepts: bool) {
    for controls in [0, CONTROLS] {
        let mut links = exact_core_link::DYNAMIC;
        links.property_mask |= controls;
        let gaps = links.admit_on(host, plan, |_, _| {}).unwrap().missing;
        assert_eq!(gaps.is_empty(), accepts, "{controls} {gaps:?}");
        for key in ["value.style.rotate", "value.style.rotate_axis"] {
            assert_eq!(gaps.contains_key(key), !accepts, "{key} {gaps:?}");
        }
    }
}

#[test]
fn rotation_checks_the_viewport_field_and_keeps_angles_closed() {
    use exact_core_link::DYNAMIC;
    use exact_core_plan::{paint, Links, StyleUnit};
    use exact_plan::{bytecode::instructions, Opcode};
    const STATE_ONLY: Links = Links {
        styles: Some(&StyleUnit {
            paint: Some(&paint::BOUND.with_rotation::<true, false>()),
            ..*DYNAMIC.styles.unwrap()
        }),
        ..DYNAMIC
    };
    let source = r#"type Screen = { prefersReducedMotion: bool, width: number }
component App:
  resource screen = exactViewport() as shape Screen
  derive wide = screen.width >= 600
  view:
    text("A", rotate=wide ? "-90deg" : "90deg")
"#;
    let mut plan = compile(source);
    let state = compile(&source.replace("derive wide = screen.width >= 600", "state wide = false"));
    for (input, needs_viewport) in [(&state, false), (&plan, true)] {
        let gaps = STATE_ONLY
            .admit_on(UIKit, input, |_, _| {})
            .unwrap()
            .missing;
        assert_eq!(gaps.contains_key("value.style.rotate"), needs_viewport);
    }
    let body = plan.derives[0].body;
    let field = instructions(plan.code(body))
        .map(Result::unwrap)
        .find(|i| i.op == Opcode::Field)
        .unwrap();
    for host in [UIKit, AndroidCanvas] {
        check(&plan, host, true);
    }
    // The first field is Boolean. The third is outside the viewport record.
    for index in [0, 2] {
        plan.code.to_mut()[body.offset as usize + field.pc + 1] = index;
        check(&plan, UIKit, false);
    }
    let open = compile(&source.replace(r#"wide ? "-90deg" : "90deg""#, "screen.width"));
    check(&open, UIKit, false);
    let request = compile(&source.replace("exactViewport()", "fetchScreen()"));
    check(&request, UIKit, false);
}

#[test]
fn rotation_checks_text_guards_and_both_angles() {
    let source = |guard| ARROW.replace("query.trim().isEmpty()", guard);
    for guard in [
        "query.isEmpty()",
        r#"query.trim() == """#,
        "query.trim().isEmpty()",
    ] {
        let plan = compile(&source(guard));
        for host in [UIKit, AppKit, AndroidCanvas] {
            check(&plan, host, true);
        }
        assert_eq!(guard_calls(&plan), GUARD_CALLS);
        for emit in [exact_core_link::emit_uikit, exact_core_link::emit_appkit] {
            let product = emit(&plan, false, false, true, false).unwrap();
            assert!(product.contains("PaintOp::clear_rotation()"));
            assert!(product.contains("PaintOp::rotation("));
        }
    }
    let direct = compile(&source(r#"query == """#));
    assert_eq!(guard_calls(&direct), 0);
    check(&compile(&source(r#"query + "s" == "s""#)), AppKit, true);
    let tilt = compile(&ARROW.replace("90deg", "y 90deg"));
    check(&tilt, UIKit, true);
    check(&tilt, AppKit, false);
    check(&tilt, AndroidCanvas, false);
}

#[test]
fn rotation_links_only_the_checks_its_guard_needs() {
    let arrow = ARROW.replace(
        "component App:",
        "type Screen = { width: number }\ncomponent App:\n  resource screen = exactViewport() as shape Screen",
    );
    for (input, readers) in [
        (r#"query == """#, 0),
        ("query.trim().isEmpty()", GUARD_CALLS),
        ("screen.width >= 600", VIEWPORT_GUARD),
        (
            "query.isEmpty() && screen.width >= 600",
            GUARD_CALLS | VIEWPORT_GUARD,
        ),
    ] {
        let source = arrow
            .replace("query.trim().isEmpty()", "blank")
            .replace("  view:", &format!("  derive blank = {input}\n  view:"));
        let expected = if readers == 0 {
            "with_rotation::<true, false>()".to_owned()
        } else {
            format!("rotation_checks::<{}, false>()", BOUND_STYLE | readers)
        };
        for other in ["", r#" display=(query.isEmpty() ? "none" : "flex")"#] {
            let plan = compile(&format!("{}{other}\n", source.trim_end()));
            let product = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
            assert!(product.contains(&expected), "{input} {other}");
            let mac = exact_core_link::emit_appkit(&plan, false, false, true, false).unwrap();
            assert!(
                mac.contains("with_rotation::<true, false>()"),
                "{input} {other}"
            );
        }
    }
}

#[test]
fn rotation_checks_the_guard_inside_a_derived_angle() {
    let mut plan = compile(
        r#"component App:
  state query = " "
  derive angle = query.trim().isEmpty() ? "none" : "90deg"
  view:
    text "Next" rotate=angle
"#,
    );
    for late in [false, true] {
        plan.slots[0].late = late;
        for host in [UIKit, AppKit, AndroidCanvas] {
            check(&plan, host, !late);
        }
    }
}

#[test]
fn rotation_checks_each_member_of_a_guarded_enum() {
    let plan = compile(
        r#"fn pose(blank: bool) -> enum<"none", "90deg"> = blank ? "none" : "90deg"

component App:
  state query = " "
  derive angle = pose(query.trim().isEmpty())
  view:
    text "Next" rotate=angle
"#,
    );
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
    let none = builder.string_enum(&["none".into()]);
    let mut incomplete = builder.finish().unwrap();
    incomplete.derives[0].ty = none;
    for host in [UIKit, AppKit, AndroidCanvas] {
        check(&plan, host, true);
        check(&incomplete, host, false);
    }
}

#[test]
fn rotation_needs_its_selected_guard_reader() {
    use exact_core_plan::{native_tables::NativeTables, Links};
    const MASKED: Links = Links {
        native: Some(&NativeTables::UIKIT_TEST),
        property_mask: exact_core_link::DYNAMIC.property_mask & !GUARD_CALLS,
        ..exact_core_link::DYNAMIC
    };
    let (body, _) = ARROW.split_once("rotate=").unwrap();
    let derived = ARROW.replace("query.trim().isEmpty()", "blank").replace(
        "  view:",
        "  derive blank = query.trim().isEmpty()\n  view:",
    );
    for (source, refused) in [
        (
            ARROW.replace("query.trim().isEmpty()", r#"query == """#),
            false,
        ),
        (ARROW.to_owned(), true),
        (derived, true),
        (ARROW.replace("90deg", "y 90deg"), true),
        (format!("{body}rotate=query\n"), true),
    ] {
        let plan = compile(&source);
        let gaps = MASKED.admit(&plan).unwrap().missing;
        let linked = MASKED
            .admit_linked::<true, { MASKED.selection() }>(&plan)
            .unwrap();
        assert_eq!(linked.missing, gaps, "{source}");
        assert_eq!(gaps.is_empty(), !refused, "{gaps:?}");
        for key in ["value.style.rotate", "value.style.rotate_axis"] {
            assert_eq!(gaps.contains_key(key), refused, "{key} {gaps:?}");
        }
    }
}

#[test]
fn rotation_keeps_open_angles_and_non_text_inputs_out() {
    let mut late = compile(ARROW);
    late.slots[0].late = true;
    let mut wrong = compile(&ARROW.replace("  state query", "  state flag = true\n  state query"));
    let expr = wrong
        .bindings
        .iter()
        .find(exact_core_plan::presentation::rotates)
        .unwrap()
        .expr;
    assert_eq!(wrong.code(expr)[0], exact_plan::Opcode::LoadSlot as u8);
    wrong.code.to_mut()[expr.offset as usize + 1] = 0;
    for plan in [
        late,
        Plan::decode(&wrong.encode()).unwrap(),
        compile(&ARROW.replace(r#""90deg""#, "query")),
        compile(&ARROW.replace(r#""90deg""#, "query.trim()")),
        compile(&ARROW.replace("trim()", "toLowerCase()")),
    ] {
        for host in [UIKit, AppKit, AndroidCanvas] {
            check(&plan, host, false);
        }
    }
}
