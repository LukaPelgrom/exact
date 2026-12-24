use super::*;
use crate::template::Template;
use exact_core::{layout_seam::LayoutKind, scene_delta::Field};
use exact_core_eval::run;
use exact_plan::{builder::PlanBuilder, ArmsId, BindingKind, BindingsRow};

fn conditional() -> (PlanBuilder, [ArmsId; 2]) {
    let mut b = PlanBuilder::new(1, 1);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let off = b.constant(&Value::Bool(false));
    let (_, arms) = b.region(RegionKind::When, Some(root), None, 0, off, off, 2);
    (b, [arms[0], arms[1]])
}

#[test]
fn a_region_requires_a_container_or_paragraph() {
    let (builder, _) = conditional();
    let plan = builder.finish().unwrap();
    let admit = |kind| Template::check(&plan, Vec::new(), |_| kind, |_| Ok(None));
    for kind in [LayoutKind::Dialog, LayoutKind::Text, LayoutKind::AbsentText] {
        assert_eq!(admit(Some(kind)), Ok(()));
    }
    for kind in [
        None,
        Some(LayoutKind::Field),
        Some(LayoutKind::TextArea),
        Some(LayoutKind::Image),
        Some(LayoutKind::Metadata),
    ] {
        assert_eq!(admit(kind), Err("regions.container"), "{kind:?}");
    }
}

#[test]
fn a_compiled_field_holds_three_words() {
    assert_eq!(core::mem::size_of::<FieldEntry<BindingsId>>(), 12);
}

#[test]
fn only_the_first_mount_resolves_a_declaration_and_its_program() {
    let (mut b, arms) = conditional();
    let mut sum = exact_plan::asm::Asm::new();
    sum.number(1.0).number(2.0).simple(Opcode::Add);
    let field = BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr: b.code(sum),
        written: true,
    };
    let first = b.node(0, None, Some(arms[0]), 0, &[field], &[], None);
    let second = b.node(0, None, Some(arms[1]), 0, &[field], &[], None);
    let resolved = Rc::new(core::cell::Cell::new(0));
    let calls = resolved.clone();
    let p = b.finish().unwrap();
    let forest = Template::declared(
        &p,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        move |_, _| {
            calls.set(calls.get() + 1);
            Ok(Some(Field::HostStyle(0)))
        },
    )
    .unwrap()
    .lower_forest(&p, exact_core_eval::lower)
    .unwrap();
    assert_eq!(resolved.get(), 0);
    assert!(forest.bodies.borrow().bodies.is_empty());
    forest.ensure_node(&p, first.0).unwrap();
    assert!(!forest.bodies.borrow().bodies.is_empty());
    forest.ensure_node(&p, first.0).unwrap();
    assert_eq!(resolved.get(), 1);
    forest.ensure_node(&p, second.0).unwrap();
    assert_eq!(resolved.get(), 2);
}

#[test]
fn seeded_bound_field_capacity_excludes_text_and_test_id() {
    use exact_core::scene_delta::StringProperty;

    let (mut b, arms) = conditional();
    let expr = b.constant(&Value::Number(1.0));
    let mut sites = Vec::new();
    for width in [0, 1, 10, 4097] {
        let fields = (0..width + 2)
            .map(|id| BindingsRow {
                kind: BindingKind::Prop,
                id,
                expr,
                written: true,
            })
            .collect::<Vec<_>>();
        let id = b.node(0, None, Some(arms[0]), width.into(), &fields, &[], None);
        sites.push((id.0, width));
    }
    let plan = b.finish().unwrap();
    let forest = Template::declared(
        &plan,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        |_, b| {
            Ok(Some(match b.id {
                0 => Field::Text,
                1 => Field::String(StringProperty::TestId),
                n => Field::HostStyle(n - 2),
            }))
        },
    )
    .unwrap()
    .lower_forest(&plan, exact_core_eval::lower)
    .unwrap();

    for &(id, width) in sites.iter().chain(sites.iter().rev()) {
        let node = forest
            .evaluate_node(&plan, id, String::new(), |entry, _| {
                Ok(Some(Value::Number(plan.binding(entry.binding).id.into())))
            })
            .unwrap();
        assert_eq!(node.row.text, Some(Value::Number(0.0)));
        assert_eq!(node.row.test_id, Some(Value::Number(1.0)));
        assert_eq!(node.fields.len(), usize::from(width));
        assert_eq!(node.fields.capacity(), node.fields.len());
        for (i, pair) in node.fields.into_iter().enumerate() {
            assert_eq!(
                pair,
                (
                    Field::HostStyle(i as u16),
                    Some(Value::Number((i + 2) as f64))
                )
            );
        }
    }
}

#[test]
fn direct_literals_match_the_evaluator_and_its_return_offset() {
    struct Empty;
    impl Scope for Empty {
        fn slot(&mut self, _: SlotsId, _: usize) -> Result<Value, Trap> {
            unreachable!()
        }
        fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            None
        }
    }

    let mut b = exact_plan::builder::PlanBuilder::new(1, 1);
    let mut arena = StepArena::new(exact_core_eval::lower);
    for value in [
        Value::str("label"),
        Value::Number(-0.0),
        Value::Number(f64::from_bits(0x7ff8_0000_0000_0001)),
        Value::Bool(true),
        Value::Bool(false),
        Value::Unit,
        Value::Option(None),
    ] {
        let code = b.constant(&value);
        let p = b.plan();
        let steps = exact_core_eval::lower(p.code(code)).unwrap();
        let id = arena.intern(p, code).unwrap();
        assert_eq!(id, LITERAL_BODY);
        let body = arena.exec(id, code);
        assert_eq!(body.return_pc(), steps.last().unwrap().pc);
        let direct = body.run(p, &mut Empty).unwrap();
        let expected = run(&steps, p, &mut Empty).unwrap();
        match (direct, expected) {
            (Value::Number(a), Value::Number(b)) => assert_eq!(a.to_bits(), b.to_bits()),
            (a, b) => assert_eq!(a, b),
        }
    }
    assert!(arena.bodies.is_empty());
}

#[test]
fn direct_ops_match_evaluator_values_return_offsets_and_traps() {
    struct MockScope {
        item: Value,
        index: f64,
        bound: Value,
        slot: Value,
        derive: Value,
        prop: Option<Value>,
        fallback: Rc<[Step]>,
        cut_region: Option<u32>,
    }
    impl Scope for MockScope {
        fn component_prop(
            &mut self,
            _: &Plan,
            derive: u32,
            _: usize,
            _: usize,
        ) -> Result<Option<Value>, Trap> {
            assert_eq!(derive, 1);
            Ok(self.prop.clone())
        }
        fn slot(&mut self, id: SlotsId, _: usize) -> Result<Value, Trap> {
            Ok(if id == SlotsId(0) {
                self.slot.clone()
            } else {
                Value::str("local-slot")
            })
        }
        fn derive(&mut self, _: u32, _: usize) -> Result<Value, Trap> {
            Ok(self.derive.clone())
        }
        fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
            Some(self.fallback.clone())
        }
        fn cut(&self, region: Option<u32>) -> Option<u16> {
            (region == self.cut_region).then_some(1)
        }
        fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
            (depth == 0)
                .then(|| self.item.clone())
                .ok_or(Trap::BadScope { pc, depth })
        }
        fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
            (depth == 0)
                .then_some(Value::Number(self.index))
                .ok_or(Trap::BadScope { pc, depth })
        }
        fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
            (depth == 0)
                .then(|| self.bound.clone())
                .ok_or(Trap::BadScope { pc, depth })
        }
    }

    let (mut b, arms) = conditional();
    let num = b.primitive(exact_plan::TypeKind::Number);
    let str_ty = b.primitive(exact_plan::TypeKind::String);
    let zero = b.constant(&Value::Number(0.0));
    let (_, comp_arms) = b.region(RegionKind::When, None, None, 0, zero, zero, 2);
    let root_slot = b.slot("root", num, zero);
    let local_slot = b.slot("local", str_ty, zero);
    b.set_slot_owner(local_slot, arms[0]);
    let settled_derive = b.derive("d0", num, zero);
    let prop_derive = b.derive("p0", str_ty, zero);
    b.set_derive_unsettled(prop_derive, Some(comp_arms[0]));
    let _def = b.component_def(
        "C",
        comp_arms[0],
        exact_plan::DerivesRange {
            start: prop_derive.0,
            len: 1,
        },
    );

    let mut code = |emit: &dyn Fn(&mut exact_plan::asm::Asm)| {
        let mut a = exact_plan::asm::Asm::new();
        emit(&mut a);
        b.code(a)
    };
    let item = code(&|a| {
        a.load_item(0);
    });
    let field = code(&|a| {
        a.load_item(0).field(1);
    });
    let local_slot_code = code(&|a| {
        a.load_slot(local_slot);
    });
    let prop = code(&|a| {
        a.load_derive(prop_derive);
    });
    let cases = [
        item,
        field,
        local_slot_code,
        prop,
        code(&|a| {
            a.load_item(0).field(9);
        }),
        code(&|a| {
            a.load_index(0);
        }),
        code(&|a| {
            a.load_bound(0);
        }),
        code(&|a| {
            a.load_item(1);
        }),
        code(&|a| {
            a.load_slot(root_slot);
        }),
        code(&|a| {
            a.load_derive(settled_derive);
        }),
    ];
    let p = b.finish().unwrap();
    let mut arena = StepArena::new(exact_core_eval::lower);
    let mut scope = MockScope {
        item: Value::record(vec![Value::Number(10.0), Value::str("field-1")]),
        index: 7.0,
        bound: Value::str("bound-v"),
        slot: Value::Number(42.0),
        derive: Value::Number(99.0),
        prop: Some(Value::str("prop-v")),
        fallback: exact_core_eval::lower(p.code(item)).unwrap().into(),
        cut_region: None,
    };

    for code in cases {
        let steps = exact_core_eval::lower(p.code(code)).unwrap();
        let id = arena.intern(&p, code).unwrap();
        assert!(matches!(arena.entry(id), Some(ExecBody::Direct(..))));
        let body = arena.exec(id, code);
        assert_eq!(body.return_pc(), steps.last().unwrap().pc);
        assert_eq!(body.run(&p, &mut scope), run(&steps, &p, &mut scope));
    }

    // Without a captured prop, the derive body sees the item at its owner's depth.
    scope.prop = None;
    scope.cut_region = Some(p.arm(comp_arms[0]).region.0);
    let steps = exact_core_eval::lower(p.code(prop)).unwrap();
    let direct = arena.program(&p, prop).unwrap();
    assert_eq!(direct.run(&p, &mut scope), run(&steps, &p, &mut scope));

    scope.item = Value::Number(3.0);
    let steps = exact_core_eval::lower(p.code(field)).unwrap();
    let direct = arena.program(&p, field).unwrap();
    assert_eq!(direct.run(&p, &mut scope), run(&steps, &p, &mut scope));

    // Nested depth check on owned local slot refuses when region cut is absent.
    let local_id = arena.intern(&p, local_slot_code).unwrap();
    let ExecBody::Direct(op, None) = arena.exec(local_id, local_slot_code) else {
        panic!("expected direct op");
    };
    assert_eq!(
        op.run(&p, &mut scope, 1),
        Err(Trap::BadScope { pc: 0, depth: 0 })
    );
    scope.cut_region = Some(p.arm(arms[0]).region.0);
    assert_eq!(op.run(&p, &mut scope, 1), Ok(Value::str("local-slot")));
}

#[test]
fn handler_ancestors_cross_a_local_owner_but_skip_the_other_arm() {
    let (mut b, outer) = conditional();
    let off = b.constant(&Value::Bool(false));
    let (_, inner) = b.region(RegionKind::When, None, Some(outer[0]), 0, off, off, 2);
    let ty = b.primitive(exact_plan::TypeKind::Bool);
    let slot = b.slot("visible", ty, off);
    b.set_slot_owner(slot, inner[0]);
    let action = b.action("select", &[], &[], off);
    let handler = (exact_plan::EventKind::Press, action, &[][..]);
    b.node(0, None, Some(inner[0]), 0, &[], &[handler], None);
    let plan = b.finish().unwrap();
    let forest = Template::declared(
        &plan,
        Vec::new(),
        None,
        |_, _| Some(LayoutKind::Container),
        |_, _| Ok(None),
    )
    .unwrap()
    .lower_forest(&plan, exact_core_eval::lower)
    .unwrap();
    assert!(forest.scoped(inner[0].0 as usize));
    assert!(forest.scoped(outer[0].0 as usize));
    assert!(!forest.scoped(outer[1].0 as usize));
}

#[test]
fn step_arena_hash_deduplicates_identical_spans_and_separates_distinct_programs() {
    let (mut b, _) = conditional();
    let ty = b.primitive(exact_plan::TypeKind::Number);
    let zero = b.constant(&Value::Number(0.0));
    let slot = b.slot("s", ty, zero);
    let mut item_asm = exact_plan::asm::Asm::new();
    item_asm.load_item(0);
    let item_a = b.code(item_asm);
    let mut slot_asm = exact_plan::asm::Asm::new();
    slot_asm.load_slot(slot);
    let slot_code = b.code(slot_asm);
    let mut add_asm = exact_plan::asm::Asm::new();
    add_asm.number(1.0).number(2.0).simple(Opcode::Add);
    let add_code = b.code(add_asm);

    // The builder interns equal bodies. Append a second copy at a distinct offset.
    let mut p = b.finish().unwrap();
    let item_b = Code {
        offset: p.code_len() as u32,
        len: item_a.len,
    };
    let start = item_a.offset as usize;
    p.code_mut()
        .extend_from_within(start..start + item_a.len as usize);
    let mut arena = StepArena::new(exact_core_eval::lower);
    let id_a = arena.intern(&p, item_a).unwrap();
    let id_b = arena.intern(&p, item_b).unwrap();
    let id_slot = arena.intern(&p, slot_code).unwrap();
    let id_add = arena.intern(&p, add_code).unwrap();
    assert_eq!(
        id_a, id_b,
        "identical bytecode spans deduplicate by content hash"
    );
    assert_ne!(id_a, id_slot);
    assert_ne!(id_a, id_add);
    assert_eq!(arena.intern(&p, item_a).unwrap(), id_a);
    assert_eq!(arena.intern(&p, zero).unwrap(), LITERAL_BODY);
}

#[test]
fn direct_field_and_resource_ops_match_evaluator_without_growing_exec_body() {
    use exact_core_eval::ResourcePart;
    assert!(core::mem::size_of::<DirectOp>() <= 8);
    assert!(core::mem::size_of::<ExecBody>() <= 24);

    struct ResourceScope {
        record: Value,
    }
    impl Scope for ResourceScope {
        fn slot(&mut self, _: SlotsId, _: usize) -> Result<Value, Trap> {
            Ok(self.record.clone())
        }
        fn derive(&mut self, _: u32, _: usize) -> Result<Value, Trap> {
            Ok(self.record.clone())
        }
        fn resource(&mut self, index: u32, part: ResourcePart, _: usize) -> Result<Value, Trap> {
            assert_eq!(index, 0);
            Ok(match part {
                ResourcePart::Value => self.record.clone(),
                status => Value::Number(status as u8 as f64),
            })
        }
        fn executable(&self, _: u32) -> Option<Rc<[Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            None
        }
    }

    let (mut b, _) = conditional();
    let num = b.primitive(exact_plan::TypeKind::Number);
    let zero = b.constant(&Value::Number(0.0));
    let slot = b.slot("rec", num, zero);
    let derive = b.derive("drec", num, zero);
    let res = b.resource("items", "api", &[], num, None);
    let mut emit = |f: &dyn Fn(&mut exact_plan::asm::Asm)| {
        let mut a = exact_plan::asm::Asm::new();
        f(&mut a);
        b.code(a)
    };
    let cases = [
        emit(&|a| {
            a.load_slot(slot).field(1);
        }),
        emit(&|a| {
            a.load_slot(slot).field(9);
        }),
        emit(&|a| {
            a.load_derive(derive).field(0);
        }),
        emit(&|a| {
            a.load_resource(res);
        }),
        emit(&|a| {
            a.load_resource(res).field(1);
        }),
        emit(&|a| {
            a.pending_resource(res);
        }),
        emit(&|a| {
            a.failed_resource(res);
        }),
        emit(&|a| {
            a.current_resource(res);
        }),
        emit(&|a| {
            a.op(Opcode::HasMoreResource, &[exact_plan::asm::Arg::Idx(res.0)]);
        }),
        emit(&|a| {
            a.op(Opcode::CappedResource, &[exact_plan::asm::Arg::Idx(res.0)]);
        }),
        emit(&|a| {
            a.op(
                Opcode::PendingMoreResource,
                &[exact_plan::asm::Arg::Idx(res.0)],
            );
        }),
        emit(&|a| {
            a.op(
                Opcode::FailedMoreResource,
                &[exact_plan::asm::Arg::Idx(res.0)],
            );
        }),
    ];
    let p = b.finish().unwrap();
    let mut arena = StepArena::new(exact_core_eval::lower);
    let mut scope = ResourceScope {
        record: Value::record(vec![Value::Number(7.0), Value::str("ok")]),
    };
    for code in cases {
        let steps = exact_core_eval::lower(p.code(code)).unwrap();
        let id = arena.intern(&p, code).unwrap();
        assert!(matches!(arena.entry(id), Some(ExecBody::Direct(..))));
        let body = arena.exec(id, code);
        assert_eq!(body.return_pc(), steps.last().unwrap().pc);
        assert_eq!(body.run(&p, &mut scope), run(&steps, &p, &mut scope));
    }
    scope.record = Value::Number(1.0);
    for &code in &[cases[0], cases[2], cases[4]] {
        let steps = exact_core_eval::lower(p.code(code)).unwrap();
        let body = arena.program(&p, code).unwrap();
        assert_eq!(body.run(&p, &mut scope), run(&steps, &p, &mut scope));
    }
}
