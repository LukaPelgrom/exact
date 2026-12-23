//! A control change costs nothing for a chart it does not feed, and a refused one leaves the
//! widget as it was (`LLP 1222.000` D2).

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use allocations::measure;
use exact_core::sub_arena::{SubArenaId, SubArenaQuota};
use exact_sdui_host::{WidgetHost, WidgetRegion};
use exact_sdui_wire::{
    try_encode_frame, AssignOp, BinaryOp, CellDef, FormulaExpr, Frame, InterpPart, NodeAction,
    NodeAttr, NodeKind, Profile, ScalarValue, SeriesDef, WireError, WireNode,
};

const LEVEL: u16 = 0;
const NOTE: u16 = 1;
const FIXED: u16 = 2;

fn node(parent: u16, kind: NodeKind, attrs: Vec<NodeAttr>, action: NodeAction) -> WireNode {
    WireNode {
        parent,
        kind,
        template_id: 1,
        style_rule: 0,
        attrs,
        action,
    }
}

fn text(expr: FormulaExpr) -> Vec<NodeAttr> {
    vec![NodeAttr::TextSink { sink: 0, expr }]
}

fn cell(name: &str, init: ScalarValue) -> CellDef {
    CellDef {
        name: name.into(),
        init,
    }
}

/// A button that raises the level and sets `note`, and may also emit it.
fn note_button(note: &str, emits: bool) -> WireNode {
    let assign = |target_cell, value| AssignOp {
        target_cell,
        expr: FormulaExpr::Lit(value),
    };
    let action = NodeAction::Local {
        assignments: vec![
            assign(LEVEL, ScalarValue::Number(9.0)),
            assign(NOTE, ScalarValue::Str(note.into())),
        ],
        emit: emits.then(|| {
            (
                "noted".into(),
                vec![("note".into(), FormulaExpr::Cell(NOTE))],
            )
        }),
    };
    node(0, NodeKind::Button, vec![], action)
}

/// A widget with a chart of `points` points of `y_expr`, followed by `buttons`.
fn mounted(
    quota: SubArenaQuota,
    points: u16,
    y_expr: FormulaExpr,
    buttons: Vec<WireNode>,
) -> (WidgetHost, WidgetRegion) {
    let chart = NodeAttr::ChartSpec {
        mark: 0,
        series_idx: 0,
    };
    let note = FormulaExpr::Interp(vec![InterpPart::Expr(FormulaExpr::Cell(NOTE))]);
    let mut nodes = vec![
        node(u16::MAX, NodeKind::Column, vec![], NodeAction::None),
        node(
            0,
            NodeKind::Text,
            text(FormulaExpr::Cell(LEVEL)),
            NodeAction::None,
        ),
        node(0, NodeKind::Text, text(note), NodeAction::None),
        node(0, NodeKind::Chart, vec![chart], NodeAction::None),
    ];
    nodes.extend(buttons);
    let number = |v| FormulaExpr::Lit(ScalarValue::Number(v));
    let frame = Frame::Skeleton {
        skeleton_id: 7,
        version: 1,
        cells: vec![
            cell("level", ScalarValue::Number(1.0)),
            cell("note", ScalarValue::Str(String::new())),
            cell("fixed", ScalarValue::Number(3.0)),
        ],
        tables: vec![],
        calcs: vec![],
        series: vec![SeriesDef {
            name: "curve".into(),
            from: number(1.0),
            to: number(f64::from(points)),
            max_points: points,
            x_expr: FormulaExpr::LoopVar,
            y_expr,
        }],
        nodes,
        style_ir: vec![],
    };
    let bytes = try_encode_frame(Profile::Sandboxed, &frame).unwrap();
    let mut host = WidgetHost::new(1);
    let mut region = WidgetRegion::new(SubArenaId(1), 1, 1, "fallback");
    region
        .mount_skeleton_frame(&mut host, &bytes, quota)
        .unwrap();
    let _ = host.acknowledge_and_bless(1, 1);
    (host, region)
}

#[test]
fn a_change_allocates_the_same_whatever_a_chart_it_does_not_feed_holds() {
    let change = |points| {
        let quota = SubArenaQuota::SANDBOXED_DEFAULT;
        let (mut host, mut region) = mounted(quota, points, FormulaExpr::Cell(FIXED), vec![]);
        let (outcome, count, bytes, _) =
            measure(|| region.set_cell(&mut host, LEVEL, ScalarValue::Number(2.0)));
        assert_eq!(outcome.unwrap().rendered_texts, ["2"]);
        (count, bytes)
    };
    assert_eq!(change(8), change(120));
}

/// All a widget holds: evaluated values, chart vectors, projection and revision.
fn state(region: &WidgetRegion) -> String {
    let graph = region.graph.as_ref().unwrap().snapshot_mutable_state();
    let charts = region.lower_charts(340.0, 180.0).unwrap();
    format!("{graph:?} {:?} {:?}", charts[0].wire, region.projected)
}

#[test]
fn a_refused_change_leaves_every_value_the_chart_reads() {
    // The level times the point, once there is a note.
    let y = FormulaExpr::Ternary(
        Box::new(FormulaExpr::Cell(NOTE)),
        Box::new(FormulaExpr::Binary(
            BinaryOp::Mul,
            Box::new(FormulaExpr::Cell(LEVEL)),
            Box::new(FormulaExpr::LoopVar),
        )),
        Box::new(FormulaExpr::Cell(FIXED)),
    );
    let quota = SubArenaQuota {
        max_slots: 16,
        max_bytes: 256,
    };
    // The arena has no room for the first note, no text may be as long as the second, and no
    // event as long as the escaped third.
    let (full, long, escaped) = ("z".repeat(200), "z".repeat(300), "\u{1}".repeat(900));
    let buttons = vec![
        note_button(&full, false),
        note_button(&long, false),
        note_button(&escaped, true),
    ];
    let (mut host, mut region) = mounted(quota, 60, y, buttons);
    let before = state(&region);
    for note in [&full, &long] {
        let refused = region.set_string_cell(&mut host, NOTE, note);
        assert_eq!(refused, Err(WireError::BudgetExceeded));
        assert_eq!(state(&region), before);
    }
    for button in 4..7 {
        let refused = region.press_node(&mut host, button, true);
        assert_eq!(refused, Err(WireError::BudgetExceeded), "button {button}");
        assert_eq!(state(&region), before, "button {button}");
    }
    region.set_string_cell(&mut host, NOTE, "ok").unwrap();
    assert_ne!(state(&region), before);
}

#[test]
fn a_press_that_changes_no_cell_emits_without_a_revision() {
    let quota = SubArenaQuota::SANDBOXED_DEFAULT;
    let button = vec![note_button("ok", true)];
    let (mut host, mut region) = mounted(quota, 8, FormulaExpr::Cell(LEVEL), button);
    let first = region.press_node(&mut host, 4, true).unwrap();
    let mounted = state(&region);
    let again = region.press_node(&mut host, 4, true).unwrap();
    assert_eq!(state(&region), mounted);
    assert!(again.emitted_event.is_some());
    assert_eq!(again, first);
}
