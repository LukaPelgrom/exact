//! A cell change evaluates only the formulas it reaches and leaves what a full evaluation
//! would (`LLP 1222.000` D2).

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use allocations::measure;
use exact_sdui_wire::{
    AssignOp, BinaryOp, CalcDef, CellDef, FormulaExpr, InterpPart, MathFn, NumFmt, ScalarValue,
    SeriesDef, StaticTable, UnaryOp, WidgetCellGraph, WireError, MAX_EVAL_OPS_PER_TURN,
};

fn num(v: f64) -> FormulaExpr {
    FormulaExpr::Lit(ScalarValue::Number(v))
}

fn bin(op: BinaryOp, a: FormulaExpr, b: FormulaExpr) -> FormulaExpr {
    FormulaExpr::Binary(op, Box::new(a), Box::new(b))
}

fn cell(name: &str, init: ScalarValue) -> CellDef {
    CellDef {
        name: name.into(),
        init,
    }
}

fn curve(points: u16, y_expr: FormulaExpr) -> SeriesDef {
    SeriesDef {
        name: "curve".into(),
        from: num(1.0),
        to: num(f64::from(points)),
        max_points: points,
        x_expr: FormulaExpr::LoopVar,
        y_expr,
    }
}

/// Bytes `set_cell` allocates once cell 0 already holds `from`.
fn change_bytes(points: u16, calc: FormulaExpr, y: FormulaExpr, from: f64, to: f64) -> usize {
    let mut graph = WidgetCellGraph::build(
        vec![
            cell("moved", ScalarValue::Number(0.0)),
            cell("still", ScalarValue::Number(3.0)),
        ],
        vec![],
        vec![CalcDef {
            name: "calc".into(),
            expr: calc,
        }],
        vec![curve(points, bin(BinaryOp::Mul, y, FormulaExpr::LoopVar))],
    )
    .unwrap();
    graph.set_cell(0, ScalarValue::Number(from)).unwrap();
    let (changed, _, bytes, _) = measure(|| graph.set_cell(0, ScalarValue::Number(to)));
    assert_eq!(changed, Ok(true));
    bytes
}

#[test]
fn validation_allocates_only_the_calc_values() {
    let calcs = [CalcDef {
        name: "constant".into(),
        expr: num(1.0),
    }];
    let series = [curve(120, FormulaExpr::Calc(0))];
    let (result, _, bytes, _) =
        measure(|| WidgetCellGraph::validate_defs(&[], &[], &calcs, &series));
    result.unwrap();
    assert!(bytes <= size_of::<ScalarValue>(), "allocated {bytes} bytes");
}

#[test]
fn a_change_skips_an_unrelated_text_calc() {
    let label = FormulaExpr::Format(Box::new(FormulaExpr::Cell(1)), NumFmt::Usd);
    assert_eq!(change_bytes(8, label, FormulaExpr::Cell(1), 0.0, 1.0), 0);
}

#[test]
fn a_change_costs_nothing_for_a_series_it_does_not_reach() {
    let thousands = FormulaExpr::Math(
        MathFn::Floor,
        vec![bin(BinaryOp::Div, FormulaExpr::Cell(0), num(1000.0))],
    );
    let bytes = |points, y, to| change_bytes(points, thousands.clone(), y, 1000.0, to);
    let unread = FormulaExpr::Cell(1);
    assert_eq!(bytes(8, unread.clone(), 1001.0), bytes(120, unread, 1001.0));
    // The calc is evaluated again and keeps its value, so its reader is not.
    let calc = FormulaExpr::Calc(0);
    assert_eq!(
        bytes(8, calc.clone(), 1001.0),
        bytes(120, calc.clone(), 1001.0)
    );
    // A reached series allocates its new points and nothing else that grows with them.
    let point = size_of::<exact_sdui_wire::SeriesPoint>();
    assert_eq!(
        bytes(120, calc.clone(), 2000.0) - bytes(8, calc, 2000.0),
        112 * point
    );
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    fn number(&mut self) -> f64 {
        [0.0, 1.0, 2.0, 40.0, 119.0, 120.0, -1.5, f64::NAN][self.below(8) as usize]
    }

    /// A value of cell `i`'s kind.
    fn value(&mut self, i: usize) -> ScalarValue {
        match i {
            0..3 => ScalarValue::Number(self.number()),
            3 => ScalarValue::Bool(self.below(2) == 0),
            _ => ScalarValue::Str("ab".repeat(self.below(90) as usize)),
        }
    }

    fn expr(&mut self, depth: u64, calcs: u64, in_series: bool) -> FormulaExpr {
        if depth == 0 || self.below(4) == 0 {
            return match self.below(4) {
                0 if calcs > 0 => FormulaExpr::Calc(self.below(calcs) as u16),
                1 if in_series => FormulaExpr::LoopVar,
                2 => num(self.number()),
                _ => FormulaExpr::Cell(self.below(5) as u16),
            };
        }
        let mut next = || Box::new(self.expr(depth - 1, calcs, in_series));
        let (a, b, c) = (next(), next(), next());
        match self.below(if in_series { 9 } else { 10 }) {
            0 => FormulaExpr::Unary(UnaryOp::Neg, a),
            1 => FormulaExpr::Unary(UnaryOp::Not, a),
            2 => FormulaExpr::Ternary(a, b, c),
            3 => FormulaExpr::Math(MathFn::Floor, vec![*a]),
            4 => FormulaExpr::Format(a, NumFmt::Usd),
            5 => {
                let text = InterpPart::Expr(FormulaExpr::Cell(4));
                FormulaExpr::Interp(vec![text.clone(), InterpPart::Expr(*a), text])
            }
            6 => FormulaExpr::TableLookup {
                table: 0,
                row_idx: a,
                col: self.below(2) as u16,
            },
            op @ 7..9 => {
                let op = BinaryOp::from_tag((self.below(6) + 6 * (op - 7)) as u8).unwrap();
                FormulaExpr::Binary(op, a, b)
            }
            _ => FormulaExpr::TableCount {
                table: 0,
                col: self.below(2) as u16,
                op: BinaryOp::Eq,
                rhs: a,
            },
        }
    }
}

type Defs = (Vec<CellDef>, Vec<StaticTable>, Vec<CalcDef>, Vec<SeriesDef>);

fn random_defs(rng: &mut Rng) -> Defs {
    let cells = (0..5)
        .map(|i| cell(&format!("c{i}"), rng.value(i)))
        .collect();
    let row = |s: &str, n| vec![ScalarValue::Str(s.into()), ScalarValue::Number(n)];
    let table = StaticTable {
        name: "t".into(),
        cols: vec!["s".into(), "n".into()],
        rows: vec![row("ab", 2.0), row("", 40.0), row("abab", 2.0)],
    };
    let calcs = (0..rng.below(6))
        .map(|i| CalcDef {
            name: format!("k{i}"),
            expr: rng.expr(3, i, false),
        })
        .collect::<Vec<_>>();
    let known = calcs.len() as u64;
    let series = (0..1 + rng.below(2))
        .map(|_| {
            // Up to 31 ops a point, so that a long series meets the ceiling.
            let costly = (0..rng.below(5)).fold(FormulaExpr::LoopVar, |e, _| {
                bin(BinaryOp::Add, e.clone(), e)
            });
            let from = [num(1.0), num(1.0), FormulaExpr::Cell(1)];
            SeriesDef {
                from: from[rng.below(3) as usize].clone(),
                to: FormulaExpr::Cell(rng.below(3) as u16),
                x_expr: rng.expr(1, known, true),
                ..curve(120, bin(BinaryOp::Add, costly, rng.expr(4, known, true)))
            }
        })
        .collect();
    (cells, vec![table], calcs, series)
}

/// Every value, op count and hash the graph holds, comparable where a point is `NaN`.
fn state(graph: &WidgetCellGraph) -> String {
    format!("{:?}", graph.snapshot_mutable_state())
}

/// The same definitions evaluated in full from `values`.
fn evaluated_in_full(defs: &Defs, values: &[ScalarValue]) -> Result<WidgetCellGraph, WireError> {
    let (mut cells, tables, calcs, series) = defs.clone();
    for (cell, value) in cells.iter_mut().zip(values) {
        cell.init = value.clone();
    }
    WidgetCellGraph::build(cells, tables, calcs, series)
}

#[test]
fn changes_leave_what_a_full_evaluation_would_and_undo_exactly() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut kept, mut out_of_ops, mut too_long) = (0, 0, 0);
    for _ in 0..80 {
        let defs = random_defs(&mut rng);
        let (cells, tables, calcs, series) = defs.clone();
        let Ok(mut graph) = WidgetCellGraph::build(cells, tables, calcs, series) else {
            continue;
        };
        for _ in 0..12 {
            let before = state(&graph);
            let mut values = graph.cell_values().to_vec();
            let writes: Vec<(usize, ScalarValue)> = {
                let first = rng.below(5) as usize;
                (0..1 + rng.below(3) as usize)
                    .map(|k| ((first + k) % 5, rng.value((first + k) % 5)))
                    .collect()
            };
            for (i, value) in &writes {
                values[*i] = value.clone();
            }
            let mut full = evaluated_in_full(&defs, &values);
            let turn = if let [(i, value)] = &writes[..] {
                let unchanged = graph.cell_values()[*i] == *value;
                let turn = graph.stage_cell(*i as u16, value.clone());
                if unchanged {
                    assert!(matches!(turn, Ok(None)));
                    assert_eq!(graph.last_turn_ops, 0);
                    continue;
                }
                turn.map(Option::unwrap)
            } else {
                let ops: Vec<AssignOp> = writes
                    .iter()
                    .map(|(i, value)| AssignOp {
                        target_cell: *i as u16,
                        expr: FormulaExpr::Lit(value.clone()),
                    })
                    .collect();
                // Each assigned literal spends one op of the same turn.
                full = full.and_then(|mut graph| {
                    graph.last_turn_ops += ops.len();
                    if graph.last_turn_ops > MAX_EVAL_OPS_PER_TURN {
                        return Err(WireError::OpLimitExceeded);
                    }
                    Ok(graph)
                });
                graph.stage_assignments(&ops)
            };
            match (turn, full) {
                (Ok(turn), Ok(full)) => {
                    let after = state(&graph);
                    assert_eq!(after, state(&full));
                    if rng.below(3) == 0 {
                        graph.undo(turn);
                        assert_eq!(state(&graph), before);
                    }
                    kept += 1;
                }
                (Err(turn), Err(full)) => {
                    assert_eq!(turn, full);
                    assert_eq!(state(&graph), before);
                    match full {
                        WireError::OpLimitExceeded => out_of_ops += 1,
                        WireError::BudgetExceeded => too_long += 1,
                        other => panic!("unexpected refusal {other:?}"),
                    }
                }
                (turn, full) => panic!("{turn:?} but {full:?} in full"),
            }
        }
    }
    assert!(
        kept > 300 && out_of_ops > 10 && too_long > 20,
        "{kept} kept, {out_of_ops} out of ops, {too_long} too long"
    );
}
