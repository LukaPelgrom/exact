//! Standalone `SubArenaId`-owned `WidgetCellGraph` (`LLP 1210.000` D3).
//!
//! Reclaimable wholesale on widget eviction without mutating `engine/core/src/demand.rs`.
//! Enforces strict ceilings: <= 32 scalar cells, <= 64 acyclic `FormulaExpr` nodes,
//! <= 16 expression depth, <= 4 static tables (<= 256 rows total), <= 4 `series`
//! generators (<= 120 points/series, <= 240 points total), <= 8 `count()` nodes,
//! forbidding `count()` inside `series`, <= 4 simultaneous pure assignments per event
//! with duplicate-target refusal, and <= 4,096 evaluated ops per turn.

use crate::codec::WireError;
use crate::format::{canonical_eq, canonical_f64, format_number, format_number_buf, NumFmt};
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

pub const MAX_CELLS: usize = 32;
pub const MAX_STRING_BYTES: usize = 1_024;
pub const MAX_CALCS: usize = 64;
pub const MAX_EXPR_DEPTH: usize = 16;
pub const MAX_TABLES: usize = 4;
pub const MAX_TABLE_ROWS_TOTAL: usize = 256;
pub const MAX_SERIES: usize = 4;
pub const MAX_SERIES_POINTS_PER: usize = 120;
pub const MAX_SERIES_POINTS_TOTAL: usize = 240;
pub const MAX_COUNT_NODES: usize = 8;
pub const MAX_INTERP_BYTES: usize = 256;
pub const MAX_ASSIGNMENTS_PER_EVENT: usize = 4;
pub const MAX_EVAL_OPS_PER_TURN: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ScalarKind {
    Number = 0,
    Bool = 1,
    Str = 2,
}

impl ScalarKind {
    pub fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Number),
            1 => Some(Self::Bool),
            2 => Some(Self::Str),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ScalarValue {
    Number(f64),
    Bool(bool),
    Str(String),
}

impl PartialEq for ScalarValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => canonical_eq(*a, *b),
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            _ => false,
        }
    }
}

impl ScalarValue {
    pub fn kind(&self) -> ScalarKind {
        match self {
            Self::Number(_) => ScalarKind::Number,
            Self::Bool(_) => ScalarKind::Bool,
            Self::Str(_) => ScalarKind::Str,
        }
    }

    pub fn as_number(&self) -> f64 {
        match *self {
            Self::Number(v) => canonical_f64(v),
            Self::Bool(b) => {
                if b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Str(_) => f64::NAN,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(v) => v.is_finite() && *v != 0.0,
            Self::Str(s) => !s.is_empty(),
        }
    }

    pub fn to_display(&self) -> String {
        match self {
            Self::Number(v) => format_number(*v, NumFmt::Plain),
            Self::Bool(b) => String::from(if *b { "true" } else { "false" }),
            Self::Str(s) => s.clone(),
        }
    }

    /// Consume `self` into its display string without cloning `ScalarValue::Str`.
    pub fn into_display(self) -> String {
        match self {
            Self::Number(v) => format_number(v, NumFmt::Plain),
            Self::Bool(b) => String::from(if b { "true" } else { "false" }),
            Self::Str(s) => s,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UnaryOp {
    Neg = 0,
    Not = 1,
}

impl UnaryOp {
    pub fn from_tag(t: u8) -> Option<Self> {
        match t {
            0 => Some(Self::Neg),
            1 => Some(Self::Not),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BinaryOp {
    Add = 0,
    Sub = 1,
    Mul = 2,
    Div = 3,
    Eq = 4,
    Ne = 5,
    Lt = 6,
    Le = 7,
    Gt = 8,
    Ge = 9,
    And = 10,
    Or = 11,
}

impl BinaryOp {
    pub fn from_tag(t: u8) -> Option<Self> {
        match t {
            0 => Some(Self::Add),
            1 => Some(Self::Sub),
            2 => Some(Self::Mul),
            3 => Some(Self::Div),
            4 => Some(Self::Eq),
            5 => Some(Self::Ne),
            6 => Some(Self::Lt),
            7 => Some(Self::Le),
            8 => Some(Self::Gt),
            9 => Some(Self::Ge),
            10 => Some(Self::And),
            11 => Some(Self::Or),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MathFn {
    Abs = 0,
    Min = 1,
    Max = 2,
    Clamp = 3,
    Floor = 4,
    Ceil = 5,
    Round = 6,
    Pow = 7,
    Sqrt = 8,
    Log = 9,
    Exp = 10,
    Mod = 11,
}

impl MathFn {
    fn arity(self) -> usize {
        match self {
            Self::Abs
            | Self::Floor
            | Self::Ceil
            | Self::Round
            | Self::Sqrt
            | Self::Log
            | Self::Exp => 1,
            Self::Min | Self::Max | Self::Pow | Self::Mod => 2,
            Self::Clamp => 3,
        }
    }

    pub fn from_tag(t: u8) -> Option<Self> {
        match t {
            0 => Some(Self::Abs),
            1 => Some(Self::Min),
            2 => Some(Self::Max),
            3 => Some(Self::Clamp),
            4 => Some(Self::Floor),
            5 => Some(Self::Ceil),
            6 => Some(Self::Round),
            7 => Some(Self::Pow),
            8 => Some(Self::Sqrt),
            9 => Some(Self::Log),
            10 => Some(Self::Exp),
            11 => Some(Self::Mod),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "abs" => Some(Self::Abs),
            "min" => Some(Self::Min),
            "max" => Some(Self::Max),
            "clamp" => Some(Self::Clamp),
            "floor" => Some(Self::Floor),
            "ceil" => Some(Self::Ceil),
            "round" => Some(Self::Round),
            "pow" => Some(Self::Pow),
            "sqrt" => Some(Self::Sqrt),
            "log" => Some(Self::Log),
            "exp" => Some(Self::Exp),
            "mod" => Some(Self::Mod),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InterpPart {
    Literal(String),
    Expr(FormulaExpr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FormulaExpr {
    Lit(ScalarValue),
    Cell(u16),
    Calc(u16),
    LoopVar,
    Unary(UnaryOp, Box<FormulaExpr>),
    Binary(BinaryOp, Box<FormulaExpr>, Box<FormulaExpr>),
    Ternary(Box<FormulaExpr>, Box<FormulaExpr>, Box<FormulaExpr>),
    Math(MathFn, Vec<FormulaExpr>),
    Format(Box<FormulaExpr>, NumFmt),
    Interp(Vec<InterpPart>),
    TableLookup {
        table: u16,
        row_idx: Box<FormulaExpr>,
        col: u16,
    },
    TableCount {
        table: u16,
        col: u16,
        op: BinaryOp,
        rhs: Box<FormulaExpr>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct CellDef {
    pub name: String,
    pub init: ScalarValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaticTable {
    pub name: String,
    pub cols: Vec<String>,
    pub rows: Vec<Vec<ScalarValue>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalcDef {
    pub name: String,
    pub expr: FormulaExpr,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeriesDef {
    pub name: String,
    pub from: FormulaExpr,
    pub to: FormulaExpr,
    pub max_points: u16,
    pub x_expr: FormulaExpr,
    pub y_expr: FormulaExpr,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeriesPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssignOp {
    pub target_cell: u16,
    pub expr: FormulaExpr,
}

impl AssignOp {
    pub(crate) fn check_target(&self, earlier: &[Self]) -> Result<(), WireError> {
        if earlier.iter().any(|op| op.target_cell == self.target_cell) {
            return Err(WireError::DuplicateAssignTarget);
        }
        Ok(())
    }
}

/// Reclaimable per-widget reactive state cell, formula DAG, table, and series engine.
#[derive(Clone, Debug, Default)]
pub struct WidgetCellGraph {
    pub cells: Vec<CellDef>,
    values: Vec<ScalarValue>,
    pub tables: Vec<StaticTable>,
    pub calcs: Vec<CalcDef>,
    calc_values: Vec<ScalarValue>,
    pub series: Vec<SeriesDef>,
    series_values: Vec<Vec<SeriesPoint>>,
    pub last_turn_ops: usize,
}

/// Compact mutable snapshot of a [`WidgetCellGraph`] (excludes immutable `tables` and
/// expressions so staging/rollback is O(cells + calcs + series) instead of cloning tables).
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetGraphMutableState {
    values: Vec<ScalarValue>,
    calc_values: Vec<ScalarValue>,
    series_values: Vec<Vec<SeriesPoint>>,
    last_turn_ops: usize,
}

impl WidgetGraphMutableState {
    pub fn cell_values(&self) -> &[ScalarValue] {
        &self.values
    }
}

impl WidgetCellGraph {
    pub fn cell_values(&self) -> &[ScalarValue] {
        &self.values
    }

    /// Validate all `LLP 1210.000` D3 ceilings and evaluate one initial pass without
    /// cloning immutable `tables`, `calcs`, `series`, or cell names.
    pub fn validate_defs(
        cells: &[CellDef],
        tables: &[StaticTable],
        calcs: &[CalcDef],
        series: &[SeriesDef],
    ) -> Result<(), WireError> {
        validate_graph_defs(cells, tables, calcs, series)?;
        let values: Vec<ScalarValue> = cells.iter().map(|c| c.init.clone()).collect();
        let mut budget = MAX_EVAL_OPS_PER_TURN;
        let _ = evaluate_graph(&values, tables, calcs, series, &mut budget, false)?;
        Ok(())
    }

    /// Construct and validate a `WidgetCellGraph` against all `LLP 1210.000` D3 ceilings
    /// (acyclicity, depth, table/series caps, count-in-series refusal, op budget).
    pub fn build(
        cells: Vec<CellDef>,
        tables: Vec<StaticTable>,
        calcs: Vec<CalcDef>,
        series: Vec<SeriesDef>,
    ) -> Result<Self, WireError> {
        validate_graph_defs(&cells, &tables, &calcs, &series)?;
        let values = cells.iter().map(|c| c.init.clone()).collect();
        let mut graph = Self {
            cells,
            values,
            tables,
            calcs,
            calc_values: Vec::new(),
            series,
            series_values: Vec::new(),
            last_turn_ops: 0,
        };
        graph.recompute()?;
        Ok(graph)
    }

    pub fn cell_value(&self, idx: u16) -> Option<&ScalarValue> {
        self.values.get(usize::from(idx))
    }

    pub fn calc_value(&self, idx: u16) -> Option<&ScalarValue> {
        self.calc_values.get(usize::from(idx))
    }

    pub fn series_points(&self, idx: u16) -> Option<&[SeriesPoint]> {
        self.series_values.get(usize::from(idx)).map(Vec::as_slice)
    }

    pub fn series_name(&self, idx: u16) -> Option<&str> {
        self.series.get(usize::from(idx)).map(|s| s.name.as_str())
    }

    /// Snapshot only mutable evaluation state for fast atomic rollback (`LLP 1222.000` D2).
    pub fn snapshot_mutable_state(&self) -> WidgetGraphMutableState {
        WidgetGraphMutableState {
            values: self.values.clone(),
            calc_values: self.calc_values.clone(),
            series_values: self.series_values.clone(),
            last_turn_ops: self.last_turn_ops,
        }
    }

    /// Restore mutable evaluation state from a snapshot taken before a refused turn.
    pub fn restore_mutable_state(&mut self, snap: WidgetGraphMutableState) {
        self.values = snap.values;
        self.calc_values = snap.calc_values;
        self.series_values = snap.series_values;
        self.last_turn_ops = snap.last_turn_ops;
    }

    /// Tiny scalar snapshot (~100 B) for persisting across chat-list eviction and relaunch.
    pub fn snapshot(&self) -> Vec<(String, ScalarValue)> {
        self.cells
            .iter()
            .zip(self.values.iter())
            .map(|(c, v)| (c.name.clone(), v.clone()))
            .collect()
    }

    /// Restore or migrate matching `(name, kind)` State Cells from a prior revision/snapshot.
    pub fn migrate_from(&mut self, saved: &[(String, ScalarValue)]) -> Result<(), WireError> {
        let prev = self.snapshot_mutable_state();
        for (i, def) in self.cells.iter().enumerate() {
            if let Some((_, val)) = saved
                .iter()
                .find(|(n, v)| n == &def.name && v.kind() == def.init.kind())
            {
                if let ScalarValue::Str(s) = val {
                    if s.len() > MAX_STRING_BYTES {
                        self.restore_mutable_state(prev);
                        return Err(WireError::BudgetExceeded);
                    }
                }
                self.values[i] = match val {
                    ScalarValue::Number(n) => ScalarValue::Number(canonical_f64(*n)),
                    other => other.clone(),
                };
            }
        }
        if let Err(e) = self.recompute() {
            self.restore_mutable_state(prev);
            return Err(e);
        }
        Ok(())
    }

    /// Write a single scalar control value directly (e.g. slider/input/switch) and recompute.
    /// Returns `Ok(false)` on a canonical no-op (`P1`), and rolls back state atomically on error (`P13`).
    pub fn set_cell(&mut self, cell_idx: u16, value: ScalarValue) -> Result<bool, WireError> {
        let i = usize::from(cell_idx);
        let cur = self.values.get(i).ok_or(WireError::InvalidTag)?;
        if cur.kind() != value.kind() {
            return Err(WireError::InvalidTag);
        }
        if let ScalarValue::Str(s) = &value {
            if s.len() > MAX_STRING_BYTES {
                return Err(WireError::BudgetExceeded);
            }
        }
        let next = match value {
            ScalarValue::Number(n) => ScalarValue::Number(canonical_f64(n)),
            other => other,
        };
        if self.values[i] == next {
            self.last_turn_ops = 0;
            return Ok(false);
        }
        let old_value = core::mem::replace(&mut self.values[i], next);
        match self.recompute() {
            Ok(()) => Ok(true),
            Err(e) => {
                self.values[i] = old_value;
                Err(e)
            }
        }
    }

    /// Execute <= 4 simultaneous pure assignments against the pre-event snapshot (`P13`).
    /// Duplicate `target_cell` indices are refused before any mutation.
    pub fn apply_assignments(&mut self, ops: &[AssignOp]) -> Result<(), WireError> {
        if ops.len() > MAX_ASSIGNMENTS_PER_EVENT {
            return Err(WireError::BudgetExceeded);
        }
        let mut dummy_counts = 0usize;
        for (i, op) in ops.iter().enumerate() {
            if usize::from(op.target_cell) >= self.values.len() {
                return Err(WireError::InvalidTag);
            }
            op.check_target(&ops[..i])?;
            validate_expr(
                &op.expr,
                self.values.len(),
                self.calcs.len(),
                &self.tables,
                false,
                0,
                &mut dummy_counts,
            )?;
        }
        let mut budget = MAX_EVAL_OPS_PER_TURN;
        let mut staged: [Option<(usize, ScalarValue)>; MAX_ASSIGNMENTS_PER_EVENT] =
            [const { None }; MAX_ASSIGNMENTS_PER_EVENT];
        for (slot, op) in staged.iter_mut().zip(ops.iter()) {
            let val = eval_expr(
                &op.expr,
                &self.values,
                &self.calc_values,
                &self.tables,
                None,
                &mut budget,
            )?;
            let target_kind = self.values[usize::from(op.target_cell)].kind();
            let coerced = match (target_kind, val) {
                (ScalarKind::Number, v) => ScalarValue::Number(v.as_number()),
                (ScalarKind::Bool, v) => ScalarValue::Bool(v.as_bool()),
                (ScalarKind::Str, ScalarValue::Str(s)) => {
                    if s.len() > MAX_STRING_BYTES {
                        return Err(WireError::BudgetExceeded);
                    }
                    ScalarValue::Str(s)
                }
                (ScalarKind::Str, v) => {
                    let s = v.to_display();
                    if s.len() > MAX_STRING_BYTES {
                        return Err(WireError::BudgetExceeded);
                    }
                    ScalarValue::Str(s)
                }
            };
            *slot = Some((usize::from(op.target_cell), coerced));
        }
        // Swapping leaves the old values in the same slots for rollback.
        for (idx, value) in staged.iter_mut().flatten() {
            core::mem::swap(&mut self.values[*idx], value);
        }
        match self.recompute_with_budget(&mut budget) {
            Ok(()) => {
                self.last_turn_ops = MAX_EVAL_OPS_PER_TURN - budget;
                Ok(())
            }
            Err(e) => {
                for (idx, old) in staged.into_iter().flatten() {
                    self.values[idx] = old;
                }
                Err(e)
            }
        }
    }

    /// Evaluate an arbitrary read-only expression (e.g. `when` visibility or `emit` payload).
    pub fn eval(&self, expr: &FormulaExpr) -> Result<ScalarValue, WireError> {
        let mut budget = MAX_EVAL_OPS_PER_TURN;
        eval_expr(
            expr,
            &self.values,
            &self.calc_values,
            &self.tables,
            None,
            &mut budget,
        )
    }

    pub fn recompute(&mut self) -> Result<(), WireError> {
        let mut budget = MAX_EVAL_OPS_PER_TURN;
        self.recompute_with_budget(&mut budget)?;
        self.last_turn_ops = MAX_EVAL_OPS_PER_TURN - budget;
        Ok(())
    }

    fn recompute_with_budget(&mut self, budget: &mut usize) -> Result<(), WireError> {
        let (next_calcs, next_series) = evaluate_graph(
            &self.values,
            &self.tables,
            &self.calcs,
            &self.series,
            budget,
            true,
        )?;
        self.calc_values = next_calcs;
        self.series_values = next_series;
        Ok(())
    }
}

fn validate_graph_defs(
    cells: &[CellDef],
    tables: &[StaticTable],
    calcs: &[CalcDef],
    series: &[SeriesDef],
) -> Result<(), WireError> {
    if cells.len() > MAX_CELLS || calcs.len() > MAX_CALCS {
        return Err(WireError::BudgetExceeded);
    }
    for c in cells {
        if let ScalarValue::Str(s) = &c.init {
            if s.len() > MAX_STRING_BYTES {
                return Err(WireError::BudgetExceeded);
            }
        }
    }
    if tables.len() > MAX_TABLES || series.len() > MAX_SERIES {
        return Err(WireError::BudgetExceeded);
    }
    let total_rows: usize = tables.iter().map(|t| t.rows.len()).sum();
    if total_rows > MAX_TABLE_ROWS_TOTAL {
        return Err(WireError::BudgetExceeded);
    }
    for t in tables {
        for row in &t.rows {
            if row.len() != t.cols.len() {
                return Err(WireError::InvalidTag);
            }
        }
    }
    let mut count_nodes = 0usize;
    for (idx, calc) in calcs.iter().enumerate() {
        validate_expr(
            &calc.expr,
            cells.len(),
            idx,
            tables,
            false,
            0,
            &mut count_nodes,
        )?;
    }
    let mut max_pts_total = 0usize;
    for s in series {
        if usize::from(s.max_points) > MAX_SERIES_POINTS_PER {
            return Err(WireError::BudgetExceeded);
        }
        max_pts_total = max_pts_total.saturating_add(usize::from(s.max_points));
        if max_pts_total > MAX_SERIES_POINTS_TOTAL {
            return Err(WireError::BudgetExceeded);
        }
        for expr in [&s.from, &s.to, &s.x_expr, &s.y_expr] {
            validate_expr(
                expr,
                cells.len(),
                calcs.len(),
                tables,
                true,
                0,
                &mut count_nodes,
            )?;
        }
    }
    if count_nodes > MAX_COUNT_NODES {
        return Err(WireError::BudgetExceeded);
    }
    Ok(())
}

fn evaluate_graph(
    values: &[ScalarValue],
    tables: &[StaticTable],
    calcs: &[CalcDef],
    series: &[SeriesDef],
    budget: &mut usize,
    keep_series: bool,
) -> Result<(Vec<ScalarValue>, Vec<Vec<SeriesPoint>>), WireError> {
    let mut next_calcs = Vec::with_capacity(calcs.len());
    for calc in calcs {
        let v = eval_expr(&calc.expr, values, &next_calcs, tables, None, budget)?;
        next_calcs.push(v);
    }
    let mut next_series = if keep_series {
        Vec::with_capacity(series.len())
    } else {
        Vec::new()
    };
    let mut total_points = 0usize;
    for s in series {
        let start = eval_f64(&s.from, values, &next_calcs, tables, None, budget)?;
        let end = eval_f64(&s.to, values, &next_calcs, tables, None, budget)?;
        let mut pts = Vec::new();
        if start.is_finite() && end.is_finite() && end >= start {
            let cap = usize::from(s.max_points).min(MAX_SERIES_POINTS_PER);
            let span = libm::floor(end - start);
            let count = if !span.is_finite() || span >= (cap as f64) {
                cap
            } else {
                (span as usize).saturating_add(1).min(cap)
            };
            if keep_series && total_points.saturating_add(count) <= MAX_SERIES_POINTS_TOTAL {
                pts.reserve_exact(count);
            }
            for k in 0..count {
                total_points += 1;
                if total_points > MAX_SERIES_POINTS_TOTAL {
                    return Err(WireError::BudgetExceeded);
                }
                let var = start + (k as f64);
                let x = eval_f64(&s.x_expr, values, &next_calcs, tables, Some(var), budget)?;
                let y = eval_f64(&s.y_expr, values, &next_calcs, tables, Some(var), budget)?;
                if keep_series {
                    pts.push(SeriesPoint {
                        x: canonical_f64(x),
                        y: canonical_f64(y),
                    });
                }
            }
        }
        if keep_series {
            next_series.push(pts);
        }
    }
    Ok((next_calcs, next_series))
}

pub fn validate_expr(
    expr: &FormulaExpr,
    cell_count: usize,
    max_calc_exclusive: usize,
    tables: &[StaticTable],
    in_series: bool,
    depth: usize,
    count_nodes: &mut usize,
) -> Result<(), WireError> {
    if depth > MAX_EXPR_DEPTH {
        return Err(WireError::DepthExceeded);
    }
    let child = |e: &FormulaExpr, count_nodes: &mut usize| {
        validate_expr(
            e,
            cell_count,
            max_calc_exclusive,
            tables,
            in_series,
            depth + 1,
            count_nodes,
        )
    };
    match expr {
        FormulaExpr::Lit(ScalarValue::Str(s)) if s.len() > MAX_STRING_BYTES => {
            Err(WireError::BudgetExceeded)
        }
        FormulaExpr::Lit(_) => Ok(()),
        FormulaExpr::Cell(id) => {
            if usize::from(*id) < cell_count {
                Ok(())
            } else {
                Err(WireError::InvalidTag)
            }
        }
        FormulaExpr::Calc(id) => {
            if usize::from(*id) < max_calc_exclusive {
                Ok(())
            } else {
                Err(WireError::CyclicFormula)
            }
        }
        FormulaExpr::LoopVar => {
            if in_series {
                Ok(())
            } else {
                Err(WireError::InvalidTag)
            }
        }
        FormulaExpr::Unary(_, a) => child(a, count_nodes),
        FormulaExpr::Binary(_, a, b) => {
            child(a, count_nodes)?;
            child(b, count_nodes)
        }
        FormulaExpr::Ternary(c, t, f) => {
            child(c, count_nodes)?;
            child(t, count_nodes)?;
            child(f, count_nodes)
        }
        FormulaExpr::Math(f, args) => {
            if args.len() != f.arity() {
                return Err(WireError::InvalidTag);
            }
            for a in args {
                child(a, count_nodes)?;
            }
            Ok(())
        }
        FormulaExpr::Format(e, _) => child(e, count_nodes),
        FormulaExpr::Interp(parts) => {
            if parts.len() > 32 {
                return Err(WireError::BudgetExceeded);
            }
            for p in parts {
                if let InterpPart::Expr(e) = p {
                    child(e, count_nodes)?;
                }
            }
            Ok(())
        }
        FormulaExpr::TableLookup {
            table,
            row_idx,
            col,
        } => {
            let tbl = tables
                .get(usize::from(*table))
                .ok_or(WireError::InvalidTag)?;
            if usize::from(*col) >= tbl.cols.len() {
                return Err(WireError::InvalidTag);
            }
            child(row_idx, count_nodes)
        }
        FormulaExpr::TableCount {
            table,
            col,
            op: _,
            rhs,
        } => {
            if in_series {
                return Err(WireError::NestedTableScan);
            }
            *count_nodes += 1;
            if *count_nodes > MAX_COUNT_NODES {
                return Err(WireError::BudgetExceeded);
            }
            let tbl = tables
                .get(usize::from(*table))
                .ok_or(WireError::InvalidTag)?;
            if usize::from(*col) >= tbl.cols.len() {
                return Err(WireError::InvalidTag);
            }
            child(rhs, count_nodes)
        }
    }
}

fn spend(budget: &mut usize, ops: usize) -> Result<(), WireError> {
    *budget = budget.checked_sub(ops).ok_or(WireError::OpLimitExceeded)?;
    Ok(())
}

fn eval_math(
    func: MathFn,
    args: &[FormulaExpr],
    cells: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<f64, WireError> {
    if args.len() != func.arity() {
        return Err(WireError::InvalidTag);
    }
    let mut vals = [0.0f64; 3];
    for (slot, a) in vals.iter_mut().zip(args.iter()) {
        *slot = eval_f64(a, cells, calcs, tables, loop_var, budget)?;
    }
    let out = match func {
        MathFn::Abs => libm::fabs(vals[0]),
        MathFn::Floor => libm::floor(vals[0]),
        MathFn::Ceil => libm::ceil(vals[0]),
        MathFn::Round => {
            if vals[0].is_finite() {
                libm::floor(vals[0] + 0.5)
            } else {
                f64::NAN
            }
        }
        MathFn::Sqrt => {
            if vals[0] >= 0.0 {
                libm::sqrt(vals[0])
            } else {
                f64::NAN
            }
        }
        MathFn::Log => {
            if vals[0] > 0.0 {
                libm::log(vals[0])
            } else {
                f64::NAN
            }
        }
        MathFn::Exp => libm::exp(vals[0]),
        MathFn::Min => {
            if vals[0].is_nan() || vals[1].is_nan() {
                f64::NAN
            } else if vals[0] <= vals[1] {
                vals[0]
            } else {
                vals[1]
            }
        }
        MathFn::Max => {
            if vals[0].is_nan() || vals[1].is_nan() {
                f64::NAN
            } else if vals[0] >= vals[1] {
                vals[0]
            } else {
                vals[1]
            }
        }
        MathFn::Pow => libm::pow(vals[0], vals[1]),
        MathFn::Mod => {
            if vals[1] == 0.0 || !vals[0].is_finite() || !vals[1].is_finite() {
                f64::NAN
            } else {
                libm::fmod(vals[0], vals[1])
            }
        }
        MathFn::Clamp => {
            let (v, lo, hi) = (vals[0], vals[1], vals[2]);
            if v.is_nan() || lo.is_nan() || hi.is_nan() || lo > hi {
                f64::NAN
            } else if v < lo {
                lo
            } else if v > hi {
                hi
            } else {
                v
            }
        }
    };
    Ok(if out.is_finite() {
        canonical_f64(out)
    } else {
        f64::NAN
    })
}

fn eval_f64(
    expr: &FormulaExpr,
    cells: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<f64, WireError> {
    match expr {
        FormulaExpr::Lit(v) => {
            spend(budget, 1)?;
            Ok(v.as_number())
        }
        FormulaExpr::Cell(i) => {
            spend(budget, 1)?;
            cells
                .get(usize::from(*i))
                .map(ScalarValue::as_number)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::Calc(i) => {
            spend(budget, 1)?;
            calcs
                .get(usize::from(*i))
                .map(ScalarValue::as_number)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::LoopVar => {
            spend(budget, 1)?;
            Ok(canonical_f64(loop_var.ok_or(WireError::InvalidTag)?))
        }
        FormulaExpr::Unary(UnaryOp::Neg, inner) => {
            spend(budget, 1)?;
            Ok(canonical_f64(-eval_f64(
                inner, cells, calcs, tables, loop_var, budget,
            )?))
        }
        FormulaExpr::Unary(UnaryOp::Not, inner) => {
            spend(budget, 1)?;
            Ok(
                if !eval_bool(inner, cells, calcs, tables, loop_var, budget)? {
                    1.0
                } else {
                    0.0
                },
            )
        }
        FormulaExpr::Binary(op, lhs, rhs) => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                spend(budget, 1)?;
                let a = eval_f64(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_f64(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(eval_arith_f64(*op, a, b))
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                spend(budget, 1)?;
                let a = eval_f64(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_f64(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(if eval_cmp_f64(*op, a, b) { 1.0 } else { 0.0 })
            }
            BinaryOp::And | BinaryOp::Or => Ok(
                if eval_bool(expr, cells, calcs, tables, loop_var, budget)? {
                    1.0
                } else {
                    0.0
                },
            ),
            BinaryOp::Eq | BinaryOp::Ne => {
                Ok(eval_expr(expr, cells, calcs, tables, loop_var, budget)?.as_number())
            }
        },
        FormulaExpr::Ternary(cond, t, f) => {
            spend(budget, 1)?;
            if eval_bool(cond, cells, calcs, tables, loop_var, budget)? {
                eval_f64(t, cells, calcs, tables, loop_var, budget)
            } else {
                eval_f64(f, cells, calcs, tables, loop_var, budget)
            }
        }
        FormulaExpr::Math(func, args) => {
            spend(budget, 1)?;
            eval_math(*func, args, cells, calcs, tables, loop_var, budget)
        }
        FormulaExpr::TableLookup {
            table,
            row_idx,
            col,
        } => {
            spend(budget, 1)?;
            let tbl = tables
                .get(usize::from(*table))
                .ok_or(WireError::InvalidTag)?;
            if tbl.rows.is_empty() {
                return Ok(f64::NAN);
            }
            let raw = eval_f64(row_idx, cells, calcs, tables, loop_var, budget)?;
            let idx = if raw.is_nan() || raw < 0.0 {
                0usize
            } else {
                (libm::floor(raw) as usize).min(tbl.rows.len() - 1)
            };
            tbl.rows[idx]
                .get(usize::from(*col))
                .map(ScalarValue::as_number)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::TableCount {
            table,
            col,
            op,
            rhs,
        } => {
            spend(budget, 1)?;
            eval_table_count(
                *table, *col, *op, rhs, cells, calcs, tables, loop_var, budget,
            )
        }
        FormulaExpr::Format(_, _) | FormulaExpr::Interp(_) => {
            Ok(eval_expr(expr, cells, calcs, tables, loop_var, budget)?.as_number())
        }
    }
}

fn eval_bool(
    expr: &FormulaExpr,
    cells: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<bool, WireError> {
    match expr {
        FormulaExpr::Lit(v) => {
            spend(budget, 1)?;
            Ok(v.as_bool())
        }
        FormulaExpr::Cell(i) => {
            spend(budget, 1)?;
            cells
                .get(usize::from(*i))
                .map(ScalarValue::as_bool)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::Calc(i) => {
            spend(budget, 1)?;
            calcs
                .get(usize::from(*i))
                .map(ScalarValue::as_bool)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::Unary(UnaryOp::Not, inner) => {
            spend(budget, 1)?;
            Ok(!eval_bool(inner, cells, calcs, tables, loop_var, budget)?)
        }
        FormulaExpr::Binary(BinaryOp::And, lhs, rhs) => {
            spend(budget, 1)?;
            if !eval_bool(lhs, cells, calcs, tables, loop_var, budget)? {
                return Ok(false);
            }
            eval_bool(rhs, cells, calcs, tables, loop_var, budget)
        }
        FormulaExpr::Binary(BinaryOp::Or, lhs, rhs) => {
            spend(budget, 1)?;
            if eval_bool(lhs, cells, calcs, tables, loop_var, budget)? {
                return Ok(true);
            }
            eval_bool(rhs, cells, calcs, tables, loop_var, budget)
        }
        FormulaExpr::Binary(
            op @ (BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge),
            lhs,
            rhs,
        ) => {
            spend(budget, 1)?;
            let a = eval_f64(lhs, cells, calcs, tables, loop_var, budget)?;
            let b = eval_f64(rhs, cells, calcs, tables, loop_var, budget)?;
            Ok(eval_cmp_f64(*op, a, b))
        }
        FormulaExpr::Ternary(cond, t, f) => {
            spend(budget, 1)?;
            if eval_bool(cond, cells, calcs, tables, loop_var, budget)? {
                eval_bool(t, cells, calcs, tables, loop_var, budget)
            } else {
                eval_bool(f, cells, calcs, tables, loop_var, budget)
            }
        }
        _ => Ok(eval_expr(expr, cells, calcs, tables, loop_var, budget)?.as_bool()),
    }
}

fn eval_scalar_ref<'a>(
    expr: &'a FormulaExpr,
    cells: &'a [ScalarValue],
    calcs: &'a [ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<Cow<'a, ScalarValue>, WireError> {
    match expr {
        FormulaExpr::Lit(v) => {
            spend(budget, 1)?;
            Ok(Cow::Borrowed(v))
        }
        FormulaExpr::Cell(i) => {
            spend(budget, 1)?;
            cells
                .get(usize::from(*i))
                .map(Cow::Borrowed)
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::Calc(i) => {
            spend(budget, 1)?;
            calcs
                .get(usize::from(*i))
                .map(Cow::Borrowed)
                .ok_or(WireError::InvalidTag)
        }
        _ => Ok(Cow::Owned(eval_expr(
            expr, cells, calcs, tables, loop_var, budget,
        )?)),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_table_count(
    table: u16,
    col: u16,
    op: BinaryOp,
    rhs: &FormulaExpr,
    cells: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<f64, WireError> {
    let tbl = tables
        .get(usize::from(table))
        .ok_or(WireError::InvalidTag)?;
    let target = eval_scalar_ref(rhs, cells, calcs, tables, loop_var, budget)?;
    let mut count = 0u64;
    let col_idx = usize::from(col);
    for row in &tbl.rows {
        spend(budget, 1)?;
        let cell = row.get(col_idx).ok_or(WireError::InvalidTag)?;
        if eval_binary_ref_bool(op, cell, target.as_ref()) {
            count += 1;
        }
    }
    Ok(count as f64)
}

fn eval_expr(
    expr: &FormulaExpr,
    cells: &[ScalarValue],
    calcs: &[ScalarValue],
    tables: &[StaticTable],
    loop_var: Option<f64>,
    budget: &mut usize,
) -> Result<ScalarValue, WireError> {
    spend(budget, 1)?;
    match expr {
        FormulaExpr::Lit(v) => Ok(v.clone()),
        FormulaExpr::Cell(i) => cells
            .get(usize::from(*i))
            .cloned()
            .ok_or(WireError::InvalidTag),
        FormulaExpr::Calc(i) => calcs
            .get(usize::from(*i))
            .cloned()
            .ok_or(WireError::InvalidTag),
        FormulaExpr::LoopVar => Ok(ScalarValue::Number(canonical_f64(
            loop_var.ok_or(WireError::InvalidTag)?,
        ))),
        FormulaExpr::Unary(UnaryOp::Neg, inner) => Ok(ScalarValue::Number(canonical_f64(
            -eval_f64(inner, cells, calcs, tables, loop_var, budget)?,
        ))),
        FormulaExpr::Unary(UnaryOp::Not, inner) => Ok(ScalarValue::Bool(!eval_bool(
            inner, cells, calcs, tables, loop_var, budget,
        )?)),
        FormulaExpr::Binary(op, lhs, rhs) => match op {
            BinaryOp::And => {
                if !eval_bool(lhs, cells, calcs, tables, loop_var, budget)? {
                    return Ok(ScalarValue::Bool(false));
                }
                Ok(ScalarValue::Bool(eval_bool(
                    rhs, cells, calcs, tables, loop_var, budget,
                )?))
            }
            BinaryOp::Or => {
                if eval_bool(lhs, cells, calcs, tables, loop_var, budget)? {
                    return Ok(ScalarValue::Bool(true));
                }
                Ok(ScalarValue::Bool(eval_bool(
                    rhs, cells, calcs, tables, loop_var, budget,
                )?))
            }
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                let a = eval_f64(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_f64(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(ScalarValue::Number(eval_arith_f64(*op, a, b)))
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let a = eval_f64(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_f64(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(ScalarValue::Bool(eval_cmp_f64(*op, a, b)))
            }
            BinaryOp::Eq => {
                let a = eval_scalar_ref(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_scalar_ref(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(ScalarValue::Bool(a.as_ref() == b.as_ref()))
            }
            BinaryOp::Ne => {
                let a = eval_scalar_ref(lhs, cells, calcs, tables, loop_var, budget)?;
                let b = eval_scalar_ref(rhs, cells, calcs, tables, loop_var, budget)?;
                Ok(ScalarValue::Bool(a.as_ref() != b.as_ref()))
            }
        },
        FormulaExpr::Ternary(cond, t, f) => {
            if eval_bool(cond, cells, calcs, tables, loop_var, budget)? {
                eval_expr(t, cells, calcs, tables, loop_var, budget)
            } else {
                eval_expr(f, cells, calcs, tables, loop_var, budget)
            }
        }
        FormulaExpr::Math(func, args) => Ok(ScalarValue::Number(eval_math(
            *func, args, cells, calcs, tables, loop_var, budget,
        )?)),
        FormulaExpr::Format(inner, fmt) => {
            let v = eval_f64(inner, cells, calcs, tables, loop_var, budget)?;
            Ok(ScalarValue::Str(format_number(v, *fmt)))
        }
        FormulaExpr::Interp(parts) => {
            let est: usize = parts
                .iter()
                .map(|p| match p {
                    InterpPart::Literal(s) => s.len(),
                    InterpPart::Expr(_) => 12,
                })
                .sum();
            let mut out = String::with_capacity(est.min(MAX_INTERP_BYTES));
            let mut num_buf = [0u8; 64];
            for part in parts {
                match part {
                    InterpPart::Literal(s) => {
                        if out.len().saturating_add(s.len()) > MAX_INTERP_BYTES {
                            return Err(WireError::BudgetExceeded);
                        }
                        out.push_str(s);
                    }
                    InterpPart::Expr(FormulaExpr::Format(inner, fmt)) => {
                        spend(budget, 1)?;
                        let v = eval_f64(inner, cells, calcs, tables, loop_var, budget)?;
                        let s = format_number_buf(v, *fmt, &mut num_buf);
                        if out.len().saturating_add(s.len()) > MAX_INTERP_BYTES {
                            return Err(WireError::BudgetExceeded);
                        }
                        out.push_str(s);
                    }
                    InterpPart::Expr(e) => {
                        let val = eval_scalar_ref(e, cells, calcs, tables, loop_var, budget)?;
                        let piece: &str = match val.as_ref() {
                            ScalarValue::Number(v) => {
                                format_number_buf(*v, NumFmt::Plain, &mut num_buf)
                            }
                            ScalarValue::Bool(b) => {
                                if *b {
                                    "true"
                                } else {
                                    "false"
                                }
                            }
                            ScalarValue::Str(s) => s.as_str(),
                        };
                        if out.len().saturating_add(piece.len()) > MAX_INTERP_BYTES {
                            return Err(WireError::BudgetExceeded);
                        }
                        out.push_str(piece);
                    }
                }
            }
            Ok(ScalarValue::Str(out))
        }
        FormulaExpr::TableLookup {
            table,
            row_idx,
            col,
        } => {
            let tbl = tables
                .get(usize::from(*table))
                .ok_or(WireError::InvalidTag)?;
            if tbl.rows.is_empty() {
                return Ok(ScalarValue::Str(String::from("—")));
            }
            let raw = eval_f64(row_idx, cells, calcs, tables, loop_var, budget)?;
            let idx = if raw.is_nan() || raw < 0.0 {
                0usize
            } else {
                (libm::floor(raw) as usize).min(tbl.rows.len() - 1)
            };
            tbl.rows[idx]
                .get(usize::from(*col))
                .cloned()
                .ok_or(WireError::InvalidTag)
        }
        FormulaExpr::TableCount {
            table,
            col,
            op,
            rhs,
        } => Ok(ScalarValue::Number(eval_table_count(
            *table, *col, *op, rhs, cells, calcs, tables, loop_var, budget,
        )?)),
    }
}

#[inline]
fn eval_arith_f64(op: BinaryOp, a: f64, b: f64) -> f64 {
    let r = match op {
        BinaryOp::Add => a + b,
        BinaryOp::Sub => a - b,
        BinaryOp::Mul => a * b,
        BinaryOp::Div => {
            if b == 0.0 || !b.is_finite() {
                return f64::NAN;
            }
            a / b
        }
        _ => return f64::NAN,
    };
    if r.is_finite() {
        canonical_f64(r)
    } else {
        f64::NAN
    }
}

#[inline]
fn eval_cmp_f64(op: BinaryOp, a: f64, b: f64) -> bool {
    match op {
        BinaryOp::Lt => a < b,
        BinaryOp::Le => a <= b,
        BinaryOp::Gt => a > b,
        BinaryOp::Ge => a >= b,
        _ => false,
    }
}

#[inline]
fn eval_binary_ref_bool(op: BinaryOp, a: &ScalarValue, b: &ScalarValue) -> bool {
    match op {
        BinaryOp::Eq => a == b,
        BinaryOp::Ne => a != b,
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
            let r = eval_arith_f64(op, a.as_number(), b.as_number());
            r.is_finite() && r != 0.0
        }
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            eval_cmp_f64(op, a.as_number(), b.as_number())
        }
        BinaryOp::And => a.as_bool() && b.as_bool(),
        BinaryOp::Or => a.as_bool() || b.as_bool(),
    }
}
