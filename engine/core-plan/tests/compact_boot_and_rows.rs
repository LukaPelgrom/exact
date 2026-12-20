//! Regression, parity, and counting-allocator checks for compact core-plan boot and keyed rows.
use exact_core::layout_seam::Constraints;
use exact_core_plan::{
    vocab::{NodeType, PropId, StyleId},
    Admitted, StyleColumn,
};
use exact_plan::{asm::Asm, builder::PlanBuilder, input::PlanInput, *};

#[path = "../../../plan/tests/support/heap.rs"]
mod heap;
use heap::measure;

fn build_cells_and_styles_plan(
    lists: usize,
    static_nodes: usize,
    derives: usize,
    padded: bool,
    items: Vec<Value>,
) -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let list_num = b.list(num);

    let off = b.constant(&Value::Bool(false));
    let padding = b.constant(&Value::Bool(padded));

    let flag = b.slot("flag", bool_ty, off);
    let init_items = b.constant(&Value::list(items));
    let items_slot = b.slot("items", list_num, init_items);

    for i in 0..derives {
        let c = b.constant(&Value::Number(i as f64));
        let d = b.derive(&format!("d_{i}"), num, c);
        b.set_derive_unsettled(d, None);
    }

    // Closed display choice (`flex` / `none`) to trigger DisplayScope + style_selection.
    let s_flex = b.str("flex");
    let s_none = b.str("none");
    let mut disp_asm = Asm::new();
    disp_asm.load_slot(flag);
    let j_else = disp_asm.label();
    let j_end = disp_asm.label();
    disp_asm.jump_if_false(j_else);
    disp_asm.str(s_flex);
    disp_asm.jump(j_end);
    disp_asm.place(j_else);
    disp_asm.str(s_none);
    disp_asm.place(j_end);
    let disp_code = b.code(disp_asm);

    // Closed background color choice to trigger paint_choices::Keys::add.
    let s_bg1 = b.str("#112233");
    let s_bg2 = b.str("#445566");
    let mut bg_asm = Asm::new();
    bg_asm.load_slot(flag);
    let b_else = bg_asm.label();
    let b_end = bg_asm.label();
    bg_asm.jump_if_false(b_else);
    bg_asm.str(s_bg1);
    bg_asm.jump(b_end);
    bg_asm.place(b_else);
    bg_asm.str(s_bg2);
    bg_asm.place(b_end);
    let bg_code = b.code(bg_asm);

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    // Many static text/view nodes (exercises sheet_headers + unsupported_blocks scans).
    let hello = b.constant(&Value::str("item"));
    for i in 0..static_nodes {
        let v = b.node(
            NodeType::View as u8,
            Some(root),
            None,
            i as u32,
            &[
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::BackgroundColor as u16,
                    expr: bg_code,
                    written: true,
                },
                BindingsRow {
                    kind: BindingKind::Style,
                    id: StyleId::Display as u16,
                    expr: disp_code,
                    written: true,
                },
            ],
            &[],
            None,
        );
        b.node(
            NodeType::Text as u8,
            Some(v),
            None,
            0,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::Text as u16,
                expr: hello,
                written: true,
            }],
            &[],
            None,
        );
    }

    // Each list supplies four regional rows with a text child each.
    let mut subj_asm = Asm::new();
    subj_asm.load_slot(items_slot);
    let subj_code = b.code(subj_asm);
    let mut key_asm = Asm::new();
    key_asm.load_item(0);
    key_asm.call(Stdlib::ToString);
    let key_code = b.code(key_asm);
    let mut row_text_asm = Asm::new();
    row_text_asm.load_item(0);
    row_text_asm.call(Stdlib::ToString);
    let row_text = b.code(row_text_asm);

    for l in 0..lists {
        let list = b.node(
            NodeType::List as u8,
            Some(root),
            None,
            (static_nodes + l) as u32,
            &[BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::ListRows as u16,
                expr: padding,
                written: true,
            }],
            &[],
            None,
        );
        let (_, arms) = b.region(
            RegionKind::Each,
            Some(list),
            None,
            0,
            subj_code,
            key_code,
            1,
        );
        for c in 0..4u32 {
            let row = b.node(NodeType::View as u8, None, Some(arms[0]), c, &[], &[], None);
            b.node(
                NodeType::Text as u8,
                Some(row),
                Some(arms[0]),
                0,
                &[BindingsRow {
                    kind: BindingKind::Prop,
                    id: PropId::Text as u16,
                    expr: row_text,
                    written: true,
                }],
                &[],
                None,
            );
        }
    }

    b.finish().expect("valid cells/styles plan")
}

fn build_keyed_list_plan() -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let list_num = b.list(num);
    let initial = b.constant(&Value::list(Vec::new()));
    let items = b.slot("items", list_num, initial);
    let zero_tag = b.constant(&Value::Number(0.0));
    let tag = b.slot("tag", num, zero_tag);

    let mut set_items = Asm::new();
    set_items.load_param(0);
    set_items.store_slot(items);
    let set_items_code = b.code(set_items);
    b.action("set_items", &[("next", list_num)], &[items], set_items_code);

    let mut bump = Asm::new();
    bump.load_slot(tag);
    bump.number(1.0);
    bump.simple(Opcode::Add);
    bump.store_slot(tag);
    let bump_code = b.code(bump);
    b.action("bump", &[], &[tag], bump_code);

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut subj = Asm::new();
    subj.load_slot(items);
    let subj_code = b.code(subj);
    let mut key = Asm::new();
    key.load_item(0);
    key.call(Stdlib::ToString);
    let key_code = b.code(key);
    let (_, arms) = b.region(
        RegionKind::Each,
        Some(root),
        None,
        0,
        subj_code,
        key_code,
        1,
    );

    let mut label = Asm::new();
    label.load_item(0);
    label.load_slot(tag);
    label.simple(Opcode::Add);
    label.call(Stdlib::ToString);
    let label_code = b.code(label);
    b.node(
        NodeType::Text as u8,
        None,
        Some(arms[0]),
        0,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: PropId::Text as u16,
            expr: label_code,
            written: true,
        }],
        &[],
        None,
    );
    b.finish().expect("valid keyed list plan")
}

#[test]
fn padded_rows_share_their_defaults() {
    let boot = |padded| {
        // Empty lists isolate the declaration index from mounted fields.
        let plan = build_cells_and_styles_plan(8, 16, 16, padded, Vec::new());
        let links = exact_core_link::dynamic(StyleColumn::Ios);
        let input =
            PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(plan.encode().leak()).unwrap();
        let admitted = Admitted::<true, { u32::MAX }>::new(input, links).unwrap();
        let (session, stats) = measure(|| {
            admitted
                .boot(1, Constraints::new(400 * 64, 800 * 64), "/", 0.0)
                .unwrap()
        });
        assert_eq!(session.reader().len(), 1 + 32 + 8);
        stats.retained_allocs
    };
    let plain = boot(false);
    let padded = boot(true);
    assert!(padded <= plain + 4, "plain {plain}, padded {padded}");
}

#[test]
fn keyed_rows_keep_their_slots_and_subscriptions_across_growth() {
    let list_plan = build_keyed_list_plan();
    let lbytes: &'static [u8] = list_plan.encode().leak();
    let linput = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(lbytes).unwrap();
    let llinks = exact_core_link::dynamic(StyleColumn::Web);
    let ladmitted = Admitted::<true, { u32::MAX }>::new(linput, llinks).unwrap();
    let mut lsession = ladmitted
        .boot(2u64, Constraints::new(400 * 64, 800 * 64), "/", 0.0)
        .unwrap();

    let mut slots = Vec::new();
    for keys in [
        (0..64).collect::<Vec<_>>(),
        (0..69).collect(),
        (0..68).collect(),
        (64..68).rev().chain(0..64).collect(),
        (0..10).rev().chain(10..40).collect(),
        (0..12).collect(),
    ] {
        let items = Value::list(keys.iter().map(|&key| Value::Number(key as f64)).collect());
        lsession.action(ActionsId(0), &[items]).unwrap();
        let reader = lsession.reader();
        assert_eq!(reader.len() as usize, keys.len() + 1);
        let order = reader.child_order(reader.node_at(0).unwrap().id);
        for (position, &key) in keys.iter().enumerate() {
            let slot = order.get(position as u32).unwrap();
            if key == slots.len() {
                slots.push(slot);
            }
            assert_eq!(slot, slots[key]);
            assert_eq!(
                reader.get(slot).unwrap().text.try_string().unwrap(),
                key.to_string()
            );
        }
    }
    // The retained occurrences must still subscribe to the label input.
    lsession.action(ActionsId(1), &[]).unwrap();
    let reader = lsession.reader();
    for (key, &slot) in slots[..12].iter().enumerate() {
        assert_eq!(
            reader.get(slot).unwrap().text.try_string().unwrap(),
            (key + 1).to_string()
        );
    }
}

#[test]
fn bench_core_plan_boot_and_rows() {
    let bench = std::env::var_os("EXACT_HEAP_BENCH").is_some();
    let (lists, static_nodes, derives, row_n, reps) = if bench {
        (80, 1_500, 600, 1_024, 9)
    } else {
        (4, 32, 16, 1_024, 1)
    };

    let plan =
        build_cells_and_styles_plan(lists, static_nodes, derives, true, vec![Value::Number(1.0)]);
    let bytes: &'static [u8] = plan.encode().leak();
    let links = exact_core_link::dynamic(StyleColumn::Ios);

    let mut admit_samples = Vec::with_capacity(reps);
    let mut boot_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let input = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(bytes).unwrap();
        let (admitted, st_admit) =
            measure(|| Admitted::<true, { u32::MAX }>::new(input, links).unwrap());
        admit_samples.push(st_admit);
        let (session, st_boot) = measure(|| {
            admitted
                .boot(1u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
                .unwrap()
        });
        assert!(session.reader().len() as usize > static_nodes);
        boot_samples.push(st_boot);
        drop(session);
    }

    // Cross the capacity boundary with one new key.
    let list_plan = build_keyed_list_plan();
    let lbytes: &'static [u8] = list_plan.encode().leak();
    let llinks = exact_core_link::dynamic(StyleColumn::Web);
    let base_vals: Vec<Value> = (0..row_n).map(|i| Value::Number(i as f64)).collect();
    let grow_vals: Vec<Value> = (0..=row_n).map(|i| Value::Number(i as f64)).collect();
    let mut append_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let linput = PlanInput::decode_mapped::<{ table_id::ALL_MASK }>(lbytes).unwrap();
        let ladmitted = Admitted::<true, { u32::MAX }>::new(linput, llinks).unwrap();
        let mut s = ladmitted
            .boot(2u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
            .unwrap();
        s.action(ActionsId(0), &[Value::list(base_vals.clone())])
            .unwrap();
        let (_, st) = measure(|| {
            s.action(ActionsId(0), &[Value::list(grow_vals.clone())])
                .unwrap();
        });
        assert_eq!(s.reader().len() as usize, row_n + 2);
        // Allow the larger row buffer without a second copy of every old occurrence.
        assert!(st.peak_bytes < 576 * 1024, "{st:?}");
        append_samples.push(st);
    }

    if bench {
        for (name, samples) in [
            ("core_plan_admit_ios_lists_styles", admit_samples),
            ("core_plan_boot_ios_lists_styles", boot_samples),
            ("core_plan_keyed_rows_grow_append", append_samples),
        ] {
            heap::report(name, samples);
        }
    }
}
