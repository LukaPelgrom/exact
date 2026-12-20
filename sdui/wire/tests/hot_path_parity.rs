//! Bit-exact parity and rollback tests for SDUI numeric formatting and
//! `WidgetCellGraph` evaluation hot paths.

use exact_sdui_wire::{
    format_number, AssignOp, BinaryOp, CalcDef, CellDef, FormulaExpr, InterpPart, MathFn, NumFmt,
    ScalarValue, SeriesDef, StaticTable, UnaryOp, WidgetCellGraph, WireError,
};

#[test]
fn format_number_matches_specification_across_all_formats_and_edges() {
    let cases: &[(f64, NumFmt, &str)] = &[
        (0.0, NumFmt::Plain, "0"),
        (-0.0, NumFmt::Plain, "0"),
        (-0.001, NumFmt::Plain, "0"),
        (-0.006, NumFmt::Plain, "-0.01"),
        (-0.10, NumFmt::Plain, "-0.1"),
        (12.50, NumFmt::Plain, "12.5"),
        (42.0, NumFmt::Plain, "42"),
        (1234.567, NumFmt::Plain, "1234.57"),
        (f64::NAN, NumFmt::Plain, "—"),
        (f64::INFINITY, NumFmt::Usd, "—"),
        (f64::NEG_INFINITY, NumFmt::Compact, "—"),
        (-0.001, NumFmt::Usd, "$0.00"),
        (-0.006, NumFmt::Usd, "-$0.01"),
        (2528.27, NumFmt::Usd, "$2,528.27"),
        (-1234567.89, NumFmt::Usd, "-$1,234,567.89"),
        (-0.4, NumFmt::UsdWhole, "$0"),
        (-0.6, NumFmt::UsdWhole, "-$1"),
        (1_000_000.0, NumFmt::UsdWhole, "$1,000,000"),
        (0.065, NumFmt::Percent0, "7%"),
        (0.065, NumFmt::Percent1, "6.5%"),
        (0.0654, NumFmt::Percent2, "6.54%"),
        (-0.0001, NumFmt::Percent1, "0.0%"),
        (1e307, NumFmt::Percent0, "—%"),
        (999.0, NumFmt::Compact, "999"),
        (-0.1, NumFmt::Compact, "0"),
        (1_500.0, NumFmt::Compact, "1.5K"),
        (-1_500.0, NumFmt::Compact, "-1.5K"),
        (2_500_000.0, NumFmt::Compact, "2.5M"),
        (-3_250_000_000.0, NumFmt::Compact, "-3.3B"),
        (12.345, NumFmt::Fixed0, "12"),
        (12.345, NumFmt::Fixed1, "12.3"),
        (12.345, NumFmt::Fixed2, "12.35"),
    ];
    for &(val, fmt, expected) in cases {
        assert_eq!(
            format_number(val, fmt),
            expected,
            "mismatch for value={val:?} fmt={fmt:?}"
        );
    }
}

#[test]
fn direct_evaluation_rejects_missing_and_extra_math_arguments() {
    let graph = WidgetCellGraph::default();
    for count in [0, 2, 4] {
        let args = vec![FormulaExpr::Lit(ScalarValue::Number(1.0)); count];
        assert_eq!(
            graph.eval(&FormulaExpr::Math(MathFn::Clamp, args)),
            Err(WireError::InvalidTag),
            "{count} arguments"
        );
    }
}

#[test]
fn cell_graph_eval_table_count_interp_and_atomic_rollback_parity() {
    let cells = vec![
        CellDef {
            name: "price".into(),
            init: ScalarValue::Number(100.0),
        },
        CellDef {
            name: "qty".into(),
            init: ScalarValue::Number(3.0),
        },
        CellDef {
            name: "tag".into(),
            init: ScalarValue::Str("ok".into()),
        },
        CellDef {
            name: "flag".into(),
            init: ScalarValue::Bool(true),
        },
    ];
    let tables = vec![StaticTable {
        name: "items".into(),
        cols: vec!["status".into(), "amount".into()],
        rows: vec![
            vec![ScalarValue::Str("ok".into()), ScalarValue::Number(10.0)],
            vec![ScalarValue::Str("no".into()), ScalarValue::Number(25.0)],
            vec![ScalarValue::Str("ok".into()), ScalarValue::Number(40.0)],
        ],
    }];
    let calcs = vec![
        // calc 0: clamp(price * qty, 50, 500)
        CalcDef {
            name: "total".into(),
            expr: FormulaExpr::Math(
                MathFn::Clamp,
                vec![
                    FormulaExpr::Binary(
                        BinaryOp::Mul,
                        Box::new(FormulaExpr::Cell(0)),
                        Box::new(FormulaExpr::Cell(1)),
                    ),
                    FormulaExpr::Lit(ScalarValue::Number(50.0)),
                    FormulaExpr::Lit(ScalarValue::Number(500.0)),
                ],
            ),
        },
        // calc 1: count(items, status == tag)
        CalcDef {
            name: "ok_count".into(),
            expr: FormulaExpr::TableCount {
                table: 0,
                col: 0,
                op: BinaryOp::Eq,
                rhs: Box::new(FormulaExpr::Cell(2)),
            },
        },
        // calc 2: "Total {fmt(total, USD)} ({ok_count} ok, active={flag})"
        CalcDef {
            name: "summary".into(),
            expr: FormulaExpr::Interp(vec![
                InterpPart::Literal("Total ".into()),
                InterpPart::Expr(FormulaExpr::Format(
                    Box::new(FormulaExpr::Calc(0)),
                    NumFmt::Usd,
                )),
                InterpPart::Literal(" (".into()),
                InterpPart::Expr(FormulaExpr::Calc(1)),
                InterpPart::Literal(" ok, active=".into()),
                InterpPart::Expr(FormulaExpr::Cell(3)),
                InterpPart::Literal(")".into()),
            ]),
        },
        // calc 3: !flag ? -price : items[1].amount
        CalcDef {
            name: "picked".into(),
            expr: FormulaExpr::Ternary(
                Box::new(FormulaExpr::Unary(
                    UnaryOp::Not,
                    Box::new(FormulaExpr::Cell(3)),
                )),
                Box::new(FormulaExpr::Unary(
                    UnaryOp::Neg,
                    Box::new(FormulaExpr::Cell(0)),
                )),
                Box::new(FormulaExpr::TableLookup {
                    table: 0,
                    row_idx: Box::new(FormulaExpr::Lit(ScalarValue::Number(1.0))),
                    col: 1,
                }),
            ),
        },
    ];
    let series = vec![SeriesDef {
        name: "curve".into(),
        from: FormulaExpr::Lit(ScalarValue::Number(1.0)),
        to: FormulaExpr::Cell(1),
        max_points: 120,
        x_expr: FormulaExpr::LoopVar,
        y_expr: FormulaExpr::Math(
            MathFn::Pow,
            vec![
                FormulaExpr::LoopVar,
                FormulaExpr::Lit(ScalarValue::Number(2.0)),
            ],
        ),
    }];

    // validate_defs agrees with build().
    WidgetCellGraph::validate_defs(&cells, &tables, &calcs, &series).unwrap();
    let mut g = WidgetCellGraph::build(cells, tables, calcs, series).unwrap();
    assert_eq!(g.calc_value(0), Some(&ScalarValue::Number(300.0)));
    assert_eq!(g.calc_value(1), Some(&ScalarValue::Number(2.0)));
    assert_eq!(
        g.calc_value(2),
        Some(&ScalarValue::Str(
            "Total $300.00 (2 ok, active=true)".into()
        ))
    );
    assert_eq!(g.calc_value(3), Some(&ScalarValue::Number(25.0)));
    assert_eq!(g.series_points(0).unwrap().len(), 3);
    assert_eq!(g.series_points(0).unwrap()[2].y, 9.0);

    // One point fits the operation budget. A longer series must roll back every write.
    let deep = (0..5).fold(FormulaExpr::LoopVar, |acc, _| {
        FormulaExpr::Binary(BinaryOp::Add, Box::new(acc.clone()), Box::new(acc))
    });
    let mut g_ops = WidgetCellGraph::build(
        vec![
            CellDef {
                name: "hi".into(),
                init: ScalarValue::Number(1.0),
            },
            CellDef {
                name: "label".into(),
                init: ScalarValue::Str("kept".into()),
            },
        ],
        vec![],
        vec![],
        vec![SeriesDef {
            name: "s".into(),
            from: FormulaExpr::Lit(ScalarValue::Number(1.0)),
            to: FormulaExpr::Cell(0),
            max_points: 120,
            x_expr: FormulaExpr::LoopVar,
            y_expr: deep,
        }],
    )
    .unwrap();
    let before = g_ops.snapshot_mutable_state();
    assert_eq!(
        g_ops.set_cell(0, ScalarValue::Number(120.0)),
        Err(WireError::OpLimitExceeded)
    );
    assert_eq!(g_ops.snapshot_mutable_state(), before);
    assert_eq!(
        g_ops.apply_assignments(&[
            AssignOp {
                target_cell: 1,
                expr: FormulaExpr::Lit(ScalarValue::Str("discarded".into())),
            },
            AssignOp {
                target_cell: 0,
                expr: FormulaExpr::Lit(ScalarValue::Number(120.0)),
            },
        ]),
        Err(WireError::OpLimitExceeded)
    );
    assert_eq!(g_ops.snapshot_mutable_state(), before);

    // Simultaneous assignments see pre-event cell values and update cleanly.
    g.apply_assignments(&[
        AssignOp {
            target_cell: 0,
            expr: FormulaExpr::Binary(
                BinaryOp::Add,
                Box::new(FormulaExpr::Cell(0)),
                Box::new(FormulaExpr::Lit(ScalarValue::Number(25.0))),
            ),
        },
        AssignOp {
            target_cell: 1,
            expr: FormulaExpr::Binary(
                BinaryOp::Div,
                Box::new(FormulaExpr::Cell(0)),
                Box::new(FormulaExpr::Lit(ScalarValue::Number(25.0))),
            ),
        },
        AssignOp {
            target_cell: 3,
            expr: FormulaExpr::Lit(ScalarValue::Bool(false)),
        },
    ])
    .unwrap();
    assert_eq!(g.cell_value(1), Some(&ScalarValue::Number(4.0)));
    assert_eq!(g.calc_value(0), Some(&ScalarValue::Number(500.0)));
    assert_eq!(g.calc_value(3), Some(&ScalarValue::Number(-125.0)));
    assert_eq!(
        g.calc_value(2),
        Some(&ScalarValue::Str(
            "Total $500.00 (2 ok, active=false)".into()
        ))
    );
}
