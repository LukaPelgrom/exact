use super::*;
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{BindingKind, TypeKind, Value};

fn binding_for(build: impl FnOnce(&mut PlanBuilder, &mut Asm)) -> (Plan, BindingsRow) {
    let mut builder = PlanBuilder::new(0, 0);
    let string = builder.primitive(TypeKind::String);
    let init = builder.constant(&Value::str("v"));
    let _slot = builder.slot("s", string, init);
    let mut asm = Asm::new();
    build(&mut builder, &mut asm);
    let expr = builder.code(asm);
    let binding = BindingsRow {
        kind: BindingKind::Prop,
        id: PropId::Id as u16,
        expr,
        written: true,
    };
    let plan = builder.finish().unwrap();
    (plan, binding)
}

#[test]
fn id_pattern_fails_closed_before_exceeding_literal_and_piece_budgets() {
    // Repeated local doubling ("x" -> 2^8 bytes) exceeds a small byte budget
    // and must fail closed to unconstrained None instead of copying unboundedly
    let (plan, binding) = binding_for(|b, asm| {
        let x = b.str("x");
        let other = b.str("other");
        asm.str(x).simple(Opcode::BindLocal);
        for i in 0..8u16 {
            asm.load_local(i)
                .load_local(i)
                .simple(Opcode::Concat)
                .simple(Opcode::BindLocal);
        }
        asm.str(other);
        for _ in 0..9 {
            asm.simple(Opcode::DropLocal);
        }
    });
    assert_eq!(id_pattern_with_budget(&plan, &binding, 64, 64), None);
    assert_eq!(
        id_pattern_with_budget(&plan, &binding, 2048, 64),
        Some(vec![IdPiece::Lit("other".into())])
    );

    // Alternating wildcard/literal doubling exceeds the piece budget and fails closed
    let (piece_plan, piece_binding) = binding_for(|b, asm| {
        let dash = b.str("-");
        asm.load_slot(exact_plan::SlotsId(0))
            .str(dash)
            .simple(Opcode::Concat)
            .simple(Opcode::BindLocal);
        for i in 0..5u16 {
            asm.load_local(i)
                .load_local(i)
                .simple(Opcode::Concat)
                .simple(Opcode::BindLocal);
        }
        asm.load_local(5);
        for _ in 0..6 {
            asm.simple(Opcode::DropLocal);
        }
    });
    assert_eq!(
        id_pattern_with_budget(&piece_plan, &piece_binding, 4096, 16),
        None
    );
    let unbounded = id_pattern_with_budget(&piece_plan, &piece_binding, 4096, 256).unwrap();
    assert!(pattern_may_match(&unbounded, &"-".repeat(32)));
    assert!(!pattern_may_match(&unbounded, "no-dashes"));
}

#[test]
fn pattern_may_match_handles_empty_interior_repeated_and_utf8_literals() {
    let (plan, binding) = binding_for(|b, asm| {
        let empty = b.str("");
        let a = b.str("café-");
        let mid = b.str("-mid-");
        let tail = b.str("-end");
        asm.str(empty)
            .str(a)
            .simple(Opcode::Concat)
            .load_slot(exact_plan::SlotsId(0))
            .call(Stdlib::ToString)
            .simple(Opcode::Concat)
            .str(mid)
            .simple(Opcode::Concat)
            .load_slot(exact_plan::SlotsId(0))
            .simple(Opcode::Concat)
            .str(tail)
            .simple(Opcode::Concat);
    });
    let pat = open_id_pattern(&plan, &binding);
    for matched in [
        "café--mid--end",
        "café-x-mid-y-end",
        "café--mid--mid--end",
        "café-日本語-mid-🚗-end",
    ] {
        assert!(
            pattern_may_match(&pat, matched),
            "expected match for {matched}"
        );
    }
    for disjoint in [
        "café-x-end",
        "cafe-x-mid-y-end",
        "café-x-mid-y-en",
        "café-mid-end",
    ] {
        assert!(
            !pattern_may_match(&pat, disjoint),
            "expected disjoint for {disjoint}"
        );
    }
}

/// Build a framed plan where component `A` has an alertdialog fill `F` and conditionally
/// invokes `B(false)` inside its body. When `share_body` is true, `B` and `A` share body
/// arm `K` and prop `p_a` so `A(true)` executes `A`'s outlet twice for the same fill `F`;
/// when false, `B` has its own empty body arm and prop as the admitted control.
fn shared_body_slot_plan(share_body: bool) -> (Plan, NodesId) {
    use exact_plan::{
        ActionsRange, ArgsRange, ComponentSlotsRow, ComponentUsesRow, DerivesRange, EventKind,
        SlotsRange,
    };
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let bool_ty = b.primitive(TypeKind::Bool);
    let str_ty = b.primitive(TypeKind::String);
    let init_tab = b.constant(&Value::str("status"));
    let tab = b.slot("tab", str_ty, init_tab);
    let mut dismiss_asm = Asm::new();
    let done = b.str("done");
    dismiss_asm.str(done).store_slot(tab);
    let dismiss_code = b.code(dismiss_asm);
    let dismiss = b.action("dismiss", &[], &[tab], dismiss_code);

    let bool_code = |b: &mut PlanBuilder, v: bool| {
        let mut a = Asm::new();
        a.bool(v);
        b.code(a)
    };
    let str_prop = |b: &mut PlanBuilder, id: PropId, text: &str| {
        let s = b.str(text);
        let mut a = Asm::new();
        a.str(s);
        BindingsRow {
            kind: BindingKind::Prop,
            id: id as u16,
            expr: b.code(a),
            written: true,
        }
    };
    let mut unit_asm = Asm::new();
    unit_asm.simple(Opcode::Unit);
    let no_code = b.code(unit_asm);
    let true_code = bool_code(&mut b, true);
    let false_code = bool_code(&mut b, false);

    let main = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut row_asm = Asm::new();
    let row_prefix = b.str("row-");
    row_asm
        .str(row_prefix)
        .load_slot(tab)
        .simple(Opcode::Concat);
    let row_id = BindingsRow {
        kind: BindingKind::Prop,
        id: PropId::Id as u16,
        expr: b.code(row_asm),
        written: true,
    };
    b.node(
        NodeType::View as u8,
        Some(main),
        None,
        0,
        &[row_id],
        &[],
        None,
    );

    let (_, k_arms) = b.region(RegionKind::When, None, None, 0, true_code, no_code, 2);
    let k_arm = k_arms[0];
    let p_a = b.derive("recurse", bool_ty, false_code);
    b.set_derive_unsettled(p_a, Some(k_arm));
    let def_b = if share_body {
        b.component_def(
            "B",
            k_arm,
            DerivesRange {
                start: p_a.0,
                len: 1,
            },
        )
    } else {
        let (_, kb_arms) = b.region(RegionKind::When, None, None, 0, true_code, no_code, 2);
        let kb_arm = kb_arms[0];
        let p_b = b.derive("recurse_b", bool_ty, false_code);
        b.set_derive_unsettled(p_b, Some(kb_arm));
        b.component_def(
            "B",
            kb_arm,
            DerivesRange {
                start: p_b.0,
                len: 1,
            },
        )
    };
    let def_a = b.component_def(
        "A",
        k_arm,
        DerivesRange {
            start: p_a.0,
            len: 1,
        },
    );
    b.component_def_frame(
        def_a,
        SlotsRange { start: 0, len: 0 },
        ActionsRange { start: 0, len: 0 },
    );

    let k_col = b.node(NodeType::View as u8, None, Some(k_arm), 0, &[], &[], None);
    b.component_slot(ComponentSlotsRow {
        def: def_a,
        parent: Some(k_col),
        arm: Some(k_arm),
        order: 0,
    });
    let mut load_pa = Asm::new();
    load_pa.load_derive(p_a);
    let pa_code = b.code(load_pa);
    let (_, when_arms) = b.region(
        RegionKind::When,
        Some(k_col),
        Some(k_arm),
        1,
        pa_code,
        no_code,
        2,
    );
    b.component_use(
        ComponentUsesRow {
            def: def_b,
            parent: None,
            arm: Some(when_arms[0]),
            order: 0,
            args: ArgsRange { start: 0, len: 0 },
        },
        &[false_code],
    );

    let (_, f_arms) = b.region(RegionKind::When, None, None, 0, true_code, no_code, 2);
    let f_arm = f_arms[0];
    let warn_bindings = [
        str_prop(&mut b, PropId::Id, "warn"),
        str_prop(&mut b, PropId::Popover, "auto"),
        str_prop(&mut b, PropId::AccessibilityRole, "alertdialog"),
    ];
    let warn = b.node(
        NodeType::View as u8,
        None,
        Some(f_arm),
        0,
        &warn_bindings,
        &[],
        None,
    );
    let hide_bindings = [
        str_prop(&mut b, PropId::Type, "button"),
        str_prop(&mut b, PropId::Popovertarget, "warn"),
        str_prop(&mut b, PropId::Popovertargetaction, "hide"),
    ];
    let hide = b.node(
        NodeType::Control as u8,
        Some(warn),
        Some(f_arm),
        0,
        &hide_bindings,
        &[(EventKind::Press, dismiss, &[])],
        None,
    );

    b.component_use(
        ComponentUsesRow {
            def: def_b,
            parent: Some(main),
            arm: None,
            order: 1,
            args: ArgsRange { start: 0, len: 0 },
        },
        &[false_code],
    );
    let use_a = b.component_use(
        ComponentUsesRow {
            def: def_a,
            parent: Some(main),
            arm: None,
            order: 2,
            args: ArgsRange { start: 0, len: 0 },
        },
        &[true_code],
    );
    b.component_use_frame(use_a, &[], Some(f_arm));

    let plan = b.finish().expect("valid framed plan");
    let decoded = Plan::decode(&plan.encode()).expect("decoded framed plan");
    (decoded, hide)
}

#[test]
fn shared_component_body_outlet_refuses_duplicate_alert_and_unique_body_admits() {
    let (shared, shared_hide) = shared_body_slot_plan(true);
    let shared_admit = inspect(&shared, |_, _| false);
    assert!(
        shared_admit.refused.contains(&shared_hide),
        "shared body arm that can run an outlet twice must refuse hide target: {:?}",
        shared_admit.refused
    );

    let (unique, unique_hide) = shared_body_slot_plan(false);
    let unique_admit = inspect(&unique, |_, _| false);
    assert!(
        unique_admit.refused.is_empty() && !unique_admit.invalid_command,
        "unique body arm with single outlet must admit hide target {unique_hide:?}: {:?}",
        unique_admit.refused
    );
}
