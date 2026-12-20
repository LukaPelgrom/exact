//! Streaming flat JSONL → parserless binary `X3WD` compiler (`LLP 1210.000` D4.2,
//! `LLP 1219.000` D1, D4).
//!
//! Lowered line-by-line (< 1 ms/line):
//! - `init`, `cell`, `table`, `row`, `calc`, `series`, `node`, `patch`, `done`
//! - Fail-soft calc degradation during initial streaming: a malformed `calc` degrades that
//!   calc cell to literal `"—"` rather than aborting the widget stream.
//! - Actionable `JsonlDiagnostic { line, op, field, code, message, fix }` with 1-edit repair hints.
//! - Text-sink guardrail runs BEFORE `UNKNOWN_FIELD`: `href`, `src`, `class`, `d`, `points`,
//!   `component`, `serverAction`, and non-object string `"style"` always fail closed with
//!   `NON_TEXT_SINK` (`WireError::NonTextStringSink`).
//! - Semantic `"style": { surface?, tone?, emphasis?, padding?, gap?, align? }` lowers into
//!   a closed binary `SPT1` `StylePresetTable` (`<= 64` presets).
//! - Copy-on-write post-`done` `"patch"` op mutates existing `cells`/`calcs`/`nodes`, re-validates
//!   via `decode_x3wd` + `WidgetCellGraph::validate_defs()`, and emits a newly sealed `Skeleton` (`version += 1`).

use crate::diagnostics::{
    check_allowed_fields, check_forbidden_sinks, diag_to_wire_error, format_did_you_mean,
    json_to_expr, json_to_scalar, parse_and_intern_style, parse_diagram_attrs, parse_num_fmt,
    replace_or_push_text_sink, require_str, suggest_closest, BorrowedObj, BorrowedVal,
    JsonlDiagnostic, CANONICAL_CELL_KINDS, CANONICAL_CHART_MARKS, CANONICAL_NODE_KINDS,
    CANONICAL_OPS,
};
use crate::expr_parser::{parse_formula, parse_interp, ParseCtx};
use crate::math::compile_tex_to_wire;
use exact_engine_wire::DecodeBudget;
use exact_sdui_wire::{
    codec::try_seal_widget_skeleton, decode_x3wd, is_reserved_unrendered_kind_name,
    node_kind_from_rendered_name, try_encode_frame, AssignOp, CalcDef, CellDef, FormulaExpr, Frame,
    NodeAction, NodeAttr, NodeKind, Profile, ScalarValue, SeriesDef, StaticTable, StylePresetTable,
    WidgetCellGraph, WireError, WireNode, MAX_CALCS, MAX_CELLS, MAX_SERIES, MAX_TABLES,
    MAX_TABLE_ROWS_TOTAL,
};
use std::collections::BTreeMap;

const MAX_SANDBOXED_NODES: usize = 512;
const MAX_TABLE_COLS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct StreamFrame {
    pub bytes: Vec<u8>,
    pub degraded_calcs: usize,
}

#[derive(Clone)]
pub struct JsonlCompiler {
    id: String,
    title: String,
    cells: Vec<CellDef>,
    cell_index: BTreeMap<String, u16>,
    tables: Vec<StaticTable>,
    table_index: BTreeMap<String, u16>,
    calcs: Vec<CalcDef>,
    calc_index: BTreeMap<String, u16>,
    series: Vec<SeriesDef>,
    series_index: BTreeMap<String, u16>,
    nodes: Vec<WireNode>,
    node_index: BTreeMap<String, u16>,
    style_presets: StylePresetTable,
    total_table_rows: usize,
    degraded_calcs: usize,
    line_no: usize,
    version: u32,
    done: bool,
}

impl Default for JsonlCompiler {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            cells: Vec::new(),
            cell_index: BTreeMap::new(),
            tables: Vec::new(),
            table_index: BTreeMap::new(),
            calcs: Vec::new(),
            calc_index: BTreeMap::new(),
            series: Vec::new(),
            series_index: BTreeMap::new(),
            nodes: Vec::new(),
            node_index: BTreeMap::new(),
            style_presets: StylePresetTable::new(),
            total_table_rows: 0,
            degraded_calcs: 0,
            line_no: 0,
            version: 1,
            done: false,
        }
    }
}

impl JsonlCompiler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn degraded_calcs(&self) -> usize {
        self.degraded_calcs
    }

    pub fn line_no(&self) -> usize {
        self.line_no
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// Feed one JSONL line and return either streamable binary `X3WD` frames or a coarse `WireError`.
    pub fn feed_line(&mut self, line: &str) -> Result<Vec<StreamFrame>, WireError> {
        self.feed_line_checked(line).map_err(diag_to_wire_error)
    }

    /// Feed one JSONL line with full structured `JsonlDiagnostic` reporting (`LLP 1219.000` D4).
    pub fn feed_line_checked(&mut self, line: &str) -> Result<Vec<StreamFrame>, JsonlDiagnostic> {
        let mut out = Vec::new();
        self.feed_line_checked_into(line, &mut out)?;
        Ok(out)
    }

    pub(crate) fn feed_line_checked_into(
        &mut self,
        line: &str,
        out: &mut Vec<StreamFrame>,
    ) -> Result<(), JsonlDiagnostic> {
        self.line_no += 1;
        let line_no = self.line_no;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let v: BorrowedVal<'_> = serde_json::from_str(trimmed).map_err(|e| {
            JsonlDiagnostic::new(
                line_no,
                "",
                "",
                "JSON_SYNTAX",
                format!("invalid JSON object: {e}"),
                Some("emit one valid JSON object per line".into()),
            )
        })?;
        let Some(obj) = v.as_object() else {
            return Err(JsonlDiagnostic::new(
                line_no,
                "",
                "",
                "JSON_SYNTAX",
                "JSONL line must be a JSON object",
                Some("wrap fields in { ... }".into()),
            ));
        };
        let Some(op) = obj.get("op").and_then(BorrowedVal::as_str) else {
            return Err(JsonlDiagnostic::new(
                line_no,
                "",
                "op",
                "MISSING_FIELD",
                "missing required string field 'op'",
                Some(format!("use one of: {}", CANONICAL_OPS.join(", "))),
            ));
        };

        // Preserve backwards-compatible post-done no-op for non-patch ops, while allowing `"patch"` after `"done"`.
        if self.done && op != "patch" {
            return Ok(());
        }

        if !CANONICAL_OPS.contains(&op) {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                "op",
                "UNKNOWN_OP",
                format!("unknown op '{op}'"),
                format_did_you_mean(suggest_closest(op, CANONICAL_OPS.iter().copied())),
            ));
        }

        // Guardrail precedence: check NON_TEXT_SINK BEFORE UNKNOWN_FIELD!
        if op == "node" {
            check_forbidden_sinks(line_no, op, obj)?;
        }
        check_allowed_fields(line_no, op, obj)?;

        match op {
            "init" => {
                let id_str = obj.get("id").and_then(BorrowedVal::as_str).unwrap_or("w");
                let title_str = obj.get("title").and_then(BorrowedVal::as_str).unwrap_or("");
                self.id.clear();
                self.id.push_str(id_str);
                self.title.clear();
                self.title.push_str(title_str);
                let frame = Frame::Init {
                    id: std::mem::take(&mut self.id),
                    title: std::mem::take(&mut self.title),
                    envelope_digest: 0,
                };
                let res = try_encode_frame(Profile::Sandboxed, &frame);
                if let Frame::Init { id, title, .. } = frame {
                    self.id = id;
                    self.title = title;
                }
                let bytes = res.map_err(|e| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "title",
                        "BUDGET_EXCEEDED",
                        format!("init frame exceeded wire limits: {e:?}"),
                        Some("keep id <= 64 B and title <= 256 B UTF-8".into()),
                    )
                })?;
                out.push(StreamFrame {
                    bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                Ok(())
            }
            "cell" => {
                if self.cells.len() >= MAX_CELLS {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "id",
                        "BUDGET_EXCEEDED",
                        format!("cell count exceeds MAX_CELLS ({MAX_CELLS})"),
                        Some(format!("keep at most {MAX_CELLS} scalar cells")),
                    ));
                }
                let name = require_str(line_no, op, obj, "id")?;
                let kind = obj
                    .get("kind")
                    .and_then(BorrowedVal::as_str)
                    .unwrap_or("number");
                let init = match kind {
                    "number" => ScalarValue::Number(
                        obj.get("value")
                            .and_then(BorrowedVal::as_f64)
                            .unwrap_or(0.0),
                    ),
                    "bool" | "boolean" => ScalarValue::Bool(
                        obj.get("value")
                            .and_then(BorrowedVal::as_bool)
                            .unwrap_or(false),
                    ),
                    "string" => ScalarValue::Str(
                        obj.get("value")
                            .and_then(BorrowedVal::as_str)
                            .unwrap_or("")
                            .to_owned(),
                    ),
                    other => {
                        return Err(JsonlDiagnostic::new(
                            line_no,
                            op,
                            "kind",
                            "UNKNOWN_KIND",
                            format!("unknown cell kind '{other}'"),
                            format_did_you_mean(suggest_closest(
                                other,
                                CANONICAL_CELL_KINDS.iter().copied(),
                            )),
                        ));
                    }
                };
                let idx = self.cells.len() as u16;
                self.cells.push(CellDef {
                    name: name.to_owned(),
                    init,
                });
                self.cell_index.insert(name.to_owned(), idx);
                Ok(())
            }
            "table" => {
                if self.tables.len() >= MAX_TABLES {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "id",
                        "BUDGET_EXCEEDED",
                        format!("table count exceeds MAX_TABLES ({MAX_TABLES})"),
                        Some(format!("keep at most {MAX_TABLES} static tables")),
                    ));
                }
                let name = require_str(line_no, op, obj, "id")?;
                let cols_val =
                    obj.get("cols")
                        .and_then(BorrowedVal::as_array)
                        .ok_or_else(|| {
                            JsonlDiagnostic::new(
                                line_no,
                                op,
                                "cols",
                                "MISSING_FIELD",
                                "table requires array field 'cols'",
                                Some("add \"cols\": [\"col1\", \"col2\"]".into()),
                            )
                        })?;
                if cols_val.is_empty() || cols_val.len() > MAX_TABLE_COLS {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "cols",
                        "BUDGET_EXCEEDED",
                        format!("table 'cols' must have between 1 and {MAX_TABLE_COLS} columns"),
                        Some(format!("use 1..={MAX_TABLE_COLS} column names")),
                    ));
                }
                let cols: Vec<String> = cols_val
                    .iter()
                    .map(|c| {
                        c.as_str().map(str::to_owned).ok_or_else(|| {
                            JsonlDiagnostic::new(
                                line_no,
                                op,
                                "cols",
                                "KIND_MISMATCH",
                                "every column name in 'cols' must be a string",
                                None,
                            )
                        })
                    })
                    .collect::<Result<_, _>>()?;
                let idx = self.tables.len() as u16;
                self.tables.push(StaticTable {
                    name: name.to_owned(),
                    cols,
                    rows: Vec::new(),
                });
                self.table_index.insert(name.to_owned(), idx);
                Ok(())
            }
            "row" => {
                if self.total_table_rows >= MAX_TABLE_ROWS_TOTAL {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "table",
                        "BUDGET_EXCEEDED",
                        format!(
                            "total table rows exceed MAX_TABLE_ROWS_TOTAL ({MAX_TABLE_ROWS_TOTAL})"
                        ),
                        Some(format!(
                            "keep at most {MAX_TABLE_ROWS_TOTAL} rows across all tables"
                        )),
                    ));
                }
                let tbl_name = require_str(line_no, op, obj, "table")?;
                let Some(&tbl_idx) = self.table_index.get(tbl_name) else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "table",
                        "UNKNOWN_REF",
                        format!("unknown table '{tbl_name}'"),
                        format_did_you_mean(suggest_closest(
                            tbl_name,
                            self.table_index.keys().map(String::as_str),
                        )),
                    ));
                };
                let vals = obj
                    .get("vals")
                    .and_then(BorrowedVal::as_array)
                    .ok_or_else(|| {
                        JsonlDiagnostic::new(
                            line_no,
                            op,
                            "vals",
                            "MISSING_FIELD",
                            "row requires array field 'vals'",
                            None,
                        )
                    })?;
                let row: Vec<ScalarValue> = vals.iter().map(json_to_scalar).collect();
                let frame = Frame::AppendRow {
                    table_idx: tbl_idx,
                    values: row,
                };
                let bytes = try_encode_frame(Profile::Sandboxed, &frame).map_err(|e| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "vals",
                        "BUDGET_EXCEEDED",
                        format!("row exceeded wire limits: {e:?}"),
                        Some("keep <= 16 values and each string <= 1,024 B UTF-8".into()),
                    )
                })?;
                if let Frame::AppendRow { values, .. } = frame {
                    self.tables[usize::from(tbl_idx)].rows.push(values);
                }
                self.total_table_rows += 1;
                out.push(StreamFrame {
                    bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                Ok(())
            }
            "calc" => {
                if self.calcs.len() >= MAX_CALCS {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "id",
                        "BUDGET_EXCEEDED",
                        format!("calc count exceeds MAX_CALCS ({MAX_CALCS})"),
                        Some(format!("keep at most {MAX_CALCS} calc formulas")),
                    ));
                }
                let name = require_str(line_no, op, obj, "id")?;
                let expr_str = obj.get("expr").and_then(BorrowedVal::as_str).unwrap_or("");
                let ctx = ParseCtx {
                    cells: &self.cell_index,
                    calcs: &self.calc_index,
                    tables: &self.tables,
                    loop_var: None,
                };
                // Fail-soft cell degradation (D4.2): a malformed calc degrades to "—"
                // instead of aborting the widget stream.
                let expr = match parse_formula(expr_str, &ctx) {
                    Ok(e) => e,
                    Err(_) => {
                        self.degraded_calcs += 1;
                        FormulaExpr::Lit(ScalarValue::Str(String::from("—")))
                    }
                };
                let idx = self.calcs.len() as u16;
                self.calcs.push(CalcDef {
                    name: name.to_owned(),
                    expr,
                });
                self.calc_index.insert(name.to_owned(), idx);
                Ok(())
            }
            "series" => {
                if self.series.len() >= MAX_SERIES {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "id",
                        "BUDGET_EXCEEDED",
                        format!("series count exceeds MAX_SERIES ({MAX_SERIES})"),
                        Some(format!("keep at most {MAX_SERIES} series generators")),
                    ));
                }
                let name = require_str(line_no, op, obj, "id")?;
                let var = obj.get("var").and_then(BorrowedVal::as_str).unwrap_or("i");
                let ctx = ParseCtx {
                    cells: &self.cell_index,
                    calcs: &self.calc_index,
                    tables: &self.tables,
                    loop_var: Some(var),
                };
                let from = json_to_expr(line_no, op, "from", obj.get("from"), &ctx)?;
                let to = json_to_expr(line_no, op, "to", obj.get("to"), &ctx)?;
                let max_raw = match obj.get("max") {
                    None => 60u64,
                    Some(v) => v.as_u64().ok_or_else(|| {
                        JsonlDiagnostic::new(
                            line_no,
                            op,
                            "max",
                            "TYPE_MISMATCH",
                            "series 'max' must be a positive integer",
                            Some(format!(
                                "set \"max\" to an integer between 1 and {}",
                                exact_sdui_wire::MAX_SERIES_POINTS_PER
                            )),
                        )
                    })?,
                };
                if max_raw == 0 || max_raw > exact_sdui_wire::MAX_SERIES_POINTS_PER as u64 {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "max",
                        "BUDGET_EXCEEDED",
                        format!(
                            "series 'max' must be between 1 and {}, got {max_raw}",
                            exact_sdui_wire::MAX_SERIES_POINTS_PER
                        ),
                        Some(format!(
                            "set \"max\" to an integer <= {}",
                            exact_sdui_wire::MAX_SERIES_POINTS_PER
                        )),
                    ));
                }
                let max_points = max_raw as u16;
                let x_expr = json_to_expr(line_no, op, "x", obj.get("x"), &ctx)?;
                let y_expr = json_to_expr(line_no, op, "y", obj.get("y"), &ctx)?;
                let idx = self.series.len() as u16;
                self.series.push(SeriesDef {
                    name: name.to_owned(),
                    from,
                    to,
                    max_points,
                    x_expr,
                    y_expr,
                });
                self.series_index.insert(name.to_owned(), idx);
                Ok(())
            }
            "node" => {
                if self.nodes.len() >= MAX_SANDBOXED_NODES {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "id",
                        "BUDGET_EXCEEDED",
                        format!("node count exceeds sandboxed ceiling ({MAX_SANDBOXED_NODES})"),
                        Some(format!("keep at most {MAX_SANDBOXED_NODES} widget nodes")),
                    ));
                }
                let node = self.compile_node(line_no, obj)?;
                let frame = Frame::AppendNode(node);
                let bytes = try_encode_frame(Profile::Sandboxed, &frame).map_err(|e| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "",
                        "BUDGET_EXCEEDED",
                        format!("node exceeded wire limits: {e:?}"),
                        None,
                    )
                })?;
                let node_id = obj.get("id").and_then(BorrowedVal::as_str).unwrap_or("");
                let idx = self.nodes.len() as u16;
                if !node_id.is_empty() {
                    self.node_index.insert(node_id.to_owned(), idx);
                }
                if let Frame::AppendNode(node) = frame {
                    self.nodes.push(node);
                }
                out.push(StreamFrame {
                    bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                Ok(())
            }
            "patch" => self.apply_patch(line_no, obj, out),
            "done" => {
                if self.id.is_empty() {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "op",
                        "MISSING_INIT",
                        "cannot finalize widget before an 'init' op",
                        Some("emit {\"op\":\"init\",\"id\":\"...\",\"title\":\"...\"} before \"done\"".into()),
                    ));
                }
                let (skel_bytes, done_bytes) = self.seal_and_validate_skeleton(line_no, "done")?;
                // A failed seal leaves the document open for repair.
                self.done = true;
                out.push(StreamFrame {
                    bytes: skel_bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                out.push(StreamFrame {
                    bytes: done_bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                Ok(())
            }
            _ => unreachable!("op already validated against CANONICAL_OPS"),
        }
    }

    /// Convenience helper: compile an entire multi-line JSONL document into binary `X3WD` frames.
    pub fn compile_document(jsonl: &str) -> Result<(Vec<StreamFrame>, usize), WireError> {
        let mut compiler = Self::new();
        let mut frames = Vec::new();
        for line in jsonl.lines() {
            compiler
                .feed_line_checked_into(line, &mut frames)
                .map_err(diag_to_wire_error)?;
        }
        Ok((frames, compiler.degraded_calcs()))
    }

    fn seal_and_validate_skeleton(
        &mut self,
        line_no: usize,
        op: &'static str,
    ) -> Result<(Vec<u8>, Vec<u8>), JsonlDiagnostic> {
        WidgetCellGraph::validate_defs(&self.cells, &self.tables, &self.calcs, &self.series)
            .map_err(|e| match e {
                WireError::CyclicFormula => JsonlDiagnostic::new(
                    line_no,
                    op,
                    "calcs",
                    "CYCLE_DETECTED",
                    format!("{op} introduced a cyclic or forward calc dependency"),
                    Some("ensure each calc only references earlier calcs or cells".into()),
                ),
                WireError::BudgetExceeded | WireError::NestedTableScan => JsonlDiagnostic::new(
                    line_no,
                    op,
                    "",
                    "BUDGET_EXCEEDED",
                    format!("{op} exceeded widget cell graph budget: {e:?}"),
                    None,
                ),
                other => JsonlDiagnostic::new(
                    line_no,
                    op,
                    "",
                    "GRAPH_INVALID",
                    format!("{op} failed WidgetCellGraph validation: {other:?}"),
                    None,
                ),
            })?;

        let style_ir = self.style_presets.encode();
        StylePresetTable::decode(&style_ir).map_err(|e| {
            JsonlDiagnostic::new(
                line_no,
                op,
                "style",
                "UNKNOWN_STYLE",
                format!("sealed SPT1 style table invalid: {e:?}"),
                None,
            )
        })?;
        // Temporarily move owned vectors into `Frame::Skeleton` for zero-clone encoding,
        // then unconditionally restore them before returning.
        let provisional = Frame::Skeleton {
            skeleton_id: 0,
            version: self.version,
            cells: std::mem::take(&mut self.cells),
            tables: std::mem::take(&mut self.tables),
            calcs: std::mem::take(&mut self.calcs),
            series: std::mem::take(&mut self.series),
            nodes: std::mem::take(&mut self.nodes),
            style_ir,
        };
        let sealed = try_seal_widget_skeleton(&provisional);
        if let Frame::Skeleton {
            cells,
            tables,
            calcs,
            series,
            nodes,
            ..
        } = provisional
        {
            self.cells = cells;
            self.tables = tables;
            self.calcs = calcs;
            self.series = series;
            self.nodes = nodes;
        }
        let map_enc = |e: WireError| {
            let code = match e {
                WireError::BudgetExceeded => "BUDGET_EXCEEDED",
                WireError::NonTextStringSink => "NON_TEXT_SINK",
                _ => "WIRE_ENCODE",
            };
            JsonlDiagnostic::new(
                line_no,
                op,
                "",
                code,
                format!("failed checked X3WD encoding: {e:?}"),
                None,
            )
        };
        let (skel_bytes, skeleton_id) = sealed.map_err(map_enc)?;
        let done_bytes =
            try_encode_frame(Profile::Sandboxed, &Frame::Done { skeleton_id }).map_err(map_enc)?;
        let mut budget = DecodeBudget::sandboxed_widget().track();
        decode_x3wd(&skel_bytes, &mut budget).map_err(|e| {
            let code = match e {
                WireError::BudgetExceeded => "BUDGET_EXCEEDED",
                WireError::NonTextStringSink => "NON_TEXT_SINK",
                _ => "WIRE_DECODE",
            };
            JsonlDiagnostic::new(
                line_no,
                op,
                "",
                code,
                format!("sealed skeleton failed decode_x3wd: {e:?}"),
                None,
            )
        })?;
        Ok((skel_bytes, done_bytes))
    }

    /// Copy-on-write compiler-only `"patch"` op (`LLP 1219.000` D4): stages only touched fields,
    /// validates via `decode_x3wd` + `WidgetCellGraph::validate_defs()`, and commits atomically.
    fn apply_patch(
        &mut self,
        line_no: usize,
        obj: &BorrowedObj<'_>,
        out: &mut Vec<StreamFrame>,
    ) -> Result<(), JsonlDiagnostic> {
        let mut staged_cells: Option<Vec<CellDef>> = None;
        let mut staged_calcs: Option<Vec<CalcDef>> = None;
        let mut staged_nodes: Option<Vec<WireNode>> = None;
        let mut staged_styles: Option<StylePresetTable> = None;

        if let Some(cells_val) = obj.get("cells") {
            let Some(cells_map) = cells_val.as_object() else {
                return Err(JsonlDiagnostic::new(
                    line_no,
                    "patch",
                    "cells",
                    "KIND_MISMATCH",
                    "'cells' in patch must be an object mapping cell id -> new initial scalar",
                    None,
                ));
            };
            let cells = staged_cells.get_or_insert_with(|| self.cells.clone());
            for (cell_id, val) in cells_map.iter() {
                let Some(&idx) = self.cell_index.get(cell_id) else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("cells.{cell_id}"),
                        "UNKNOWN_REF",
                        format!("unknown cell '{cell_id}' in patch"),
                        format_did_you_mean(suggest_closest(
                            cell_id,
                            self.cell_index.keys().map(String::as_str),
                        )),
                    ));
                };
                let existing = &cells[usize::from(idx)].init;
                let next_val = match existing {
                    ScalarValue::Number(_) => val.as_f64().map(ScalarValue::Number),
                    ScalarValue::Bool(_) => val.as_bool().map(ScalarValue::Bool),
                    ScalarValue::Str(_) => val.as_str().map(|s| ScalarValue::Str(s.to_owned())),
                };
                let Some(typed_val) = next_val else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("cells.{cell_id}"),
                        "KIND_MISMATCH",
                        format!("patch cannot change scalar kind of cell '{cell_id}'"),
                        Some("preserve the original number/bool/string cell kind".into()),
                    ));
                };
                cells[usize::from(idx)].init = typed_val;
            }
        }

        if let Some(calcs_val) = obj.get("calcs") {
            let Some(calcs_map) = calcs_val.as_object() else {
                return Err(JsonlDiagnostic::new(
                    line_no,
                    "patch",
                    "calcs",
                    "KIND_MISMATCH",
                    "'calcs' in patch must be an object mapping calc id -> formula expression",
                    None,
                ));
            };
            let calcs = staged_calcs.get_or_insert_with(|| self.calcs.clone());
            let ctx = ParseCtx {
                cells: &self.cell_index,
                calcs: &self.calc_index,
                tables: &self.tables,
                loop_var: None,
            };
            for (calc_id, val) in calcs_map.iter() {
                let Some(&idx) = self.calc_index.get(calc_id) else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("calcs.{calc_id}"),
                        "UNKNOWN_REF",
                        format!("unknown calc '{calc_id}' in patch"),
                        format_did_you_mean(suggest_closest(
                            calc_id,
                            self.calc_index.keys().map(String::as_str),
                        )),
                    ));
                };
                let Some(expr_str) = val.as_str() else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("calcs.{calc_id}"),
                        "KIND_MISMATCH",
                        format!("calc patch for '{calc_id}' must be a formula string"),
                        None,
                    ));
                };
                let expr = parse_formula(expr_str, &ctx).map_err(|e| {
                    JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("calcs.{calc_id}"),
                        "UNKNOWN_REF",
                        format!("invalid formula for calc '{calc_id}': {e:?}"),
                        None,
                    )
                })?;
                calcs[usize::from(idx)].expr = expr;
            }
        }

        if let Some(nodes_val) = obj.get("nodes") {
            let Some(nodes_map) = nodes_val.as_object() else {
                return Err(JsonlDiagnostic::new(
                    line_no,
                    "patch",
                    "nodes",
                    "KIND_MISMATCH",
                    "'nodes' in patch must be an object mapping node id -> node patch object",
                    None,
                ));
            };
            const PATCH_NODE_FIELDS: &[&str] = &[
                "text",
                "label",
                "placeholder",
                "when",
                "min",
                "max",
                "step",
                "style",
            ];
            let nodes = staged_nodes.get_or_insert_with(|| self.nodes.clone());
            let ctx = ParseCtx {
                cells: &self.cell_index,
                calcs: &self.calc_index,
                tables: &self.tables,
                loop_var: None,
            };
            for (node_id, patch_val) in nodes_map.iter() {
                let Some(&idx) = self.node_index.get(node_id) else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("nodes.{node_id}"),
                        "UNKNOWN_REF",
                        format!("unknown node '{node_id}' in patch"),
                        format_did_you_mean(suggest_closest(
                            node_id,
                            self.node_index.keys().map(String::as_str),
                        )),
                    ));
                };
                let Some(patch_obj) = patch_val.as_object() else {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        "patch",
                        format!("nodes.{node_id}"),
                        "KIND_MISMATCH",
                        format!("node patch for '{node_id}' must be an object"),
                        None,
                    ));
                };
                check_forbidden_sinks(line_no, "patch", patch_obj)?;
                for key in patch_obj.keys() {
                    if !PATCH_NODE_FIELDS.contains(&key) {
                        return Err(JsonlDiagnostic::new(
                            line_no,
                            "patch",
                            format!("nodes.{node_id}.{key}"),
                            "UNKNOWN_FIELD",
                            format!("unknown node patch field '{key}'"),
                            format_did_you_mean(suggest_closest(
                                key,
                                PATCH_NODE_FIELDS.iter().copied(),
                            )),
                        ));
                    }
                }
                let style_rule_opt = if let Some(style_val) = patch_obj.get("style") {
                    let styles = staged_styles.get_or_insert_with(|| self.style_presets.clone());
                    Some(parse_and_intern_style(line_no, "patch", style_val, styles)?)
                } else {
                    None
                };
                let node = &mut nodes[usize::from(idx)];
                if let Some(sr) = style_rule_opt {
                    node.style_rule = sr;
                }
                if let Some(text) = patch_obj.get("text").and_then(BorrowedVal::as_str) {
                    let expr = parse_interp(text, &ctx).map_err(|_| {
                        JsonlDiagnostic::new(
                            line_no,
                            "patch",
                            format!("nodes.{node_id}.text"),
                            "UNKNOWN_REF",
                            "invalid interpolation expression in patched 'text'",
                            None,
                        )
                    })?;
                    replace_or_push_text_sink(&mut node.attrs, 0, expr);
                }
                if let Some(label) = patch_obj.get("label").and_then(BorrowedVal::as_str) {
                    let expr = parse_interp(label, &ctx).map_err(|_| {
                        JsonlDiagnostic::new(
                            line_no,
                            "patch",
                            format!("nodes.{node_id}.label"),
                            "UNKNOWN_REF",
                            "invalid interpolation expression in patched 'label'",
                            None,
                        )
                    })?;
                    replace_or_push_text_sink(&mut node.attrs, 1, expr);
                }
                if let Some(ph) = patch_obj.get("placeholder").and_then(BorrowedVal::as_str) {
                    replace_or_push_text_sink(
                        &mut node.attrs,
                        3,
                        FormulaExpr::Lit(ScalarValue::Str(ph.to_owned())),
                    );
                }
                if let Some(when_str) = patch_obj.get("when").and_then(BorrowedVal::as_str) {
                    let expr = parse_formula(when_str, &ctx).map_err(|_| {
                        JsonlDiagnostic::new(
                            line_no,
                            "patch",
                            format!("nodes.{node_id}.when"),
                            "UNKNOWN_REF",
                            "invalid boolean expression in patched 'when'",
                            None,
                        )
                    })?;
                    node.attrs.retain(|a| !matches!(a, NodeAttr::Visibility(_)));
                    node.attrs.push(NodeAttr::Visibility(expr));
                }
                for (key, prop_tag) in [("min", 0u8), ("max", 1u8), ("step", 2u8)] {
                    if let Some(val) = patch_obj.get(key).and_then(BorrowedVal::as_f64) {
                        node.attrs
                            .retain(|a| !matches!(a, NodeAttr::NumericProp { prop, .. } if *prop == prop_tag));
                        node.attrs.push(NodeAttr::NumericProp {
                            prop: prop_tag,
                            value: val,
                        });
                    }
                }
            }
        }

        // Swap staged fields into `self` for validation/sealing; roll back cleanly on error.
        let prev_version = self.version;
        let prev_done = self.done;
        if let Some(ref mut c) = staged_cells {
            std::mem::swap(&mut self.cells, c);
        }
        if let Some(ref mut c) = staged_calcs {
            std::mem::swap(&mut self.calcs, c);
        }
        if let Some(ref mut n) = staged_nodes {
            std::mem::swap(&mut self.nodes, n);
        }
        if let Some(ref mut s) = staged_styles {
            std::mem::swap(&mut self.style_presets, s);
        }
        self.version = prev_version.saturating_add(1);
        self.done = true;

        match self.seal_and_validate_skeleton(line_no, "patch") {
            Ok((skel_bytes, done_bytes)) => {
                out.push(StreamFrame {
                    bytes: skel_bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                out.push(StreamFrame {
                    bytes: done_bytes,
                    degraded_calcs: self.degraded_calcs,
                });
                Ok(())
            }
            Err(err) => {
                self.version = prev_version;
                self.done = prev_done;
                if let Some(c) = staged_cells {
                    self.cells = c;
                }
                if let Some(c) = staged_calcs {
                    self.calcs = c;
                }
                if let Some(n) = staged_nodes {
                    self.nodes = n;
                }
                if let Some(s) = staged_styles {
                    self.style_presets = s;
                }
                Err(err)
            }
        }
    }

    fn compile_node(
        &mut self,
        line_no: usize,
        obj: &BorrowedObj<'_>,
    ) -> Result<WireNode, JsonlDiagnostic> {
        let op = "node";
        let parent_str = obj
            .get("parent")
            .and_then(BorrowedVal::as_str)
            .unwrap_or("root");
        let parent = if parent_str.is_empty() {
            u16::MAX
        } else if parent_str == "root" {
            self.node_index.get("root").copied().unwrap_or(u16::MAX)
        } else {
            *self.node_index.get(parent_str).ok_or_else(|| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "parent",
                    "CYCLIC_PARENT",
                    format!("unknown or undeclared parent node '{parent_str}'"),
                    format_did_you_mean(suggest_closest(
                        parent_str,
                        self.node_index.keys().map(String::as_str),
                    )),
                )
            })?
        };
        let kind_str = obj
            .get("kind")
            .and_then(BorrowedVal::as_str)
            .ok_or_else(|| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "kind",
                    "MISSING_FIELD",
                    "node requires string field 'kind'",
                    Some("e.g. \"kind\": \"text\"".into()),
                )
            })?;
        let kind = if let Some(k) = node_kind_from_rendered_name(kind_str) {
            k
        } else if is_reserved_unrendered_kind_name(kind_str) {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                "kind",
                "UNSUPPORTED_NODE_KIND",
                format!("node kind '{kind_str}' is reserved and not rendered across all hosts"),
                Some(
                    "use rendered kinds: column|row|card|grid|text|kpi|button|slider|switch|input|chart|math|diagram|preview-card"
                        .into(),
                ),
            ));
        } else {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                "kind",
                "UNKNOWN_KIND",
                format!("unsupported node kind '{kind_str}'"),
                format_did_you_mean(suggest_closest(
                    kind_str,
                    CANONICAL_NODE_KINDS.iter().copied(),
                )),
            ));
        };

        let style_rule = if let Some(style_val) = obj.get("style") {
            parse_and_intern_style(line_no, op, style_val, &mut self.style_presets)?
        } else {
            0
        };

        let ctx = ParseCtx {
            cells: &self.cell_index,
            calcs: &self.calc_index,
            tables: &self.tables,
            loop_var: None,
        };
        let mut attrs = Vec::new();
        if let Some(text) = obj.get("text").and_then(BorrowedVal::as_str) {
            let expr = parse_interp(text, &ctx).map_err(|e| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "text",
                    "UNKNOWN_REF",
                    format!("invalid interpolation in 'text': {e:?}"),
                    None,
                )
            })?;
            attrs.push(NodeAttr::TextSink { sink: 0, expr });
        }
        if let Some(label) = obj.get("label").and_then(BorrowedVal::as_str) {
            let expr = parse_interp(label, &ctx).map_err(|e| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "label",
                    "UNKNOWN_REF",
                    format!("invalid interpolation in 'label': {e:?}"),
                    None,
                )
            })?;
            attrs.push(NodeAttr::TextSink { sink: 1, expr });
        }
        if let Some(ref_name) = obj.get("ref").and_then(BorrowedVal::as_str) {
            let expr = if let Some(&c) = self.calc_index.get(ref_name) {
                FormulaExpr::Calc(c)
            } else if let Some(&c) = self.cell_index.get(ref_name) {
                FormulaExpr::Cell(c)
            } else {
                parse_formula(ref_name, &ctx).map_err(|_| {
                    let all_syms = self
                        .calc_index
                        .keys()
                        .chain(self.cell_index.keys())
                        .map(String::as_str);
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "ref",
                        "UNKNOWN_REF",
                        format!("unknown cell or calc reference '{ref_name}'"),
                        format_did_you_mean(suggest_closest(ref_name, all_syms)),
                    )
                })?
            };
            let expr = if let Some(fmt_name) = obj.get("fmt").and_then(BorrowedVal::as_str) {
                let fmt = parse_num_fmt(line_no, op, fmt_name)?;
                attrs.push(NodeAttr::FormatHint(fmt));
                FormulaExpr::Format(Box::new(expr), fmt)
            } else {
                expr
            };
            attrs.push(NodeAttr::TextSink { sink: 2, expr });
        } else if let Some(fmt_name) = obj.get("fmt").and_then(BorrowedVal::as_str) {
            let fmt = parse_num_fmt(line_no, op, fmt_name)?;
            attrs.push(NodeAttr::FormatHint(fmt));
        }
        if let Some(ph) = obj.get("placeholder").and_then(BorrowedVal::as_str) {
            attrs.push(NodeAttr::TextSink {
                sink: 3,
                expr: FormulaExpr::Lit(ScalarValue::Str(ph.to_owned())),
            });
        }
        if let Some(cell_name) = obj.get("cell").and_then(BorrowedVal::as_str) {
            let &idx = self.cell_index.get(cell_name).ok_or_else(|| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "cell",
                    "UNKNOWN_REF",
                    format!("unknown cell '{cell_name}'"),
                    format_did_you_mean(suggest_closest(
                        cell_name,
                        self.cell_index.keys().map(String::as_str),
                    )),
                )
            })?;
            attrs.push(NodeAttr::BindingCell(idx));
        }
        for (key, prop_tag) in [
            ("min", 0u8),
            ("max", 1u8),
            ("step", 2u8),
            ("columns", 3u8),
            ("gap", 4u8),
        ] {
            if let Some(val) = obj.get(key).and_then(BorrowedVal::as_f64) {
                attrs.push(NodeAttr::NumericProp {
                    prop: prop_tag,
                    value: val,
                });
            } else if key == "gap" {
                if let Some(tok) = obj.get(key).and_then(BorrowedVal::as_str) {
                    if let Some(ord) = exact_sdui_wire::StylePreset::spacing_from_name(tok) {
                        const GAP_PX: [f64; 6] = [0.0, 4.0, 8.0, 12.0, 16.0, 24.0];
                        if let Some(&px) = GAP_PX.get(usize::from(ord)) {
                            attrs.push(NodeAttr::NumericProp {
                                prop: prop_tag,
                                value: px,
                            });
                        }
                    }
                }
            }
        }
        if let Some(series_name) = obj.get("series").and_then(BorrowedVal::as_str) {
            let &series_idx = self.series_index.get(series_name).ok_or_else(|| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "series",
                    "UNKNOWN_REF",
                    format!("unknown series '{series_name}'"),
                    format_did_you_mean(suggest_closest(
                        series_name,
                        self.series_index.keys().map(String::as_str),
                    )),
                )
            })?;
            let mark_str = obj
                .get("mark")
                .and_then(BorrowedVal::as_str)
                .unwrap_or("line");
            let mark = match mark_str {
                "line" => 0,
                "bar" => 1,
                "area" => 2,
                "scatter" => 3,
                "pie" => 4,
                "sparkline" => 5,
                other => {
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        "mark",
                        "UNKNOWN_KIND",
                        format!("unknown chart mark '{other}'"),
                        format_did_you_mean(suggest_closest(
                            other,
                            CANONICAL_CHART_MARKS.iter().copied(),
                        )),
                    ));
                }
            };
            attrs.push(NodeAttr::ChartSpec { mark, series_idx });
        }
        if kind == NodeKind::Math {
            if let Some(tex) = obj.get("tex").and_then(BorrowedVal::as_str) {
                let bytes = compile_tex_to_wire(tex).map_err(|_| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "tex",
                        "BUDGET_EXCEEDED",
                        "TeX math input exceeded budget or failed parse",
                        None,
                    )
                })?;
                attrs.push(NodeAttr::MathAst(bytes));
            }
        }
        if kind == NodeKind::Diagram {
            parse_diagram_attrs(line_no, op, obj, &mut attrs)?;
        }
        if let Some(tbl_name) = obj.get("table").and_then(BorrowedVal::as_str) {
            let &idx = self.table_index.get(tbl_name).ok_or_else(|| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "table",
                    "UNKNOWN_REF",
                    format!("unknown table '{tbl_name}'"),
                    format_did_you_mean(suggest_closest(
                        tbl_name,
                        self.table_index.keys().map(String::as_str),
                    )),
                )
            })?;
            attrs.push(NodeAttr::EachTable(idx));
        }
        if let Some(when_str) = obj.get("when").and_then(BorrowedVal::as_str) {
            let expr = parse_formula(when_str, &ctx).map_err(|e| {
                JsonlDiagnostic::new(
                    line_no,
                    op,
                    "when",
                    "UNKNOWN_REF",
                    format!("invalid visibility formula in 'when': {e:?}"),
                    None,
                )
            })?;
            attrs.push(NodeAttr::Visibility(expr));
        }
        let action = if let Some(press) = obj.get("onPress").and_then(BorrowedVal::as_object) {
            let mut assignments = Vec::new();
            if let Some(set_obj) = press.get("set").and_then(BorrowedVal::as_object) {
                for (target, rhs_val) in set_obj.iter() {
                    let &target_cell = self.cell_index.get(target).ok_or_else(|| {
                        JsonlDiagnostic::new(
                            line_no,
                            op,
                            format!("onPress.set.{target}"),
                            "UNKNOWN_REF",
                            format!("unknown target cell '{target}' in onPress.set"),
                            format_did_you_mean(suggest_closest(
                                target,
                                self.cell_index.keys().map(String::as_str),
                            )),
                        )
                    })?;
                    let expr = json_to_expr(line_no, op, "onPress.set", Some(rhs_val), &ctx)?;
                    assignments.push(AssignOp { target_cell, expr });
                }
            }
            let emit = if let Some(emit_obj) = press.get("emit").and_then(BorrowedVal::as_object) {
                let action_name = emit_obj
                    .get("action")
                    .and_then(BorrowedVal::as_str)
                    .ok_or_else(|| {
                        JsonlDiagnostic::new(
                            line_no,
                            op,
                            "onPress.emit.action",
                            "MISSING_FIELD",
                            "onPress.emit requires string field 'action'",
                            None,
                        )
                    })?
                    .to_owned();
                let mut fields = Vec::new();
                if let Some(payload) = emit_obj.get("payload").and_then(BorrowedVal::as_object) {
                    for (k, fv) in payload.iter() {
                        let expr =
                            json_to_expr(line_no, op, "onPress.emit.payload", Some(fv), &ctx)?;
                        fields.push((k.to_owned(), expr));
                    }
                }
                Some((action_name, fields))
            } else {
                None
            };
            NodeAction::Local { assignments, emit }
        } else {
            NodeAction::None
        };
        Ok(WireNode {
            parent,
            kind,
            template_id: u32::from(kind as u8),
            style_rule,
            attrs,
            action,
        })
    }
}
