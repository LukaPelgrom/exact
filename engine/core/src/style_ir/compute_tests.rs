use super::super::*;
use crate::{layout_seam::Constraints, CoreSession};

fn rule(p: StylePropId, v: StyleValue) -> StyleRule {
    StyleRule {
        selector: Selector::default(),
        specificity: 0,
        order: 0,
        property: p,
        operand: StyleOperand::Value(v),
    }
}

include!("border_tests.rs");
include!("literal_tests.rs");

#[test]
fn bitmask_cascade_and_mount_memo_match_fresh_styles_and_invalidate() {
    let card = StyleSite::new(
        StyleIr::compile(&[
            rule(StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
            rule(
                StylePropId::FLEX_DIRECTION,
                StyleValue::FlexDirection(FlexDirection::Column),
            ),
            rule(StylePropId::PAD_TOP, StyleValue::Length(8 * 64)),
            rule(StylePropId::COLOR, StyleValue::Color(0x1122_33ff)),
            StyleRule {
                selector: Selector {
                    last_child: true,
                    ..Selector::default()
                },
                specificity: 1,
                order: 1,
                property: StylePropId::PAD_BOTTOM,
                operand: StyleOperand::Value(StyleValue::Length(16 * 64)),
            },
        ])
        .unwrap(),
    );
    let empty = StyleSite::default();
    let space = Constraints::new(400 * 64, 800 * 64);
    let mut s = CoreSession::new(1);
    s.set_layout_driver(Some(alloc::boxed::Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let (root, c0, c1, leaf0, leaf1) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                crate::layout_seam::LayoutKind::Container,
                space,
                empty.clone(),
            )?;
            let c0 = t.layout_node(
                "",
                Some(root),
                crate::layout_seam::LayoutKind::Container,
                Constraints::default(),
                card.clone(),
            )?;
            let l0 = t.layout_node(
                "a",
                Some(c0),
                crate::layout_seam::LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            let c1 = t.layout_node(
                "",
                Some(root),
                crate::layout_seam::LayoutKind::Container,
                Constraints::default(),
                card.clone(),
            )?;
            let l1 = t.layout_node(
                "b",
                Some(c1),
                crate::layout_seam::LayoutKind::Text,
                Constraints::default(),
                empty.clone(),
            )?;
            Ok((root, c0, c1, l0, l1))
        })
        .unwrap();
    // c0 lost :last-child when c1 mounted; c1 kept :last-child; leaf0 & leaf1 inherit color.
    assert_eq!(
        s.computed_style(c0).unwrap().padding[2],
        StyleValue::Length(0)
    );
    assert_eq!(
        s.computed_style(c1).unwrap().padding[2],
        StyleValue::Length(16 * 64)
    );
    assert_eq!(s.computed_style(leaf0).unwrap().color, 0x1122_33ff);
    assert_eq!(
        *s.computed_style(leaf0).unwrap(),
        *s.computed_style(leaf1).unwrap()
    );
    // Changing body font invalidates the mount memo and propagates cleanly.
    let body20 = BodyFont::at(20.).unwrap().unwrap();
    s.turn(|t| t.set_body_font(&[root], body20)).unwrap();
    let c2 = s
        .turn(|t| {
            t.layout_node(
                "",
                Some(root),
                crate::layout_seam::LayoutKind::Container,
                Constraints::default(),
                card.clone(),
            )
        })
        .unwrap();
    assert_eq!(s.computed_style(c2).unwrap().font_size, 20 * 64);
}

#[test]
fn length_ramp_wire_checks_the_row_and_property() {
    let value = StyleValue::LengthRamp(0);
    let ir = StyleIr::compile(&[rule(StylePropId::WIDTH, value)]).unwrap();
    let encoded = ir.encode().unwrap();
    assert_eq!(ir.rules, StyleIr::decode(&encoded).unwrap().rules);
    assert!(StyleIr::compile(&[rule(StylePropId::FONT_SIZE, value)]).is_err());
    assert!(
        StyleIr::compile(&[rule(StylePropId::WIDTH, StyleValue::LengthRamp(u8::MAX))]).is_err()
    );
}

#[test]
fn rem_line_height_preserves_the_multiple_and_rejects_invalid_operands() {
    let prop = StylePropId::LINE_HEIGHT;
    let value = literal::value(prop, literal::Literal::Str("1.5rem")).unwrap();
    assert_eq!(value, StyleValue::Rem(1.5f32.to_bits()));
    for operand in [value, StyleValue::Math(1)] {
        let ir = StyleIr::compile(&[rule(prop, operand)]).unwrap();
        assert_eq!(
            StyleIr::decode(&ir.encode().unwrap()).unwrap().rules,
            ir.rules
        );
    }
    assert!(StyleIr::compile(&[rule(prop, StyleValue::Math(0))]).is_err());
    for n in [-1., f32::NAN, f32::INFINITY] {
        assert!(StyleIr::compile(&[rule(prop, StyleValue::Rem(n.to_bits()))]).is_err());
    }
}

#[test]
fn rem_length_resolves_against_root_body_font_and_roundtrips_wire() {
    let parsed = literal::value(StylePropId::MAX_WIDTH, literal::Literal::Str("42rem"))
        .expect("42rem should parse");
    assert_eq!(parsed, StyleValue::Rem(42.0f32.to_bits()));
    let ir = StyleIr::compile(&[rule(StylePropId::MAX_WIDTH, parsed)]).unwrap();
    let encoded = ir.encode().unwrap();
    let decoded = StyleIr::decode(&encoded).unwrap();
    assert_eq!(ir.rules, decoded.rules);
    let site = StyleSite::new(decoded);
    let mut s = CoreSession::new(1);
    s.set_layout_driver(Some(alloc::boxed::Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let _node = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                crate::layout_seam::LayoutKind::Container,
                Constraints::new(1000 * 64, 1000 * 64),
                site,
            )
        })
        .unwrap();
    let parsed_w = literal::value(StylePropId::WIDTH, literal::Literal::Str("10rem"))
        .expect("10rem should parse");
    let ir_w = StyleIr::compile(&[rule(StylePropId::WIDTH, parsed_w)]).unwrap();
    let node_w = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                crate::layout_seam::LayoutKind::Container,
                Constraints::new(1000 * 64, 1000 * 64),
                StyleSite::new(ir_w),
            )
        })
        .unwrap();
    assert_eq!(
        s.computed_style(node_w).unwrap().width,
        StyleValue::Points((10.0f32 * BodyFont::default().points()).to_bits())
    );
    // `font-size` in `rem` resolves against root body font rather than hitting the `em` suffix arm.
    let parsed_fs = literal::value(StylePropId::FONT_SIZE, literal::Literal::Str("0.66rem"))
        .expect("0.66rem font-size should parse");
    assert_eq!(parsed_fs, StyleValue::Rem(0.66f32.to_bits()));
    let ir_fs = StyleIr::compile(&[rule(StylePropId::FONT_SIZE, parsed_fs)]).unwrap();
    let node_fs = s
        .turn(|t| {
            t.layout_node(
                "",
                None,
                crate::layout_seam::LayoutKind::Text,
                Constraints::new(1000 * 64, 1000 * 64),
                StyleSite::new(ir_fs),
            )
        })
        .unwrap();
    let expected_pts = 0.66f32 * BodyFont::default().points();
    let expected_units = (f64::from(expected_pts) * 64.0).round() as i32;
    assert_eq!(s.computed_style(node_fs).unwrap().font_size, expected_units);
}

#[test]
fn custom_tokens_share_across_children_cow_on_extension_and_memoize_mounts() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ComputedStyle>();
    let root_ir = StyleIr::compile(&[
        rule(StylePropId::custom(1).unwrap(), StyleValue::Length(24 * 64)),
        rule(StylePropId::custom(2).unwrap(), StyleValue::Length(48 * 64)),
    ])
    .unwrap();
    let plain_child = StyleSite::new(
        StyleIr::compile(&[StyleRule {
            selector: Selector::default(),
            specificity: 1,
            order: 0,
            property: StylePropId::WIDTH,
            operand: StyleOperand::Var {
                token: 1,
                fallback: None,
            },
        }])
        .unwrap(),
    );
    let ext_child = StyleSite::new(
        StyleIr::compile(&[
            StyleRule {
                selector: Selector::default(),
                specificity: 1,
                order: 0,
                property: StylePropId::HEIGHT,
                operand: StyleOperand::Var {
                    token: 2,
                    fallback: None,
                },
            },
            rule(StylePropId::SAFE_AREA, StyleValue::Keyword(7)),
        ])
        .unwrap(),
    );
    let space = Constraints::new(800 * 64, 600 * 64);
    let mut s = CoreSession::new(64);
    s.set_layout_driver(Some(alloc::boxed::Box::new(
        crate::layout_seam::tests::MockDriver::default(),
    )));
    let (root, children, ext) = s
        .turn(|t| {
            let root = t.layout_node(
                "",
                None,
                crate::layout_seam::LayoutKind::Container,
                space,
                StyleSite::new(root_ir),
            )?;
            let mut kids = alloc::vec::Vec::new();
            for _ in 0..12 {
                kids.push(t.layout_node(
                    "row",
                    Some(root),
                    crate::layout_seam::LayoutKind::Text,
                    space,
                    plain_child.clone(),
                )?);
            }
            let ext = t.layout_node(
                "ext",
                Some(root),
                crate::layout_seam::LayoutKind::Container,
                space,
                ext_child,
            )?;
            Ok((root, kids, ext))
        })
        .unwrap();
    let root_style = s.computed_style(root).unwrap();
    assert_eq!(root_style.extension(StylePropId::SAFE_AREA), None);
    for &kid in &children {
        let ks = s.computed_style(kid).unwrap();
        assert!(core::ptr::eq(
            root_style.custom_tokens(),
            ks.custom_tokens()
        ));
        assert_eq!(ks.width, StyleValue::Length(24 * 64));
        assert_eq!(ks.token(1), Some(StyleValue::Length(24 * 64)));
        assert_eq!(ks.extension(StylePropId::SAFE_AREA), None);
    }
    let ext_style = s.computed_style(ext).unwrap();
    assert_eq!(ext_style.height, StyleValue::Length(48 * 64));
    assert_eq!(ext_style.token(2), Some(StyleValue::Length(48 * 64)));
    assert_eq!(
        ext_style.extension(StylePropId::SAFE_AREA),
        Some(StyleValue::Keyword(7))
    );
    assert_eq!(s.layout.mount_cascades, 3);
}
