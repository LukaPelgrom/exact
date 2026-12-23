use exact_core::{
    codec::*,
    layout_seam::{Constraints, LayoutKind},
    style_ir::*,
    CoreFault, CoreSession,
};
use StylePropId as P;
use StyleValue as V;

static FIELDS: &[FieldDesc] = &[
    FieldDesc {
        id: 2,
        wire_kind: WireKind::U32,
        offset: 0,
        max_len: 4,
    },
    FieldDesc {
        id: 5,
        wire_kind: WireKind::Utf8,
        offset: 4,
        max_len: 40,
    },
];
const DESC: TypeDesc = TypeDesc {
    tag: 7,
    version: 1,
    fields: FIELDS,
};

#[test]
fn descriptor_validation_precedes_field_delivery() {
    let mut codec = BinaryCodec::default();
    let fields = [FieldValue::U32(19), FieldValue::Utf8("café")];
    let bytes = codec.encode(&DESC, &fields).unwrap();
    assert_eq!(codec.decode(&DESC, &bytes).unwrap(), fields);
    let before = codec.fields_decoded();
    for (index, byte) in [(2, 2), (14, 0xff), (16, 1), (28, 224), (44, 0xff)] {
        let mut bad = bytes.clone();
        bad[index] = byte;
        let (decoded, count, _, _) = allocations::measure(|| codec.decode(&DESC, &bad));
        assert_eq!(decoded, Err(CoreFault::MalformedRecord));
        assert_eq!(count, 0, "allocated before validating byte {index}");
    }
    for len in 0..bytes.len() {
        assert_eq!(
            codec.decode(&DESC, &bytes[..len]),
            Err(CoreFault::MalformedRecord)
        );
    }
    assert_eq!(codec.fields_decoded(), before);
}

#[test]
fn a_long_record_validates_its_last_field_before_allocating() {
    const FIELDS: [FieldDesc; 9] = {
        let mut fields = [FieldDesc {
            id: 0,
            wire_kind: WireKind::Bool,
            offset: 0,
            max_len: 1,
        }; 9];
        let mut i = 0;
        while i < fields.len() {
            fields[i].id = i as u16;
            fields[i].offset = i as u16;
            i += 1;
        }
        fields
    };
    let desc = TypeDesc {
        fields: &FIELDS,
        ..DESC
    };
    let mut codec = BinaryCodec::default();
    let fields = core::array::from_fn::<_, 9, _>(|i| FieldValue::Bool(i % 2 == 0));
    let mut bytes = codec.encode(&desc, &fields).unwrap();
    assert_eq!(codec.decode(&desc, &bytes).unwrap(), fields);
    *bytes.last_mut().unwrap() = 2;
    let (result, count, _, _) = allocations::measure(|| codec.decode(&desc, &bytes));
    assert_eq!(result, Err(CoreFault::MalformedRecord));
    assert_eq!(count, 0);
}

#[test]
fn a_short_key_only_allocates_the_directory_entry() {
    for len in [0, 22, 23] {
        let mut index = KeyedIndex::new(7);
        let key = &[9; 23][..len];
        let (inserted, count, _, _) = allocations::measure(|| index.insert(key, 4));
        inserted.unwrap();
        assert_eq!(count, 1 + usize::from(len > 22), "key length {len}");
        assert_eq!(index.erase(key), Some(4));
    }
}

#[test]
fn a_wide_style_rule_fits_the_initial_reservation() {
    let mut rule = var(P::HEIGHT, 1, V::MathPx(1, 2f64.to_le_bytes()));
    rule.selector.attribute = Some((2, 3));
    let ir = StyleIr::compile(&[rule]).unwrap();
    let (bytes, count, _, _) = allocations::measure(|| ir.encode());
    assert_eq!(StyleIr::decode(&bytes.unwrap()).unwrap(), ir);
    assert_eq!(count, 1);
}

#[test]
fn malformed_descriptors_and_boolean_discriminants() {
    const BOOL: TypeDesc = TypeDesc {
        tag: 4,
        version: 3,
        fields: &[FieldDesc {
            id: 1,
            wire_kind: WireKind::Bool,
            offset: 0,
            max_len: 1,
        }],
    };
    const BAD: TypeDesc = TypeDesc {
        tag: 4,
        version: 3,
        fields: &[FieldDesc {
            id: 1,
            wire_kind: WireKind::U32,
            offset: 1,
            max_len: 4,
        }],
    };
    let mut c = BinaryCodec::default();
    let mut bytes = c.encode(&BOOL, &[FieldValue::Bool(true)]).unwrap();
    *bytes.last_mut().unwrap() = 2;
    assert_eq!(c.decode(&BOOL, &bytes), Err(CoreFault::MalformedRecord));
    assert_eq!(
        c.encode(&BAD, &[FieldValue::U32(2)]),
        Err(CoreFault::MalformedRecord)
    );
    // A wire directory and its descriptor agree on the misalignment.
    let mut bytes = c
        .encode(&DESC, &[FieldValue::U32(1), FieldValue::Utf8("a")])
        .unwrap();
    static UNALIGNED: &[FieldDesc] = &[
        FieldDesc {
            offset: 1,
            ..FIELDS[0]
        },
        FieldDesc {
            offset: 5,
            ..FIELDS[1]
        },
    ];
    bytes[16] = 1;
    bytes[28] = 5;
    bytes[8] += 1;
    bytes.insert(40, 0);
    assert_eq!(
        c.decode(
            &TypeDesc {
                fields: UNALIGNED,
                ..DESC
            },
            &bytes
        ),
        Err(CoreFault::MalformedRecord)
    );
    assert_eq!(
        c.encode(
            &DESC,
            &[FieldValue::U32(0), FieldValue::Utf8(&"x".repeat(41))]
        ),
        Err(CoreFault::MalformedRecord)
    );
}

#[test]
fn erased_rows_are_aligned_and_collision_chains_survive_deletion_and_reuse() {
    for seed in [0x710e_13fa, 0xc40b_39eb] {
        let desc = TableDesc {
            tag: 38,
            key_size: 8,
            row_size: 128,
            row_align: 128,
        };
        let mut table = ByteTable::new(desc, seed).unwrap();
        let mut index = KeyedIndex::new(seed);
        for i in 0u64..2048 {
            let key = (i << 40).to_le_bytes();
            table.insert(&key, &[i as u8; 128]).unwrap();
            index.insert(&key, i as usize).unwrap();
        }
        for i in (0u64..2048).step_by(3) {
            let key = (i << 40).to_le_bytes();
            assert_eq!(index.erase(&key), Some(i as usize));
            table.erase(&key).unwrap();
            let mut delta = Vec::new();
            table.encode_delta(&key, &mut delta).unwrap();
            assert_eq!(&delta[..3], &[38, 0, 0]);
            assert_eq!(&delta[3..], key);
        }
        for i in 0u64..2048 {
            let key = (i << 40).to_le_bytes();
            if i % 3 == 0 {
                assert_eq!(table.lookup(&key), None);
                assert_eq!(index.lookup(&key), None);
                table.insert(&key, &[9; 128]).unwrap();
            } else {
                assert_eq!(table.lookup(&key).unwrap(), [i as u8; 128]);
                assert_eq!(index.lookup(&key), Some(i as usize));
            }
            assert_eq!(table.lookup(&key).unwrap().as_ptr().align_offset(128), 0);
            table.update(&key, &[42; 128]).unwrap();
            let mut copy = [0; 128];
            table.copy(&key, &mut copy).unwrap();
            assert_eq!(copy, [42; 128]);
            let mut delta = Vec::new();
            table.encode_delta(&key, &mut delta).unwrap();
            assert_eq!(delta[2], 1);
            assert_eq!(&delta[11..], copy);
        }
        assert_eq!(
            table.insert(&[0; 8], &[0; 128]),
            Err(CoreFault::MalformedRecord)
        );
        assert_eq!(table.update(&[0; 8], &[]), Err(CoreFault::MalformedRecord));
        assert!(ByteTable::new(
            TableDesc {
                row_align: 3,
                ..desc
            },
            seed
        )
        .is_err());
    }
}
fn declaration(property: P, value: V) -> StyleRule {
    StyleRule {
        selector: Selector::default(),
        specificity: 1,
        order: 0,
        property,
        operand: StyleOperand::Value(value),
    }
}
fn var(property: P, token: u16, fallback: V) -> StyleRule {
    StyleRule {
        operand: StyleOperand::Var {
            token,
            fallback: Some(fallback),
        },
        ..declaration(property, fallback)
    }
}
fn site(rules: &[StyleRule]) -> StyleSite {
    let ir = StyleIr::compile(rules).unwrap();
    let decoded = StyleIr::decode(&ir.encode().unwrap()).unwrap();
    assert_eq!(ir, decoded);
    StyleSite::new(decoded)
}

#[test]
fn cascade_inherits_at_the_provider_resolves_variables_and_cuts_equal_values() {
    let mut s = CoreSession::new(2);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let mut active = declaration(P::COLOR, V::Color(99));
    active.selector.hover = true;
    active.specificity = 3;
    let parent = site(&[
        active,
        declaration(P::COLOR, V::Color(1)),
        declaration(P::FONT_SIZE, V::Length(800)),
        declaration(P::DIRECTION, V::Direction(Direction::Rtl)),
        declaration(P::custom(1).unwrap(), V::Length(24)),
        var(P::custom(2).unwrap(), 1, V::Length(14)),
    ]);
    let child = site(&[
        var(P::WIDTH, 2, V::Length(10)),
        var(P::HEIGHT, 5, V::Percent(5000)),
        declaration(P::custom(1).unwrap(), V::Length(33)),
        var(P::custom(5).unwrap(), 6, V::Length(11)),
        var(P::custom(6).unwrap(), 5, V::Length(12)),
    ]);
    let (root, node, opaque) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(400, 2000),
                parent,
            )?;
            let node = t.layout_node(
                "",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                child,
            )?;
            let own_color = site(&[
                StyleRule {
                    order: 5,
                    ..declaration(P::COLOR, V::Color(78))
                },
                StyleRule {
                    order: 3,
                    ..declaration(P::COLOR, V::Color(77))
                },
            ]);
            Ok((
                root,
                node,
                t.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    own_color,
                )?,
            ))
        })
        .unwrap();
    let computed = s.computed_style(node).unwrap();
    assert_eq!(
        (computed.width, computed.height),
        (V::Length(24), V::Percent(5000))
    );
    assert_eq!(computed.token(5), None);
    assert_eq!(
        (computed.color, computed.direction, computed.font_size),
        (1, Direction::Rtl, 800)
    );
    drop(computed);
    s.turn(|t| t.selector_state(root, StateChange::Hover(true)))
        .unwrap();
    assert_eq!(s.computed_style(node).unwrap().color, 99);
    assert_eq!(s.computed_style(opaque).unwrap().color, 78);
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().restyle_visits, 2);
    assert_eq!(s.layout_counters().nodes_measured, 0);
    s.turn(|t| t.selector_state(root, StateChange::Hover(true)))
        .unwrap();
    assert_eq!(s.layout_counters().restyle_visits, 0);
}

#[test]
fn last_child_and_attribute_equality_invalidate_their_subscribers() {
    let mut last = declaration(P::HEIGHT, V::Length(200));
    last.selector.last_child = true;
    let mut attr = declaration(P::HEIGHT, V::Length(300));
    attr.order = 1;
    attr.selector.attribute = Some((7, 9));
    attr.selector.focus = true;
    let style = site(&[last, attr]);
    let mut s = CoreSession::new(9);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let (parent, a) = s
        .turn(|t| {
            let p = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                StyleSite::default(),
            )?;
            Ok((
                p,
                t.layout_node(
                    "",
                    Some(p),
                    LayoutKind::Text,
                    Constraints::default(),
                    style.clone(),
                )?,
            ))
        })
        .unwrap();
    assert_eq!(s.computed_style(a).unwrap().height, V::Length(200));
    let b = s
        .turn(|t| {
            t.layout_node(
                "",
                Some(parent),
                LayoutKind::Text,
                Constraints::default(),
                style,
            )
        })
        .unwrap();
    assert_eq!(s.computed_style(a).unwrap().height, V::Auto);
    assert_eq!(s.computed_style(b).unwrap().height, V::Length(200));
    s.turn(|t| t.selector_state(a, StateChange::Attribute(7, Some(9))))
        .unwrap();
    assert_eq!(s.layout_counters().restyle_visits, 0);
    s.turn(|t| t.selector_state(a, StateChange::Focus(true)))
        .unwrap();
    assert_eq!(s.computed_style(a).unwrap().height, V::Length(300));
    s.turn(|t| t.selector_state(a, StateChange::Attribute(7, Some(10))))
        .unwrap();
    assert_eq!(s.computed_style(a).unwrap().height, V::Auto);
    s.turn(|t| t.remove(b)).unwrap();
    assert_eq!(s.computed_style(a).unwrap().height, V::Length(200));
    #[cfg(debug_assertions)]
    assert_eq!(s.layout_counters().restyle_visits, 1);
}

#[test]
fn malformed_style_streams_reject_unknown_units_widths_predicates_and_calc_ops() {
    let rules = [declaration(
        P::WIDTH,
        V::Calc(CalcExpr {
            length: 64,
            basis_points: 2500,
        }),
    )];
    let bytes = StyleIr::compile(&rules).unwrap().encode().unwrap();
    for (i, v) in [
        (3, 0),
        (4, 2),
        (8, 0xff),
        (12, 3),
        (20, 99),
        (22, 16),
        (23, 4),
        (24, 3),
    ] {
        let mut bad = bytes.clone();
        bad[i] = v;
        assert_eq!(StyleIr::decode(&bad), Err(CoreFault::MalformedStyle));
    }
    let mut bad = bytes.clone();
    bad[23] = 1; // Fixed-width length followed by the rest of a calc instruction.
    assert_eq!(StyleIr::decode(&bad), Err(CoreFault::MalformedStyle));
    for n in 0..bytes.len() {
        assert_eq!(StyleIr::decode(&bytes[..n]), Err(CoreFault::MalformedStyle));
    }
    for invalid in [
        declaration(P(12), V::Auto),
        declaration(P::WIDTH, V::Color(0)),
        var(P::FONT_SIZE, 1, V::Color(0)),
    ] {
        assert_eq!(StyleIr::compile(&[invalid]), Err(CoreFault::MalformedStyle));
    }
    assert_eq!(
        CalcExpr {
            length: -32,
            basis_points: 2500
        }
        .evaluate(1024),
        Ok(224)
    );
}

#[test]
fn unused_descriptors_and_unrelated_style_sites_have_flat_work() {
    for n in [10, 100, 1000, 10_000] {
        let descriptors: Vec<_> = (0..=n)
            .map(|i| TypeDesc {
                tag: i as u16,
                ..DESC
            })
            .collect();
        // The plan directly selects its descriptor. Launch has no registration step.
        let mut codec = BinaryCodec::default();
        assert_eq!(codec.fields_decoded(), 0);
        let active = &descriptors[n / 2];
        let fields = [FieldValue::U32(7), FieldValue::Utf8("ok")];
        assert_eq!(
            codec
                .decode(active, &codec.encode(active, &fields).unwrap())
                .unwrap(),
            fields
        );
        assert_eq!(
            codec.fields_decoded(),
            if cfg!(debug_assertions) { 2 } else { 0 }
        );

        let hover = StyleRule {
            selector: Selector {
                hover: true,
                ..Selector::default()
            },
            ..declaration(P::WIDTH, V::Length(768))
        };
        let focus = StyleRule {
            selector: Selector {
                focus: true,
                ..Selector::default()
            },
            ..declaration(P::COLOR, V::Color(123))
        };
        let site = site(&[hover, focus]);
        let mut s = CoreSession::new(n as u64);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let target = s
            .turn(|t| {
                let mut target = None;
                for i in 0..=n {
                    let id = t.layout_node(
                        "one",
                        None,
                        LayoutKind::Text,
                        Constraints::new(6400, 6400),
                        site.clone(),
                    )?;
                    if i == n / 2 {
                        target = Some(id);
                    }
                }
                Ok(target.unwrap())
            })
            .unwrap();
        for event in [StateChange::Hover(true), StateChange::Focus(true)] {
            s.turn(|t| t.selector_state(target, event)).unwrap();
            #[cfg(debug_assertions)]
            {
                let c = s.layout_counters();
                // A hover restyles the root: its viewport, which places it, lays it
                // out as its one child. A focus changes no style a layout reads.
                let restyled = u64::from(matches!(event, StateChange::Hover(_)));
                assert_eq!(c.restyle_visits, 1);
                assert_eq!(c.child_visits, restyled);
                assert_eq!(c.nodes_measured, restyled);
            }
        }
        let style = s.computed_style(target).unwrap();
        assert_eq!((style.width, style.color), (V::Length(768), 123));
        drop(style);
        s.turn(|t| t.set_style_value(target, P::WIDTH, Some(StyleOperand::Value(V::Length(900)))))
            .unwrap();
        #[cfg(debug_assertions)]
        {
            // The root's viewport lays it out as its one child.
            let c = s.layout_counters();
            assert_eq!(
                (c.restyle_visits, c.nodes_measured, c.child_visits),
                (1, 1, 1)
            );
        }
        assert_eq!(
            s.reader().get(target).unwrap().layout.unwrap().rect.width,
            900
        );
        s.turn(|t| t.set_style_value(target, P::WIDTH, None))
            .unwrap();
        assert_eq!(s.computed_style(target).unwrap().width, V::Length(768));
    }
}
#[test]
fn typed_record_borrows_variable_fields_after_validation() {
    const RECORD: TypeDesc = TypeDesc {
        tag: 88,
        version: 5,
        fields: &[
            FieldDesc {
                id: 1,
                wire_kind: WireKind::Bool,
                offset: 0,
                max_len: 1,
            },
            FieldDesc {
                id: 2,
                wire_kind: WireKind::I64,
                offset: 8,
                max_len: 8,
            },
            FieldDesc {
                id: 3,
                wire_kind: WireKind::Bytes,
                offset: 16,
                max_len: 6,
            },
        ],
    };
    let fields = [
        FieldValue::Bool(false),
        FieldValue::I64(i64::MIN),
        FieldValue::Bytes(&[0xff, 0, 18]),
    ];
    let mut c = BinaryCodec::default();
    let bytes = c.encode(&RECORD, &fields).unwrap();
    assert_eq!(c.decode(&RECORD, &bytes).unwrap(), fields);
    for index in [0, 4, 6, 8, 12, 15, 20, 40] {
        let mut invalid = bytes.clone();
        invalid[index] ^= 1;
        assert!(matches!(
            BinaryCodec::validate(&RECORD, &invalid),
            Err(CoreFault::MalformedRecord)
        ));
    }
}

#[test]
fn loader_rejects_a_sorted_subscription_to_the_wrong_predicate() {
    let hover = StyleRule {
        selector: Selector {
            hover: true,
            ..Selector::default()
        },
        ..declaration(P::WIDTH, V::Auto)
    };
    let focus = StyleRule {
        selector: Selector {
            focus: true,
            ..Selector::default()
        },
        order: 1,
        ..hover
    };
    let bytes = StyleIr::compile(&[hover, focus]).unwrap().encode().unwrap();
    let mut invalid = bytes.clone();
    let index = invalid.len() - 16;
    // Both rule ordinals are in range. The sorted inverse maps each state
    // to the other declaration, which would silently miss invalidations.
    invalid[index + 4] = 1;
    invalid[index + 12] = 0;
    assert_eq!(StyleIr::decode(&invalid), Err(CoreFault::MalformedStyle));
    let mut reversed = bytes;
    reversed[16..20].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(StyleIr::decode(&reversed), Err(CoreFault::MalformedStyle));
}

#[test]
fn custom_property_chains_have_bounded_resolution_work() {
    let mut readings = Vec::new();
    for n in [10u16, 100, 1000] {
        let mut s = CoreSession::new(1);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let mut rules: Vec<_> = (0..n - 1)
            .map(|i| var(P::custom(i).unwrap(), i + 1, V::Length(1)))
            .collect();
        rules.push(declaration(P::custom(n - 1).unwrap(), V::Length(640)));
        rules.push(var(P::HEIGHT, 0, V::Length(1)));
        let site = site(&rules);
        let id = s
            .turn(|t| {
                t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(6400, 6400),
                    site,
                )
            })
            .unwrap();
        assert_eq!(s.reader().get(id).unwrap().layout.unwrap().rect.height, 640);
        let work = s.layout_counters().custom_property_steps;
        readings.push((u64::from(n), work));
    }
    #[cfg(debug_assertions)]
    assert!(
        readings
            .iter()
            .all(|&(n, work)| work > 0 && work <= 8 * n * (1 + u64::from(n.ilog2()))),
        "{readings:?}"
    );
    println!("Custom property steps {readings:?}");
}

#[test]
fn custom_property_chains_preserve_cycle_and_fallback_values() {
    for n in [10u16, 100, 1000] {
        for tail in [None, Some(0), Some(n / 2), Some(n - 1)] {
            let mut rules: Vec<_> = (0..n)
                .rev()
                .map(|i| {
                    let target = if i + 1 < n { i + 1 } else { tail.unwrap_or(n) };
                    var(P::custom(i).unwrap(), target, V::Length(i32::from(i)))
                })
                .collect();
            // A later declaration at the same cascade rank wins.
            rules.insert(0, declaration(P::custom(0).unwrap(), V::Length(-1)));
            let mut s = CoreSession::new(1);
            s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
            let ir = site(&rules);
            let id = s
                .turn(|t| {
                    t.layout_node(
                        "",
                        None,
                        LayoutKind::Container,
                        Constraints::new(6400, 6400),
                        ir,
                    )
                })
                .unwrap();
            let style = s.computed_style(id).unwrap();
            for i in 0..n {
                let expected = match tail {
                    Some(first) if i >= first => None,
                    Some(first) => Some(V::Length(i32::from(first) - 1)),
                    None => Some(V::Length(i32::from(n) - 1)),
                };
                assert_eq!(
                    style.token(i),
                    expected,
                    "length {n}, cycle {tail:?}, token {i}"
                );
            }
            #[cfg(debug_assertions)]
            {
                let count = u64::from(n);
                assert!(
                    s.layout_counters().custom_property_steps
                        <= 8 * count * u64::from(1 + n.ilog2())
                );
            }
        }
    }
}

#[test]
fn custom_property_chains_match_a_plain_cascade_on_drawn_declarations() {
    const NAMES: u16 = 8;

    // Start a new walk for each name. Search all declarations for the winner at
    // each hop. A repeated name discards fallbacks from that cycle only.
    fn resolve(start: u16, rules: &[StyleRule], inherited: &[Option<V>]) -> Option<V> {
        let mut token = start;
        let mut path = Vec::<(u16, Option<V>)>::new();
        let value = loop {
            if let Some(cycle) = path.iter().position(|entry| entry.0 == token) {
                path.truncate(cycle);
                break None;
            }
            let winner = rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.property == P::custom(token).unwrap())
                .max_by_key(|(index, r)| (r.specificity, r.order, *index));
            match winner.map(|(_, r)| r.operand) {
                None => break inherited.get(usize::from(token)).copied().flatten(),
                Some(StyleOperand::Value(v) | StyleOperand::Implied(v)) => break Some(v),
                Some(StyleOperand::Var {
                    token: next,
                    fallback,
                }) => {
                    path.push((token, fallback));
                    token = next;
                }
            }
        };
        value.or_else(|| path.into_iter().rev().find_map(|(_, fallback)| fallback))
    }

    for seed in 1..=256u64 {
        let mut bits = seed;
        let mut draw = |n: u16| {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            (bits % u64::from(n)) as u16
        };
        let mut declarations = || {
            (0..draw(24))
                .map(|_| {
                    let property = P::custom(draw(NAMES)).unwrap();
                    let value = V::Length(i32::from(draw(256)));
                    let operand = if draw(3) == 0 {
                        StyleOperand::Value(value)
                    } else {
                        StyleOperand::Var {
                            token: draw(NAMES + 2),
                            fallback: (draw(2) == 0).then_some(value),
                        }
                    };
                    StyleRule {
                        specificity: draw(3),
                        order: u32::from(draw(4)),
                        operand,
                        ..declaration(property, value)
                    }
                })
                .collect::<Vec<_>>()
        };
        let parent = declarations();
        let mut child = declarations();
        let inline = declarations();
        let mut s = CoreSession::new(seed);
        s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
        let (root, id) = s
            .turn(|t| {
                let root = t.layout_node(
                    "",
                    None,
                    LayoutKind::Container,
                    Constraints::new(6400, 6400),
                    site(&parent),
                )?;
                let id = t.layout_node(
                    "",
                    Some(root),
                    LayoutKind::Text,
                    Constraints::default(),
                    site(&child),
                )?;
                for rule in &inline {
                    t.set_style_value(id, rule.property, Some(rule.operand))?;
                }
                Ok((root, id))
            })
            .unwrap();
        child.extend(inline.into_iter().map(|r| StyleRule {
            specificity: u16::MAX,
            order: 0,
            ..r
        }));
        let inherited: Vec<_> = (0..NAMES).map(|t| resolve(t, &parent, &[])).collect();
        for token in 0..NAMES {
            assert_eq!(
                s.computed_style(root).unwrap().token(token),
                inherited[usize::from(token)],
                "parent {seed}, token {token}"
            );
            assert_eq!(
                s.computed_style(id).unwrap().token(token),
                resolve(token, &child, &inherited),
                "child {seed}, token {token}"
            );
        }
    }
}

#[test]
fn relative_lengths_use_the_final_font_and_keep_inherited_values_on_removal() {
    let em_props = [
        P::WIDTH,
        P::HEIGHT,
        P::MIN_WIDTH,
        P::MIN_HEIGHT,
        P::MAX_WIDTH,
        P::MAX_HEIGHT,
        P::PAD_TOP,
        P::PAD_RIGHT,
        P::PAD_BOTTOM,
        P::PAD_LEFT,
        P::MARGIN_TOP,
    ];
    let mut child_rules: Vec<StyleRule> = em_props
        .iter()
        .enumerate()
        .map(|(i, &prop)| declaration(prop, V::Em(((i + 1) as f32 * 0.5).to_bits())))
        .collect();
    child_rules.extend([
        declaration(P::FONT_SIZE, V::Points(20.0f32.to_bits())),
        declaration(P::custom(0).unwrap(), V::Color(0xaabb_ccff)),
        var(P::MARGIN_RIGHT, 2, V::Em(1.25f32.to_bits())),
    ]);
    let parent_rules = [
        declaration(P::custom(0).unwrap(), V::Color(0x1122_33ff)),
        declaration(P::custom(1).unwrap(), V::Color(0x4455_66ff)),
        declaration(P::WHITE_SPACE, V::Keyword(2)),
        declaration(P::POINTER_EVENTS, V::Keyword(0)),
    ];
    let mut s = CoreSession::new(99);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let child = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                LayoutKind::Container,
                Constraints::new(6400, 6400),
                site(&parent_rules),
            )?;
            let child = t.layout_node(
                "hi",
                Some(root),
                LayoutKind::Text,
                Constraints::default(),
                site(&child_rules),
            )?;
            t.set_style_value(
                child,
                P::MARGIN_BOTTOM,
                Some(StyleOperand::Value(V::Length(128))),
            )?;
            t.set_style_value(
                child,
                P::MARGIN_LEFT,
                Some(StyleOperand::Value(V::Length(256))),
            )?;
            Ok(child)
        })
        .unwrap();
    let st = s.computed_style(child).unwrap();
    assert_eq!(st.width, V::Points(10.0f32.to_bits()));
    assert_eq!(st.margin[0], V::Points(110.0f32.to_bits()));
    assert_eq!(st.margin[2], V::Length(128));
    assert_eq!(st.margin[3], V::Length(256));
    assert_eq!(st.token(0), Some(V::Color(0xaabb_ccff)));
    assert_eq!(st.token(1), Some(V::Color(0x4455_66ff)));
    assert_eq!(st.measurement_typography().unwrap().whitespace, 2);
    assert_eq!(st.interactive(), Some(false));
    drop(st);

    s.turn(|t| t.set_style_value(child, P::MARGIN_BOTTOM, None))
        .unwrap();
    let st = s.computed_style(child).unwrap();
    assert_eq!(st.margin[2], V::Length(0));
    assert_eq!(st.margin[3], V::Length(256));
    assert_eq!(st.margin[1], V::Points(25.0f32.to_bits()));
    assert_eq!(st.measurement_typography().unwrap().whitespace, 2);
}

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

#[test]
fn repeated_selector_and_inline_writes_skip_the_layout_preimage() {
    let mut s = CoreSession::new(1);
    s.set_layout_factory(Some(exact_core_layout::driver_all_without_inline));
    let mut rule = declaration(P::COLOR, V::Color(9));
    rule.selector.attribute = Some((7, 3));
    let id = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                LayoutKind::Text,
                Constraints::new(640, 640),
                site(&[rule]),
            )
        })
        .unwrap();
    let write = |t: &mut exact_core::Turn<'_>| {
        t.selector_state(id, StateChange::Attribute(7, Some(3)))?;
        t.set_style_value(id, P::WIDTH, Some(StyleOperand::Value(V::Length(400))))
    };
    s.turn(write).unwrap();
    let epoch = s.reader().epoch();
    let (result, count, _, _) = allocations::measure(|| s.turn(write));
    result.unwrap();
    assert_eq!(s.reader().epoch(), epoch);
    assert_eq!(count, 0);
}

#[test]
fn signed_adjustment_round_trips_without_changing_legacy_padding() {
    for value in [
        V::SafePadding([0, 1, 1024, u16::MAX]),
        V::SafeAdjustment(4, [i16::MIN, 0, -1280, i16::MAX]),
        V::ControllerAdjustment(4, [i16::MIN, 0, -1280, i16::MAX]),
    ] {
        let ir = StyleIr::compile(&[declaration(P::SAFE_AREA, value)]).unwrap();
        let encoded = ir.encode().unwrap();
        assert_eq!(StyleIr::decode(&encoded).unwrap(), ir);
        for n in 0..encoded.len() {
            assert_eq!(
                StyleIr::decode(&encoded[..n]),
                Err(CoreFault::MalformedStyle)
            );
        }
        assert!(StyleIr::compile(&[declaration(P::PAD_BOTTOM, value)]).is_err());
    }
    let invalid = declaration(P::SAFE_AREA, V::SafeAdjustment(64, [0; 4]));
    assert!(StyleIr::compile(&[invalid]).is_err());
    assert!(core::mem::size_of::<V>() <= 12);
}
