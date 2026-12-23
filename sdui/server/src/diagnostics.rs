//! Single-source `X3WD` JSONL canonical tables, structured `JsonlDiagnostic` with 1-edit
//! Damerau-Levenshtein spelling repair, compact `<= 1,500 B` schema card, and headless
//! `< 1 ms` `dry_run_widget()` verifier (`LLP 1219.000` D4, `P13`, `P15`).

use crate::diagram::{
    layout_diagram, DiagramEdge, DiagramKind, DiagramNode, DiagramSpec, MAX_DIAGRAM_EDGES,
    MAX_DIAGRAM_NODES,
};
use crate::expr_parser::{checked_formula, FormulaError, ParseCtx, ParseError};
use crate::jsonl::JsonlCompiler;
use exact_engine_wire::DecodeBudget;
use exact_sdui_wire::{
    decode_x3wd, FormulaExpr, Frame, NodeAttr, NumFmt, ScalarValue, StylePreset, StylePresetTable,
    WidgetCellGraph, WireError, ALIGN_NAMES, CANONICAL_CHART_MARKS as WIRE_CHART_MARKS,
    CANONICAL_NUM_FMT_NAMES, CANONICAL_WIDGET_NODE_KIND_NAMES, EMPHASIS_NAMES, MAX_CALCS,
    MAX_CELLS, MAX_SERIES, MAX_STYLE_PRESETS, MAX_TABLES, SPACING_NAMES, STYLE_FIELD_NAMES,
    SURFACE_NAMES, TONE_NAMES,
};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::borrow::Cow;
use std::fmt;

/// Zero-copy JSON value for JSONL line compilation: borrows unescaped keys and strings directly
/// from the input line slice (`Cow::Borrowed`) and stores object entries in a flat `Vec`.
pub(crate) enum BorrowedVal<'de> {
    Null,
    Bool(bool),
    U64(u64),
    I64(i64),
    F64(f64),
    Str(Cow<'de, str>),
    Arr(Vec<BorrowedVal<'de>>),
    Obj(BorrowedObj<'de>),
}

pub(crate) struct BorrowedObj<'de>(Vec<(Cow<'de, str>, BorrowedVal<'de>)>);

impl<'de> BorrowedObj<'de> {
    pub(crate) fn get(&self, key: &str) -> Option<&BorrowedVal<'de>> {
        self.0
            .iter()
            .find_map(|(k, v)| (k.as_ref() == key).then_some(v))
    }

    pub(crate) fn contains_key(&self, key: &str) -> bool {
        self.0.iter().any(|(k, _)| k.as_ref() == key)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &BorrowedVal<'de>)> {
        self.0.iter().map(|(k, v)| (k.as_ref(), v))
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(k, _)| k.as_ref())
    }
}

impl<'de> BorrowedVal<'de> {
    pub(crate) fn as_object(&self) -> Option<&BorrowedObj<'de>> {
        match self {
            Self::Obj(o) => Some(o),
            _ => None,
        }
    }

    pub(crate) fn is_object(&self) -> bool {
        matches!(self, Self::Obj(_))
    }

    pub(crate) fn as_array(&self) -> Option<&[BorrowedVal<'de>]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_ref()),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn as_u64(&self) -> Option<u64> {
        match self {
            Self::U64(n) => Some(*n),
            Self::I64(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        }
    }

    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::U64(n) => Some(*n as f64),
            Self::I64(n) => Some(*n as f64),
            Self::F64(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&BorrowedVal<'de>> {
        self.as_object()?.get(key)
    }
}

struct BorrowedStrSeed;

impl<'de> DeserializeSeed<'de> for BorrowedStrSeed {
    type Value = Cow<'de, str>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct StrVisitor;
        impl<'de> Visitor<'de> for StrVisitor {
            type Value = Cow<'de, str>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON string")
            }
            fn visit_borrowed_str<E: de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(Cow::Borrowed(v))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_owned()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v))
            }
        }
        deserializer.deserialize_str(StrVisitor)
    }
}

impl<'de> Deserialize<'de> for BorrowedVal<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValVisitor;
        impl<'de> Visitor<'de> for ValVisitor {
            type Value = BorrowedVal<'de>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid JSON value")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(BorrowedVal::Null)
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(BorrowedVal::Bool(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(BorrowedVal::U64(v))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(BorrowedVal::I64(v))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(BorrowedVal::F64(v))
            }
            fn visit_borrowed_str<E: de::Error>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(BorrowedVal::Str(Cow::Borrowed(v)))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(BorrowedVal::Str(Cow::Owned(v.to_owned())))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(BorrowedVal::Str(Cow::Owned(v)))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(16));
                while let Some(el) = seq.next_element()? {
                    out.push(el);
                }
                Ok(BorrowedVal::Arr(out))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out: Vec<(Cow<'de, str>, BorrowedVal<'de>)> =
                    Vec::with_capacity(map.size_hint().unwrap_or(0).min(16));
                while let Some(k) = map.next_key_seed(BorrowedStrSeed)? {
                    out.push((k, map.next_value()?));
                }
                // Style indices and diagnostics follow key order. Stable sorting
                // keeps the last value for each decoded key, including escapes.
                out.sort_by(|a, b| a.0.cmp(&b.0));
                out.dedup_by(|later, earlier| {
                    if later.0 != earlier.0 {
                        return false;
                    }
                    std::mem::swap(&mut later.1, &mut earlier.1);
                    true
                });
                Ok(BorrowedVal::Obj(BorrowedObj(out)))
            }
        }
        deserializer.deserialize_any(ValVisitor)
    }
}

pub const CANONICAL_OPS: &[&str] = &[
    "init", "cell", "table", "row", "calc", "series", "node", "patch", "done",
];

/// Derived directly from `exact_sdui_wire::vocab` (`P15`, `LLP 1222.002` D1).
pub const CANONICAL_NODE_KINDS: &[&str] = CANONICAL_WIDGET_NODE_KIND_NAMES;

/// Derived directly from `exact_sdui_wire::vocab` (all 10 `NumFmt::from_name` variants; `EUR`/`GBP` removed).
pub const CANONICAL_NUM_FMTS: &[&str] = CANONICAL_NUM_FMT_NAMES;

/// Derived directly from `exact_sdui_wire::vocab`.
pub const CANONICAL_CHART_MARKS: &[&str] = WIRE_CHART_MARKS;

pub const CANONICAL_CELL_KINDS: &[&str] = &["number", "bool", "boolean", "string"];

pub const FORBIDDEN_NON_TEXT_SINKS: &[&str] = &[
    "href",
    "src",
    "class",
    "d",
    "points",
    "component",
    "serverAction",
];

pub fn allowed_fields_for_op(op: &str) -> &'static [&'static str] {
    match op {
        "init" => &["op", "id", "title"],
        "cell" => &["op", "id", "kind", "value"],
        "table" => &["op", "id", "cols"],
        "row" => &["op", "table", "vals"],
        "calc" => &["op", "id", "expr"],
        "series" => &["op", "id", "var", "from", "to", "max", "x", "y"],
        "node" => &[
            "op",
            "id",
            "parent",
            "kind",
            "text",
            "label",
            "ref",
            "fmt",
            "placeholder",
            "cell",
            "min",
            "max",
            "step",
            "columns",
            "gap",
            "series",
            "mark",
            "tex",
            "diagramKind",
            "nodes",
            "edges",
            "table",
            "when",
            "onPress",
            "style",
        ],
        "patch" => &["op", "cells", "calcs", "nodes"],
        "done" => &["op"],
        _ => &[],
    }
}

/// Structured machine-readable diagnostic returned by `JsonlCompiler::feed_line_checked`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonlDiagnostic {
    pub line: usize,
    pub op: String,
    pub field: String,
    pub code: String,
    pub message: String,
    pub fix: Option<String>,
}

impl JsonlDiagnostic {
    pub fn new(
        line: usize,
        op: impl Into<String>,
        field: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
        fix: Option<String>,
    ) -> Self {
        Self {
            line,
            op: op.into(),
            field: field.into(),
            code: code.into(),
            message: message.into(),
            fix,
        }
    }
}

impl fmt::Display for JsonlDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {} [{}] ({}.{}): {}",
            self.line, self.code, self.op, self.field, self.message
        )?;
        if let Some(fix) = &self.fix {
            write!(f, " ({fix})")?;
        }
        Ok(())
    }
}

/// Return true if `a` and `b` are within 1 Damerau-Levenshtein edit (substitution,
/// insertion, deletion, or adjacent transposition).
pub fn is_within_one_edit(a: &str, b: &str) -> bool {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let (la, lb) = (ca.len(), cb.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    if la == lb {
        let diffs: Vec<usize> = (0..la).filter(|&i| ca[i] != cb[i]).collect();
        return match diffs.as_slice() {
            [] | [_] => true,
            [i, j] if *j == *i + 1 => ca[*i] == cb[*j] && ca[*j] == cb[*i],
            _ => false,
        };
    }
    let (short, long) = if la < lb { (&ca, &cb) } else { (&cb, &ca) };
    let mut i = 0;
    let mut j = 0;
    let mut skipped = false;
    while i < short.len() && j < long.len() {
        if short[i] == long[j] {
            i += 1;
            j += 1;
        } else if skipped {
            return false;
        } else {
            skipped = true;
            j += 1;
        }
    }
    true
}

/// Find the closest candidate: one edit away, then the same name in another case,
/// then one edit away in another case. The first of equals wins.
pub fn suggest_closest<'a>(
    needle: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let lower = needle.to_ascii_lowercase();
    let distance = |cand: &str| match () {
        _ if cand == needle => Some(0),
        _ if is_within_one_edit(needle, cand) => Some(1),
        _ if cand.eq_ignore_ascii_case(needle) => Some(2),
        _ if is_within_one_edit(&lower, &cand.to_ascii_lowercase()) => Some(3),
        _ => None,
    };
    let near = candidates
        .into_iter()
        .filter_map(|c| Some((distance(c)?, c)));
    near.min_by_key(|(d, _)| *d).map(|(_, c)| c.to_owned())
}

pub fn format_did_you_mean(suggestion: Option<String>) -> Option<String> {
    suggestion.map(|s| format!("did you mean '{s}'?"))
}

/// Suggest the closest canonical field for an unknown key, combining common agent-authoring
/// aliases (e.g. `onClick` -> `onPress`) with 1-edit Damerau-Levenshtein matching.
pub fn suggest_field(op: &str, unknown_key: &str) -> Option<String> {
    let allowed = allowed_fields_for_op(op);
    if op == "node" {
        let alias = match unknown_key {
            "onClick" | "onclick" | "click" | "onTap" => Some("onPress"),
            "type" | "tag" => Some("kind"),
            "format" => Some("fmt"),
            "visible" | "if" | "show" => Some("when"),
            "title" => Some("label"),
            "value" => Some("text"),
            _ => None,
        };
        if let Some(a) = alias {
            if allowed.contains(&a) {
                return Some(a.to_owned());
            }
        }
    }
    suggest_closest(unknown_key, allowed.iter().copied())
}

/// Single-source `<= 1,500 B` UTF-8 LLM prompt card generated directly from canonical tables (`P15`).
pub fn widget_schema_card() -> String {
    format!(
        concat!(
            "X3WD JSONL (1 obj/line; end {{\"op\":\"done\"}}):\n",
            "ops: {ops}\n",
            "init: {{op,id,title}} | cell: {{op,id,kind:number|bool|string,value}}\n",
            "table: {{op,id,cols:[str]}} | row: {{op,table,vals:[scalar]}}\n",
            "calc: {{op,id,expr}} (+,-,*,/,==,!=,<,<=,>,>=,&&,||,?:,pow,min,max,abs,round,sqrt,<tbl>[i].<col>,count(<tbl>,col,op,val))\n",
            "series: {{op,id,var,from,to,max,x,y}}\n",
            "node: {{op,id,parent:\"root\"|nodeId,kind,text?,label?,ref?,fmt?,placeholder?,cell?,min?,max?,step?,columns?,gap?,series?,mark?,tex?,diagramKind?:flowchart|sequence|state,nodes?:[id|{{id,label?}}],edges?:[[from,to]|{{from,to,label?}}],table?,when?,onPress?:{{set?:{{<cell>:expr}},emit?:{{action,payload?}}}},style?:{{surface?,tone?,emphasis?,padding?,gap?,align?}}}}\n",
            "patch: {{op,cells?,calcs?,nodes?}} (post-done)\n",
            "kinds: {kinds} (chart uses series+mark)\n",
            "fmts: {fmts}\n",
            "marks: {marks}\n",
            "style.surface: {surface}\n",
            "style.tone: {tone}\n",
            "style.emphasis: {emphasis}\n",
            "style.padding|gap: {spacing}\n",
            "style.align: {align}\n",
            "limits: cells<={max_cells} calcs<={max_calcs} tables<={max_tables} series<={max_series} styles<={max_styles}; forbid href/src/class/d/points/component/serverAction/string style."
        ),
        ops = CANONICAL_OPS.join("|"),
        kinds = CANONICAL_NODE_KINDS.join("|"),
        fmts = CANONICAL_NUM_FMTS.join("|"),
        marks = CANONICAL_CHART_MARKS.join("|"),
        surface = SURFACE_NAMES.join("|"),
        tone = TONE_NAMES.join("|"),
        emphasis = EMPHASIS_NAMES.join("|"),
        spacing = SPACING_NAMES.join("|"),
        align = ALIGN_NAMES.join("|"),
        max_cells = MAX_CELLS,
        max_calcs = MAX_CALCS,
        max_tables = MAX_TABLES,
        max_series = MAX_SERIES,
        max_styles = MAX_STYLE_PRESETS,
    )
}

/// Headless verification report returned by `dry_run_widget()` in `< 1 ms`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DryRunReport {
    pub ok: bool,
    pub skeleton_id: Option<u64>,
    pub wire_bytes: usize,
    pub degraded_calcs: usize,
    pub node_count: usize,
    pub cell_count: usize,
    pub preview_texts: Vec<String>,
    pub diagnostics: Vec<JsonlDiagnostic>,
}

/// Compile, binary-decode (`decode_x3wd`), graph-validate, and evaluate visible preview texts
/// for an `X3WD` JSONL widget offline in `< 1 ms` (`LLP 1219.000` D4).
pub fn dry_run_widget(jsonl: &str) -> DryRunReport {
    let mut compiler = JsonlCompiler::new();
    let mut frames = Vec::new();
    let mut diagnostics = Vec::new();
    for line in jsonl.lines() {
        if let Err(d) = compiler.feed_line_checked_into(line, &mut frames) {
            diagnostics.push(d);
        }
    }
    if !diagnostics.is_empty() {
        return DryRunReport {
            ok: false,
            skeleton_id: None,
            wire_bytes: 0,
            degraded_calcs: compiler.degraded_calcs(),
            node_count: 0,
            cell_count: 0,
            preview_texts: Vec::new(),
            diagnostics,
        };
    }

    // Find the final sealed Skeleton frame emitted by `done` or `patch`.
    let mut sealed: Option<(Vec<u8>, Frame)> = None;
    for sf in frames {
        let mut budget = DecodeBudget::sandboxed_widget().track();
        match decode_x3wd(&sf.bytes, &mut budget) {
            Ok(frame @ Frame::Skeleton { .. }) => {
                sealed = Some((sf.bytes, frame));
            }
            Ok(_) => {}
            Err(e) => {
                diagnostics.push(JsonlDiagnostic::new(
                    compiler.line_no(),
                    "done",
                    "",
                    "WIRE_DECODE",
                    format!("sealed X3WD frame failed decode_x3wd: {e:?}"),
                    None,
                ));
                return DryRunReport {
                    ok: false,
                    skeleton_id: None,
                    wire_bytes: sf.bytes.len(),
                    degraded_calcs: compiler.degraded_calcs(),
                    node_count: 0,
                    cell_count: 0,
                    preview_texts: Vec::new(),
                    diagnostics,
                };
            }
        }
    }

    let Some((
        wire,
        Frame::Skeleton {
            skeleton_id,
            cells,
            tables,
            calcs,
            series,
            nodes,
            style_ir,
            ..
        },
    )) = sealed
    else {
        diagnostics.push(JsonlDiagnostic::new(
            compiler.line_no(),
            "done",
            "op",
            "MISSING_DONE",
            "document ended without sealing {\"op\":\"done\"}",
            Some("append {\"op\":\"done\"} as the final line".into()),
        ));
        return DryRunReport {
            ok: false,
            skeleton_id: None,
            wire_bytes: 0,
            degraded_calcs: compiler.degraded_calcs(),
            node_count: 0,
            cell_count: 0,
            preview_texts: Vec::new(),
            diagnostics,
        };
    };

    if let Err(e) = StylePresetTable::decode(&style_ir) {
        diagnostics.push(JsonlDiagnostic::new(
            compiler.line_no(),
            "done",
            "style",
            "UNKNOWN_STYLE",
            format!("SPT1 preset table invalid: {e:?}"),
            None,
        ));
        return DryRunReport {
            ok: false,
            skeleton_id: Some(skeleton_id),
            wire_bytes: wire.len(),
            degraded_calcs: compiler.degraded_calcs(),
            node_count: nodes.len(),
            cell_count: cells.len(),
            preview_texts: Vec::new(),
            diagnostics,
        };
    }

    let cell_count = cells.len();
    let node_count = nodes.len();
    let graph = match WidgetCellGraph::build(cells, tables, calcs, series) {
        Ok(g) => g,
        Err(e) => {
            diagnostics.push(JsonlDiagnostic::new(
                compiler.line_no(),
                "done",
                "",
                "GRAPH_INVALID",
                format!("WidgetCellGraph validation failed: {e:?}"),
                None,
            ));
            return DryRunReport {
                ok: false,
                skeleton_id: Some(skeleton_id),
                wire_bytes: wire.len(),
                degraded_calcs: compiler.degraded_calcs(),
                node_count,
                cell_count,
                preview_texts: Vec::new(),
                diagnostics,
            };
        }
    };

    let mut preview_texts = Vec::new();
    let mut visible_flags = Vec::with_capacity(nodes.len());
    for (idx, node) in nodes.iter().enumerate() {
        let parent_visible = if node.parent == u16::MAX {
            true
        } else {
            visible_flags
                .get(usize::from(node.parent))
                .copied()
                .unwrap_or(false)
        };
        let mut own_visible = true;
        if parent_visible {
            for attr in &node.attrs {
                if let NodeAttr::Visibility(expr) = attr {
                    match graph.eval(expr) {
                        Ok(v) => own_visible = v.as_bool(),
                        Err(e) => {
                            diagnostics.push(JsonlDiagnostic::new(
                                compiler.line_no(),
                                "done",
                                "when",
                                "EVAL_ERROR",
                                format!("node #{idx} visibility expression failed: {e:?}"),
                                None,
                            ));
                            return DryRunReport {
                                ok: false,
                                skeleton_id: Some(skeleton_id),
                                wire_bytes: wire.len(),
                                degraded_calcs: compiler.degraded_calcs(),
                                node_count,
                                cell_count,
                                preview_texts,
                                diagnostics,
                            };
                        }
                    }
                }
            }
        }
        let visible = parent_visible && own_visible;
        visible_flags.push(visible);
        if !visible {
            continue;
        }
        for attr in &node.attrs {
            if let NodeAttr::TextSink { sink, expr } = attr {
                if *sink <= 2 {
                    match graph.eval(expr) {
                        Ok(v) => {
                            let s = v.to_display();
                            if !s.is_empty() {
                                preview_texts.push(s);
                            }
                        }
                        Err(e) => {
                            diagnostics.push(JsonlDiagnostic::new(
                                compiler.line_no(),
                                "done",
                                "text",
                                "EVAL_ERROR",
                                format!("node #{idx} text expression failed: {e:?}"),
                                None,
                            ));
                            return DryRunReport {
                                ok: false,
                                skeleton_id: Some(skeleton_id),
                                wire_bytes: wire.len(),
                                degraded_calcs: compiler.degraded_calcs(),
                                node_count,
                                cell_count,
                                preview_texts,
                                diagnostics,
                            };
                        }
                    }
                }
            }
        }
    }

    DryRunReport {
        ok: true,
        skeleton_id: Some(skeleton_id),
        wire_bytes: wire.len(),
        degraded_calcs: compiler.degraded_calcs(),
        node_count,
        cell_count,
        preview_texts,
        diagnostics,
    }
}

pub(crate) fn check_forbidden_sinks(
    line_no: usize,
    op: &str,
    obj: &BorrowedObj<'_>,
) -> Result<(), JsonlDiagnostic> {
    for &bad in FORBIDDEN_NON_TEXT_SINKS {
        if obj.contains_key(bad) {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                bad,
                "NON_TEXT_SINK",
                format!("forbidden non-text string sink '{bad}' in Sandboxed X3WD"),
                Some("remove forbidden sink; use semantic Forma style presets instead".into()),
            ));
        }
    }
    if let Some(style_val) = obj.get("style") {
        if !style_val.is_object() {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                "style",
                "NON_TEXT_SINK",
                "raw CSS string 'style' is forbidden in Sandboxed X3WD",
                Some(
                    "use a semantic style object, e.g. \"style\":{\"surface\":\"card\",\"padding\":\"md\"}"
                        .into(),
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_allowed_fields(
    line_no: usize,
    op: &str,
    obj: &BorrowedObj<'_>,
) -> Result<(), JsonlDiagnostic> {
    let allowed = allowed_fields_for_op(op);
    for key in obj.keys() {
        if !allowed.contains(&key) {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                key,
                "UNKNOWN_FIELD",
                format!("unrecognized field '{key}' on '{op}' op"),
                format_did_you_mean(suggest_field(op, key)),
            ));
        }
    }
    Ok(())
}

pub(crate) fn parse_and_intern_style(
    line_no: usize,
    op: &str,
    style_val: &BorrowedVal<'_>,
    table: &mut StylePresetTable,
) -> Result<u16, JsonlDiagnostic> {
    let Some(map) = style_val.as_object() else {
        return Err(JsonlDiagnostic::new(
            line_no,
            op,
            "style",
            "NON_TEXT_SINK",
            "raw CSS string 'style' is forbidden; expected closed Forma preset object",
            Some("use {\"surface\":\"card\",\"tone\":\"accent\",...}".into()),
        ));
    };
    let mut preset = StylePreset::default();
    for (k, v) in map.iter() {
        if !STYLE_FIELD_NAMES.contains(&k) {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                format!("style.{k}"),
                "UNKNOWN_STYLE",
                format!("unknown style key '{k}'"),
                format_did_you_mean(suggest_closest(k, STYLE_FIELD_NAMES.iter().copied())),
            ));
        }
        let Some(s) = v.as_str() else {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                format!("style.{k}"),
                "UNKNOWN_STYLE",
                format!("style.{k} must be a closed Forma token string"),
                None,
            ));
        };
        match k {
            "surface" => {
                preset.surface = StylePreset::surface_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.surface",
                        "UNKNOWN_STYLE",
                        format!("unknown style.surface '{s}'"),
                        format_did_you_mean(suggest_closest(s, SURFACE_NAMES.iter().copied())),
                    )
                })?;
            }
            "tone" => {
                preset.tone = StylePreset::tone_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.tone",
                        "UNKNOWN_STYLE",
                        format!("unknown style.tone '{s}'"),
                        format_did_you_mean(suggest_closest(s, TONE_NAMES.iter().copied())),
                    )
                })?;
            }
            "emphasis" => {
                preset.emphasis = StylePreset::emphasis_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.emphasis",
                        "UNKNOWN_STYLE",
                        format!("unknown style.emphasis '{s}'"),
                        format_did_you_mean(suggest_closest(s, EMPHASIS_NAMES.iter().copied())),
                    )
                })?;
            }
            "padding" => {
                preset.padding = StylePreset::spacing_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.padding",
                        "UNKNOWN_STYLE",
                        format!("unknown style.padding '{s}'"),
                        format_did_you_mean(suggest_closest(s, SPACING_NAMES.iter().copied())),
                    )
                })?;
            }
            "gap" => {
                preset.gap = StylePreset::spacing_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.gap",
                        "UNKNOWN_STYLE",
                        format!("unknown style.gap '{s}'"),
                        format_did_you_mean(suggest_closest(s, SPACING_NAMES.iter().copied())),
                    )
                })?;
            }
            "align" => {
                preset.align = StylePreset::align_from_name(s).ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "style.align",
                        "UNKNOWN_STYLE",
                        format!("unknown style.align '{s}'"),
                        format_did_you_mean(suggest_closest(s, ALIGN_NAMES.iter().copied())),
                    )
                })?;
            }
            _ => unreachable!(),
        }
    }
    table.intern(preset).map_err(|_| {
        JsonlDiagnostic::new(
            line_no,
            op,
            "style",
            "BUDGET_EXCEEDED",
            "exceeded 64 distinct SPT1 style presets",
            Some("reuse existing style presets across nodes".into()),
        )
    })
}

pub(crate) fn parse_num_fmt(
    line_no: usize,
    op: &str,
    name: &str,
) -> Result<NumFmt, JsonlDiagnostic> {
    NumFmt::from_name(name).ok_or_else(|| {
        JsonlDiagnostic::new(
            line_no,
            op,
            "fmt",
            "UNKNOWN_FMT",
            format!("unknown numeric format '{name}'"),
            format_did_you_mean(suggest_closest(name, CANONICAL_NUM_FMTS.iter().copied())),
        )
    })
}

pub(crate) fn require_str<'a>(
    line_no: usize,
    op: &str,
    obj: &'a BorrowedObj<'_>,
    field: &str,
) -> Result<&'a str, JsonlDiagnostic> {
    obj.get(field).and_then(BorrowedVal::as_str).ok_or_else(|| {
        JsonlDiagnostic::new(
            line_no,
            op,
            field,
            "MISSING_FIELD",
            format!("'{op}' requires string field '{field}'"),
            None,
        )
    })
}

pub(crate) fn replace_or_push_text_sink(
    attrs: &mut Vec<NodeAttr>,
    target_sink: u8,
    expr: FormulaExpr,
) {
    for attr in attrs.iter_mut() {
        if let NodeAttr::TextSink { sink, expr: e } = attr {
            if *sink == target_sink {
                *e = expr;
                return;
            }
        }
    }
    attrs.push(NodeAttr::TextSink {
        sink: target_sink,
        expr,
    });
}

pub(crate) fn diag_to_wire_error(diag: JsonlDiagnostic) -> WireError {
    match diag.code.as_str() {
        "NON_TEXT_SINK" => WireError::NonTextStringSink,
        "UNKNOWN_KIND" => WireError::UnsupportedNodeKind,
        "CYCLIC_PARENT" => WireError::CyclicParent,
        "CYCLE_DETECTED" => WireError::CyclicFormula,
        "BUDGET_EXCEEDED" => WireError::BudgetExceeded,
        _ => WireError::InvalidTag,
    }
}

pub(crate) fn json_to_scalar(v: &BorrowedVal<'_>) -> ScalarValue {
    if let Some(n) = v.as_f64() {
        ScalarValue::Number(n)
    } else if let Some(b) = v.as_bool() {
        ScalarValue::Bool(b)
    } else if let Some(s) = v.as_str() {
        ScalarValue::Str(s.to_owned())
    } else {
        ScalarValue::Str(String::new())
    }
}

pub(crate) fn json_to_expr(
    line_no: usize,
    op: &str,
    field: &str,
    v: Option<&BorrowedVal<'_>>,
    ctx: &ParseCtx<'_>,
) -> Result<FormulaExpr, JsonlDiagnostic> {
    let Some(v) = v else {
        return Err(JsonlDiagnostic::new(
            line_no,
            op,
            field,
            "MISSING_FIELD",
            format!("missing required expression field '{field}'"),
            None,
        ));
    };
    if let Some(n) = v.as_f64() {
        Ok(FormulaExpr::Lit(ScalarValue::Number(n)))
    } else if let Some(b) = v.as_bool() {
        Ok(FormulaExpr::Lit(ScalarValue::Bool(b)))
    } else if let Some(s) = v.as_str() {
        checked_formula(s, ctx).map_err(|e| e.diagnostic(line_no, op, field, ctx))
    } else {
        Err(JsonlDiagnostic::new(
            line_no,
            op,
            field,
            "KIND_MISMATCH",
            format!("field '{field}' must be a number, bool, or formula string"),
            None,
        ))
    }
}

impl FormulaError {
    pub(crate) fn diagnostic(
        self,
        line: usize,
        op: &str,
        field: impl Into<String>,
        ctx: &ParseCtx<'_>,
    ) -> JsonlDiagnostic {
        let (code, fix) = match &self {
            Self::Syntax(e) => ("UNKNOWN_REF", suggest_formula_fix(&e.0, ctx)),
            Self::Depth => (
                "BUDGET_EXCEEDED",
                Some("split the formula into earlier calcs".into()),
            ),
            Self::Nesting => (
                "BUDGET_EXCEEDED",
                Some("reduce nested calls or parentheses".into()),
            ),
        };
        JsonlDiagnostic::new(line, op, field, code, ParseError::from(self).0, fix)
    }
}

fn suggest_formula_fix(err_msg: &str, ctx: &ParseCtx<'_>) -> Option<String> {
    let ident = err_msg
        .strip_prefix("unknown identifier `")
        .and_then(|rest| rest.strip_suffix('`'))?;
    for tbl in ctx.tables {
        if tbl.cols.iter().any(|c| c == ident) {
            let idx = ctx.loop_var.unwrap_or("0");
            return Some(format!("did you mean '{}[{}].{}'?", tbl.name, idx, ident));
        }
    }
    let all = ctx.cells.keys().chain(ctx.calcs.keys()).map(String::as_str);
    format_did_you_mean(suggest_closest(ident, all))
}

pub(crate) fn parse_diagram_attrs(
    line_no: usize,
    op: &str,
    obj: &BorrowedObj<'_>,
    attrs: &mut Vec<NodeAttr>,
) -> Result<(), JsonlDiagnostic> {
    let Some(dk) = obj.get("diagramKind").and_then(BorrowedVal::as_str) else {
        return Ok(());
    };
    let dkind = DiagramKind::from_name(dk).ok_or_else(|| {
        JsonlDiagnostic::new(
            line_no,
            op,
            "diagramKind",
            "UNKNOWN_KIND",
            format!("unknown diagramKind '{dk}'"),
            Some("use flowchart, sequence, or state".into()),
        )
    })?;
    let dnodes = obj
        .get("nodes")
        .and_then(BorrowedVal::as_array)
        .ok_or_else(|| {
            JsonlDiagnostic::new(
                line_no,
                op,
                "nodes",
                "MISSING_FIELD",
                "diagram requires 'nodes' array",
                None,
            )
        })?
        .iter()
        .map(|item| {
            if let Some(s) = item.as_str() {
                return Ok(DiagramNode {
                    id: s.to_owned(),
                    label: s.to_owned(),
                });
            }
            let id = item
                .get("id")
                .and_then(BorrowedVal::as_str)
                .ok_or_else(|| {
                    JsonlDiagnostic::new(
                        line_no,
                        op,
                        "nodes.id",
                        "MISSING_FIELD",
                        "diagram node must be string id or {\"id\",\"label\"?}",
                        None,
                    )
                })?
                .to_owned();
            let label = item
                .get("label")
                .and_then(BorrowedVal::as_str)
                .unwrap_or(&id)
                .to_owned();
            Ok(DiagramNode { id, label })
        })
        .collect::<Result<Vec<_>, JsonlDiagnostic>>()?;
    let dedges = obj
        .get("edges")
        .and_then(BorrowedVal::as_array)
        .map(|arr| {
            arr.iter()
                .map(|item| {
                    if let Some(pair) = item.as_array() {
                        let from = pair
                            .first()
                            .and_then(BorrowedVal::as_str)
                            .ok_or_else(|| {
                                JsonlDiagnostic::new(
                                    line_no,
                                    op,
                                    "edges.from",
                                    "MISSING_FIELD",
                                    "diagram edge tuple requires [from, to, label?]",
                                    None,
                                )
                            })?
                            .to_owned();
                        let to = pair
                            .get(1)
                            .and_then(BorrowedVal::as_str)
                            .ok_or_else(|| {
                                JsonlDiagnostic::new(
                                    line_no,
                                    op,
                                    "edges.to",
                                    "MISSING_FIELD",
                                    "diagram edge tuple requires [from, to, label?]",
                                    None,
                                )
                            })?
                            .to_owned();
                        let label = pair
                            .get(2)
                            .and_then(BorrowedVal::as_str)
                            .map(ToOwned::to_owned);
                        return Ok(DiagramEdge { from, to, label });
                    }
                    let from = item
                        .get("from")
                        .and_then(BorrowedVal::as_str)
                        .ok_or_else(|| {
                            JsonlDiagnostic::new(
                                line_no,
                                op,
                                "edges.from",
                                "MISSING_FIELD",
                                "diagram edge missing 'from'",
                                None,
                            )
                        })?
                        .to_owned();
                    let to = item
                        .get("to")
                        .and_then(BorrowedVal::as_str)
                        .ok_or_else(|| {
                            JsonlDiagnostic::new(
                                line_no,
                                op,
                                "edges.to",
                                "MISSING_FIELD",
                                "diagram edge missing 'to'",
                                None,
                            )
                        })?
                        .to_owned();
                    let label = item
                        .get("label")
                        .and_then(BorrowedVal::as_str)
                        .map(ToOwned::to_owned);
                    Ok(DiagramEdge { from, to, label })
                })
                .collect::<Result<Vec<_>, JsonlDiagnostic>>()
        })
        .transpose()?
        .unwrap_or_default();
    // Within the layout's bounds, a missing node list or an edge naming no
    // node is reported on its field, with the closest node id as the fix.
    if dnodes.len() <= MAX_DIAGRAM_NODES && dedges.len() <= MAX_DIAGRAM_EDGES {
        if dnodes.is_empty() {
            return Err(JsonlDiagnostic::new(
                line_no,
                op,
                "nodes",
                "MISSING_FIELD",
                "diagram requires at least one node",
                None,
            ));
        }
        let ids = || dnodes.iter().map(|n| n.id.as_str());
        for e in &dedges {
            for (field, id) in [("edges.from", &e.from), ("edges.to", &e.to)] {
                if !ids().any(|n| n == id) {
                    // The layout refuses an empty id, so it is no fix.
                    let near = suggest_closest(id, ids().filter(|n| !n.is_empty()));
                    return Err(JsonlDiagnostic::new(
                        line_no,
                        op,
                        field,
                        "UNKNOWN_REF",
                        format!("diagram edge {field} '{id}' names no node"),
                        format_did_you_mean(near),
                    ));
                }
            }
        }
    }
    let lowered = layout_diagram(&DiagramSpec {
        kind: dkind,
        nodes: dnodes,
        edges: dedges,
    })
    .map_err(|_| {
        JsonlDiagnostic::new(
            line_no,
            op,
            "diagramKind",
            "BUDGET_EXCEEDED",
            "diagram exceeded node/edge layout bounds",
            None,
        )
    })?;
    let label_bytes = lowered.encode_labels_wire().map_err(|_| {
        JsonlDiagnostic::new(
            line_no,
            op,
            "diagramKind",
            "BUDGET_EXCEEDED",
            "diagram labels exceeded wire bounds",
            None,
        )
    })?;
    attrs.push(NodeAttr::VectorScene(lowered.wire));
    attrs.push(NodeAttr::DiagramSpec(label_bytes));
    Ok(())
}
