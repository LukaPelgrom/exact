use super::*;
use crate::vocab::PropId;
use exact_core::layout_seam::LayoutKind;
use exact_core::style_ir::StylePropId as P;

pub(super) fn fields(list: &List, child: Child) -> Vec<(Field, Option<Value>)> {
    let style = |p, v| (Field::Style(p, true), Some(v));
    let column = |id: PropId, v| {
        (
            Field::Column(id as u16, crate::carried_kind(id as u16).unwrap()),
            Some(v),
        )
    };
    let width = style(P::WIDTH, Value::str("100%"));
    let shrink = style(P::SHRINK, Value::Number(0.));
    match child {
        Child::Space(_, height) => vec![
            width,
            shrink,
            style(P::HEIGHT, Value::Number(height)),
            column(PropId::AccessibilityElementsHidden, Value::Bool(true)),
        ],
        Child::Row(i) => vec![
            width,
            shrink,
            style(P::DISPLAY, Value::str("flex")),
            style(P::FLEX_DIRECTION, Value::str("column")),
            style(P::MIN_WIDTH, Value::Number(0.)),
            style(P::BOX_SIZING, Value::str("border-box")),
            column(PropId::ListItemKey, Value::str(&list.row(i).identity)),
            column(PropId::AccessibilityPosInSet, Value::Number((i + 1) as f64)),
            column(
                PropId::AccessibilitySetSize,
                Value::Number(list.len() as f64),
            ),
            (Field::Role, Some(Value::str("listitem"))),
        ],
    }
}

pub(super) fn view(list: &List, child: Child, children: Vec<Node<Value>>) -> Node<Value> {
    Node {
        row: exact_core_regions::Row {
            key: list.key(child),
            text: None,
            test_id: None,
        },
        declaration: crate::lists::VIEW,
        kind: LayoutKind::Container,
        fields: fields(list, child),
        children,
    }
}
