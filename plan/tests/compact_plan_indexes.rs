//! Regression, parity, and counting-allocator checks for compact plan indexes.
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::code_pool::CodeInterner;
use exact_plan::input::PlanInput;
use exact_plan::table_id::ALL_MASK;
use exact_plan::{
    is_literal, ActionsRange, ArgsRange, BindingKind, BindingsRow, Code, ComponentSlotsRow,
    ComponentUsesRow, DerivesRange, EventKind, Opcode, Plan, RegionKind, SlotsRange, TypeKind,
    Value,
};

#[path = "support/heap.rs"]
mod heap;
use heap::measure;

fn build_component_heavy_plan(defs: usize, uses_per_def: usize) -> Plan {
    let mut b = PlanBuilder::new(0x1234, 0x5678);
    let num = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let c_true = b.constant(&Value::Bool(true));
    let c_zero = b.constant(&Value::Number(0.0));
    let c_unit = b.constant(&Value::Unit);
    let root = b.node(0, None, None, 0, &[], &[], None);

    let mut actions = Vec::with_capacity(defs.max(1));
    for i in 0..defs.max(1) {
        let mut a = Asm::new();
        a.load_param(0);
        a.number(i as f64);
        a.simple(Opcode::Add);
        let code = b.code(a);
        actions.push(b.action(&format!("act_{i}"), &[("x", num)], &[], code));
    }

    let mut def_ids = Vec::with_capacity(defs);
    for i in 0..defs {
        let (_, def_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
        let def_arm = def_arms[0];
        let local_slot = b.slot(&format!("ls_{i}"), bool_ty, c_true);
        b.set_slot_owner(local_slot, def_arm);
        let prop_derive = b.derive(&format!("pd_{i}"), num, c_zero);
        b.set_derive_unsettled(prop_derive, Some(def_arm));
        let def_id = b.component_def(
            &format!("Comp_{i}"),
            def_arm,
            DerivesRange {
                start: prop_derive.0,
                len: 1,
            },
        );
        let act_prop = b.action(&format!("on_{i}"), &[("p", num)], &[], c_unit);
        b.component_def_frame(
            def_id,
            SlotsRange {
                start: local_slot.0,
                len: 1,
            },
            ActionsRange {
                start: act_prop.0,
                len: 1,
            },
        );
        let inner = b.node(
            1,
            None,
            Some(def_arm),
            0,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: 1,
                expr: c_true,
                written: true,
            }],
            &[(EventKind::Press, act_prop, &[c_zero])],
            None,
        );
        b.component_slot(ComponentSlotsRow {
            def: def_id,
            parent: Some(inner),
            arm: None,
            order: 0,
        });
        def_ids.push((def_id, def_arm, inner));
    }

    // Chain groups of four definitions and call each definition from the root.
    for (i, &(def_id, _, _)) in def_ids.iter().enumerate() {
        for u in 0..uses_per_def {
            let parent = if u == 0 && i > 0 && i % 4 != 0 {
                def_ids[i - 1].2
            } else {
                root
            };
            let (_, fill_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
            let mut arg_asm = Asm::new();
            arg_asm.number((i * 100 + u) as f64);
            let arg_code = b.code(arg_asm);
            let use_id = b.component_use(
                ComponentUsesRow {
                    def: def_id,
                    parent: Some(parent),
                    arm: None,
                    order: (i * uses_per_def + u) as u32,
                    args: ArgsRange::default(),
                },
                &[arg_code],
            );
            b.component_use_frame(
                use_id,
                &[(actions[i % actions.len()], &[c_zero])],
                Some(fill_arms[0]),
            );
        }
    }

    // Add an unsettled literal alias chain for `is_literal`.
    let base = b.constant(&Value::Number(42.0));
    let mut prev = b.derive("lit_0", num, base);
    b.set_derive_unsettled(prev, None);
    for k in 1..=6 {
        let mut a = Asm::new();
        a.load_derive(prev);
        let c = b.code(a);
        prev = b.derive(&format!("lit_{k}"), num, c);
        b.set_derive_unsettled(prev, None);
    }

    b.finish().expect("valid component plan")
}

#[test]
fn component_validation_and_code_interner_parity() {
    let plan = build_component_heavy_plan(16, 4);
    let bytes: &'static [u8] = plan.encode().leak();
    let owned = PlanInput::decode::<ALL_MASK>(bytes).expect("owned decode");
    let mapped = PlanInput::decode_mapped::<ALL_MASK>(bytes).expect("mapped decode");
    assert_eq!(owned.plan(), mapped.plan());
    let (needs_record, stats) = measure(|| mapped.plan().takes_event_record(EventKind::Press, 0));
    assert!(!needs_record);
    assert_eq!(stats.total_allocs, 0);

    let mut interner = CodeInterner::new(mapped.plan());
    let mut unique = 0usize;
    for arg in &mapped.plan().args {
        let idx = interner
            .get_or_try_insert(arg.expr, |_| {
                unique += 1;
                Ok::<usize, ()>(unique)
            })
            .unwrap();
        let again = interner
            .get_or_try_insert(arg.expr, |_| Err::<usize, &str>("should hit"))
            .unwrap();
        assert_eq!(idx, again);
    }
    let bodies: std::collections::BTreeSet<_> = mapped
        .plan()
        .args
        .iter()
        .map(|arg| mapped.plan().code_at(arg.expr).to_vec())
        .collect();
    assert_eq!(unique, bodies.len());

    let last_derive = mapped.plan().derives.last().unwrap().body;
    assert!(is_literal(
        mapped.plan(),
        &mapped.plan().code_at(last_derive)
    ));
}

#[test]
fn component_depth_and_cycles_name_the_same_arm_in_dense_and_sparse_indexes() {
    let bad_arm = |row| exact_plan::PlanError::BadReference {
        table: "component_defs",
        row,
        field: "arm",
    };
    for uses in [1, 16] {
        let mut plan = build_component_heavy_plan(17, uses);
        // Join the first four groups into one chain of exactly 16 definitions.
        for i in [4, 8, 12] {
            plan.component_uses[i * uses].parent = plan.component_slots[i - 1].parent;
        }
        plan.validate().unwrap();
        plan.component_uses[16 * uses].parent = plan.component_slots[15].parent;
        assert_eq!(plan.validate(), Err(bad_arm(15)));
        plan.component_uses[0].parent = plan.component_slots[3].parent;
        assert_eq!(plan.validate(), Err(bad_arm(0)));
    }
}

#[test]
fn bench_plan_indexes() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (defs, uses, bodies, reps) = if bench {
        (160, 12, 16_000, 11)
    } else {
        (64, 4, 256, 1)
    };

    let plan = build_component_heavy_plan(defs, uses);
    let bytes: &'static [u8] = plan.encode().leak();

    // 1. PlanInput::decode_mapped (exercises validate_components + validate_unsettled_in)
    let mut decode_samples = Vec::with_capacity(reps);
    let mut last_decode = None;
    for _ in 0..reps {
        let (decoded, st) = measure(|| PlanInput::decode_mapped::<ALL_MASK>(bytes).unwrap());
        decode_samples.push(st);
        last_decode = Some(decoded);
    }
    let decoded = last_decode.unwrap();

    // 2. CodeInterner over `bodies` expressions (25% unique, mirroring template body validation)
    let mut code_plan = Plan::default();
    let mut pool = Vec::new();
    let mut ranges = Vec::with_capacity(bodies);
    let unique_count = (bodies / 4).max(1);
    for i in 0..bodies {
        let k = i % unique_count;
        let offset = pool.len() as u32;
        pool.push(Opcode::Number as u8);
        pool.extend_from_slice(&(k as f64).to_le_bytes());
        pool.push(Opcode::Return as u8);
        ranges.push(Code {
            offset,
            len: (pool.len() as u32) - offset,
        });
    }
    code_plan.replace_code(pool);

    let mut intern_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (interner, st) = measure(|| {
            let mut interner = CodeInterner::new(&code_plan);
            for &c in &ranges {
                interner.get_or_try_insert(c, |_| Ok::<(), ()>(())).unwrap();
            }
            interner
        });
        intern_samples.push(st);
        drop(interner);
    }

    // 3. is_literal on unsettled derive chain
    let chain_code = decoded.plan().derives.last().unwrap().body;
    let chain_bytes = decoded.plan().code_at(chain_code);
    let mut lit_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (ok, st) = measure(|| {
            let mut count = 0usize;
            for _ in 0..(if bench { 2000 } else { 16 }) {
                count += usize::from(is_literal(decoded.plan(), &chain_bytes));
            }
            count
        });
        assert!(ok > 0);
        lit_samples.push(st);
    }

    // Flat handlers bind every argument.
    let mut flat_b = PlanBuilder::new(0x1234, 0x5678);
    let num = flat_b.primitive(TypeKind::Number);
    let c_zero = flat_b.constant(&Value::Number(0.0));
    let c_unit = flat_b.constant(&Value::Unit);
    let flat_root = flat_b.node(0, None, None, 0, &[], &[], None);
    let act = flat_b.action("tap", &[("a", num)], &[], c_unit);
    for i in 0..(if bench { 1000 } else { 32 }) {
        flat_b.node(
            1,
            Some(flat_root),
            None,
            i,
            &[],
            &[(EventKind::Press, act, &[c_zero])],
            None,
        );
    }
    let flat_plan = flat_b.finish().unwrap();
    let mut evt_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let (hit, st) = measure(|| flat_plan.takes_event_record(EventKind::Press, 0));
        assert!(!hit);
        evt_samples.push(st);
    }

    let decode = decode_samples[0];
    let intern = intern_samples[0];
    let literal = lit_samples[0];
    let event = evt_samples[0];
    // A mapped decode needs a bounded number of scratch buffers for the graph.
    // The interner keeps one index and one array of entries.
    assert!(
        decode.total_allocs < 100
            && intern.retained_allocs <= 2
            && literal.total_allocs == 0
            && event.total_allocs == 0,
        "{decode:?} {intern:?} {literal:?} {event:?}"
    );

    if bench {
        for (name, samples) in [
            ("plan_decode_mapped_components", decode_samples),
            ("plan_code_interner_16k", intern_samples),
            ("plan_is_literal_chain_2k", lit_samples),
            ("plan_takes_event_record_flat", evt_samples),
        ] {
            heap::report(name, samples);
        }
    }
}

#[test]
fn launch_reuses_the_operand_stack_across_derived_arguments() {
    use exact_plan::launch_set::{Launch, LaunchSet};
    let allocations = |depth| {
        let mut b = PlanBuilder::new(0, 1);
        let string = b.primitive(TypeKind::String);
        let source = b.source("read", &[string], string);
        let origin = "https://x.example";
        b.fetch(source, "GET", origin, origin, &["id"], &[], "", "", "");
        let mut arg = b.constant(&Value::str("one"));
        for i in 0..depth {
            let id = b.derive(&format!("d{i}"), string, arg);
            let mut code = Asm::new();
            code.load_derive(id);
            arg = b.code(code);
        }
        b.resource("r", "read", &[arg], string, None);
        let plan = b.finish().unwrap();
        let (set, stats) = measure(|| LaunchSet::<String>::derive(&plan));
        assert_eq!(
            set.rows[0].args,
            [("id".into(), Launch::Literal(Value::str("one")))]
        );
        stats.total_allocs
    };
    assert_eq!(allocations(32), allocations(1));
}

#[test]
fn account_dependencies_do_not_allocate_a_list_for_each_resource() {
    use exact_plan::ResourceSource;
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let source = b.source("session", &[], string);
    let origin = "https://x.example";
    b.fetch(
        source,
        "GET",
        origin,
        origin,
        &[],
        &[("Cookie", "id")],
        "",
        "",
        "",
    );
    let mut prev = b.resource("me", "session", &[], string, None);
    for i in 0..64 {
        let mut code = Asm::new();
        code.load_resource(prev);
        let arg = b.code(code);
        prev = b.resource(&format!("r{i}"), "read", &[arg], string, None);
    }
    b.resource("public", "read", &[], string, None);
    let plan = b.finish().unwrap();
    let (sources, stats) = measure(|| plan.resource_sources());
    assert!(matches!(sources[0], ResourceSource::CredentialedFetch));
    assert!(sources[1..65].iter().all(|s| s.account_scoped()));
    assert!(matches!(sources[65], ResourceSource::Ordinary));
    assert!(stats.total_allocs < 32, "{stats:?}");
}

#[test]
fn auditing_more_translations_reuses_the_placeholder_buffer() {
    use exact_plan::i18n::audit_locale_catalogs;
    use std::collections::{BTreeMap, BTreeSet};
    let keys = BTreeSet::from(["short".into(), "long".into()]);
    let base = BTreeMap::from([
        ("short".into(), "{x}".into()),
        ("long".into(), "{a}{b}{c}{d}{e}".into()),
    ]);
    let mut catalogs = BTreeMap::from([("en".into(), base)]);
    let mut audit = |locale: &str| {
        catalogs.insert(
            locale.into(),
            BTreeMap::from([
                ("short".into(), "{x}{x}".into()),
                ("long".into(), "{e}{b}{c}{a}{d}".into()),
            ]),
        );
        let (issues, stats) =
            measure(|| audit_locale_catalogs("en", &catalogs, &keys, &BTreeSet::new()));
        assert!(issues.is_empty(), "{issues:?}");
        stats.total_allocs
    };
    assert_eq!(audit("de"), audit("fr"));
}

#[test]
fn forward_jumps_patch_inline_and_spilled_labels_in_order() {
    use exact_plan::asm::Arg;
    fn check<const N: usize>() {
        let (bytes, stats) = measure(|| {
            let mut asm = Asm::new();
            let labels = std::array::from_fn::<_, N, _>(|_| asm.label());
            for label in labels {
                asm.jump(label);
            }
            for label in labels.into_iter().rev() {
                asm.place(label).bool(true);
            }
            asm.finish()
        });
        let (expected, output) = measure(|| {
            let mut asm = Asm::new();
            for i in (0..N).rev() {
                asm.op(Opcode::Jump, &[Arg::U32((5 * N + 2 * i) as u32)]);
            }
            for _ in 0..N {
                asm.op(Opcode::Bool, &[Arg::U8(1)]);
            }
            asm.finish()
        });
        assert_eq!(bytes, expected);
        if N <= 4 {
            assert_eq!(stats.total_allocs, output.total_allocs);
        }
    }
    check::<1>();
    check::<4>();
    check::<5>();
    check::<12>();
}

#[test]
#[should_panic]
fn unused_inline_capacity_cannot_supply_a_jump_target() {
    let label = Asm::new().label();
    let mut asm = Asm::new();
    asm.jump(label).place(label);
    asm.finish();
}

#[test]
fn literal_walk_checks_every_body_after_the_inline_stack_fills() {
    let mut b = PlanBuilder::new(0, 1);
    let num = b.primitive(TypeKind::Number);
    let one = b.constant(&Value::Number(1.));
    let slot = b.slot("n", num, one);
    let mut load = Asm::new();
    load.load_slot(slot);
    let dynamic = b.code(load);
    let mut reads = Asm::new();
    let mut literal = Asm::new();
    for i in 0..10 {
        let id = b.derive(&format!("d{i}"), num, if i == 8 { dynamic } else { one });
        b.set_derive_unsettled(id, None);
        reads.load_derive(id);
        if i != 8 {
            literal.load_derive(id);
        }
    }
    let plan = b.finish().unwrap();
    assert!(!is_literal(&plan, &reads.finish()));
    for mut code in [Asm::new(), literal] {
        code.number(42.);
        let bytes = code.finish();
        assert!(is_literal(&plan, &bytes));
        assert!(!is_literal(&plan, &bytes[..bytes.len() - 2]));
    }
}

#[test]
fn an_action_prop_call_requires_a_framed_binding() {
    let mut b = PlanBuilder::new(1, 2);
    let mut call = Asm::new();
    call.call_action_prop(exact_plan::ActionsId(0), 0);
    let body = b.code(call);
    b.action("tap", &[], &[], body);
    assert!(matches!(
        b.finish(),
        Err(exact_plan::PlanError::BadCode { .. })
    ));
}
