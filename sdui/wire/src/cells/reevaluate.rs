//! Evaluate a graph's formulas, and after a cell change only those the change reaches
//! (`LLP 1222.000` D2).

use super::{
    eval_expr, eval_f64, spend, CalcDef, FormulaExpr, InterpPart, ScalarValue, SeriesDef,
    SeriesPoint, StaticTable, WidgetCellGraph, MAX_ASSIGNMENTS_PER_EVENT, MAX_CALCS, MAX_CELLS,
    MAX_EVAL_OPS_PER_TURN, MAX_SERIES_POINTS_PER,
};
use crate::codec::WireError;
use crate::format::canonical_f64;
use alloc::vec::Vec;

/// A set of cells and calcs: those one formula names, or those one turn changed.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Inputs {
    cells: u32,
    calcs: u64,
}

const _: () = assert!(MAX_CELLS <= u32::BITS as usize && MAX_CALCS <= u64::BITS as usize);

impl Inputs {
    pub(super) fn of(exprs: &[&FormulaExpr]) -> Self {
        let mut inputs = Self::default();
        exprs.iter().for_each(|expr| inputs.add(expr));
        inputs
    }

    fn add(&mut self, expr: &FormulaExpr) {
        match expr {
            FormulaExpr::Lit(_) | FormulaExpr::LoopVar => {}
            FormulaExpr::Cell(i) => self.cells |= 1 << i,
            FormulaExpr::Calc(i) => self.calcs |= 1 << i,
            FormulaExpr::Unary(_, a)
            | FormulaExpr::Format(a, _)
            | FormulaExpr::TableLookup { row_idx: a, .. }
            | FormulaExpr::TableCount { rhs: a, .. } => self.add(a),
            FormulaExpr::Binary(_, a, b) => {
                self.add(a);
                self.add(b);
            }
            FormulaExpr::Ternary(a, b, c) => {
                self.add(a);
                self.add(b);
                self.add(c);
            }
            FormulaExpr::Math(_, args) => args.iter().for_each(|a| self.add(a)),
            FormulaExpr::Interp(parts) => {
                for part in parts {
                    if let InterpPart::Expr(a) = part {
                        self.add(a);
                    }
                }
            }
        }
    }

    fn meets(self, other: Self) -> bool {
        self.cells & other.cells != 0 || self.calcs & other.calcs != 0
    }
}

/// One evaluated series, with the ops it spent and the `PRJ1` hash of its points.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SeriesValue {
    pub(super) points: Vec<SeriesPoint>,
    pub(super) hash: u64,
    ops: usize,
}

/// Cells a turn wrote, each with its previous value.
pub(super) type ReplacedCells = [Option<(usize, ScalarValue)>; MAX_ASSIGNMENTS_PER_EVENT];

/// What one turn replaced, for putting it back when a later step refuses the turn.
#[derive(Debug)]
pub struct WidgetGraphUndo {
    cells: ReplacedCells,
    calcs: Vec<(usize, ScalarValue, usize)>,
    series: Vec<(usize, SeriesValue)>,
    changed: Inputs,
    last_turn_ops: usize,
}

impl WidgetGraphUndo {
    /// Whether the turn left any cell with a different value.
    pub fn changed_a_cell(&self) -> bool {
        self.changed.cells != 0
    }
}

impl WidgetCellGraph {
    /// Put back the values `turn` replaced. Only the graph's latest turn may be undone.
    pub fn undo(&mut self, turn: WidgetGraphUndo) {
        for (i, value) in turn.cells.into_iter().flatten() {
            self.values[i] = value;
        }
        for (i, value, ops) in turn.calcs {
            self.calc_values[i] = value;
            self.calc_ops[i] = ops;
        }
        for (i, value) in turn.series {
            self.series_values[i] = value;
        }
        self.last_turn_ops = turn.last_turn_ops;
    }

    /// Finish a turn that wrote `cells`, or put everything back when it is refused.
    pub(super) fn reevaluate(
        &mut self,
        cells: ReplacedCells,
        mut budget: usize,
    ) -> Result<WidgetGraphUndo, WireError> {
        let mut changed = Inputs::default();
        for (i, old) in cells.iter().flatten() {
            if self.values[*i] != *old {
                changed.cells |= 1 << i;
            }
        }
        let mut turn = WidgetGraphUndo {
            cells,
            calcs: Vec::new(),
            series: Vec::new(),
            changed,
            last_turn_ops: self.last_turn_ops,
        };
        if let Err(e) = self.evaluate_reached(&mut turn, &mut budget) {
            self.undo(turn);
            return Err(e);
        }
        self.last_turn_ops = MAX_EVAL_OPS_PER_TURN - budget;
        Ok(turn)
    }

    /// A formula the turn does not reach would spend the ops it spent last time, so it is
    /// charged them. The op ceiling then refuses the turns a full evaluation would.
    fn evaluate_reached(
        &mut self,
        turn: &mut WidgetGraphUndo,
        budget: &mut usize,
    ) -> Result<(), WireError> {
        for (i, calc) in self.calcs.iter().enumerate() {
            if !self.calc_inputs[i].meets(turn.changed) {
                spend(budget, self.calc_ops[i])?;
                continue;
            }
            let (value, ops) =
                evaluate_calc(calc, &self.values, &self.calc_values, &self.tables, budget)?;
            if value != self.calc_values[i] {
                turn.changed.calcs |= 1 << i;
            }
            let old = core::mem::replace(&mut self.calc_values[i], value);
            let old_ops = core::mem::replace(&mut self.calc_ops[i], ops);
            turn.calcs.push((i, old, old_ops));
        }
        for (i, series) in self.series.iter().enumerate() {
            if !self.series_inputs[i].meets(turn.changed) {
                spend(budget, self.series_values[i].ops)?;
                continue;
            }
            let value = evaluate_series(
                series,
                &self.values,
                &self.calc_values,
                &self.tables,
                budget,
                true,
            )?;
            turn.series
                .push((i, core::mem::replace(&mut self.series_values[i], value)));
        }
        Ok(())
    }
}

pub(super) fn evaluate_calc(
    calc: &CalcDef,
    values: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    budget: &mut usize,
) -> Result<(ScalarValue, usize), WireError> {
    let before = *budget;
    let value = eval_expr(&calc.expr, values, calcs, tables, None, budget)?;
    Ok((value, before - *budget))
}

/// Evaluate every point of `series`, storing and hashing them only when `keep` is set.
pub(super) fn evaluate_series(
    series: &SeriesDef,
    values: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    budget: &mut usize,
    keep: bool,
) -> Result<SeriesValue, WireError> {
    let before = *budget;
    let start = eval_f64(&series.from, values, calcs, tables, None, budget)?;
    let end = eval_f64(&series.to, values, calcs, tables, None, budget)?;
    let mut points = Vec::new();
    if start.is_finite() && end.is_finite() && end >= start {
        let cap = usize::from(series.max_points).min(MAX_SERIES_POINTS_PER);
        let span = libm::floor(end - start);
        let count = if !span.is_finite() || span >= (cap as f64) {
            cap
        } else {
            (span as usize).saturating_add(1).min(cap)
        };
        if keep {
            points.reserve_exact(count);
        }
        for k in 0..count {
            let var = Some(start + (k as f64));
            let x = eval_f64(&series.x_expr, values, calcs, tables, var, budget)?;
            let y = eval_f64(&series.y_expr, values, calcs, tables, var, budget)?;
            if keep {
                points.push(SeriesPoint {
                    x: canonical_f64(x),
                    y: canonical_f64(y),
                });
            }
        }
    }
    let hash = if keep { hash_points(&points) } else { 0 };
    Ok(SeriesValue {
        points,
        hash,
        ops: before - *budget,
    })
}

/// FNV-1a over the point count and each canonical `(x, y)` (`LLP 1222.000` D3).
fn hash_points(points: &[SeriesPoint]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |word: u64| {
        for b in word.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(points.len() as u64);
    for p in points {
        mix(p.x.to_bits());
        mix(p.y.to_bits());
    }
    h
}
