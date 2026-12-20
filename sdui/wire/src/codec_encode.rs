//! Checked, fallible frame encoder enforcing wire ceilings (`P13`, `LLP 1222.002` D2).

use crate::cells::{
    FormulaExpr, InterpPart, ScalarValue, MAX_ASSIGNMENTS_PER_EVENT, MAX_CALCS, MAX_CELLS,
    MAX_EXPR_DEPTH, MAX_SERIES, MAX_STRING_BYTES, MAX_TABLES, MAX_TABLE_ROWS_TOTAL,
};
use crate::codec::{
    estimated_frame_bytes, put_u16, Frame, NodeAction, NodeAttr, Profile, WireError, WireNode,
    MAX_EVENT_PAYLOAD_BYTES, MAX_SLOT_DELTA_PATCHES, SANDBOXED_MAX_STYLE_BYTES, WIRE_VERSION,
};
use crate::format::canonical_f64;
use alloc::vec::Vec;

/// Checked, fallible frame encoder enforcing all wire ceilings (`P13`, `LLP 1222.002` D2).
/// Replaces truncating `as` casts at every production server call site.
pub fn try_encode_frame(profile: Profile, frame: &Frame) -> Result<Vec<u8>, WireError> {
    encode_checked(profile, frame).map(|(bytes, _)| bytes)
}

/// Seal an X3WD skeleton by hashing its encoding with the ID set to zero.
pub fn try_seal_widget_skeleton(frame: &Frame) -> Result<(Vec<u8>, u64), WireError> {
    if !matches!(frame, Frame::Skeleton { skeleton_id: 0, .. }) {
        return Err(WireError::InvalidTag);
    }
    let (mut bytes, position) = encode_checked(Profile::Sandboxed, frame)?;
    let start = position.ok_or(WireError::InvalidTag)?;
    let id = crate::codec::compute_skeleton_id(&bytes);
    let encoded = id.to_le_bytes();
    bytes[start..start + encoded.len()].copy_from_slice(&encoded);
    Ok((bytes, id))
}

fn encode_checked(profile: Profile, frame: &Frame) -> Result<(Vec<u8>, Option<usize>), WireError> {
    let mut out = Vec::with_capacity(estimated_frame_bytes(profile, frame));
    let mut skeleton_id_position = None;
    out.extend_from_slice(&profile.magic());
    out.push(WIRE_VERSION);
    match frame {
        Frame::Init {
            id,
            title,
            envelope_digest,
        } => {
            out.push(1);
            try_put_str(&mut out, id, 64)?;
            try_put_str(&mut out, title, 256)?;
            out.extend_from_slice(&envelope_digest.to_le_bytes());
        }
        Frame::Skeleton {
            skeleton_id,
            version,
            cells,
            tables,
            calcs,
            series,
            nodes,
            style_ir,
        } => {
            if cells.len() > MAX_CELLS
                || tables.len() > MAX_TABLES
                || calcs.len() > MAX_CALCS
                || series.len() > MAX_SERIES
            {
                return Err(WireError::BudgetExceeded);
            }
            let max_nodes = if profile == Profile::Sandboxed {
                512
            } else {
                4_096
            };
            if nodes.len() > max_nodes {
                return Err(WireError::BudgetExceeded);
            }
            let max_style = if profile == Profile::Sandboxed {
                SANDBOXED_MAX_STYLE_BYTES
            } else {
                65_536
            };
            if style_ir.len() > max_style {
                return Err(WireError::BudgetExceeded);
            }
            out.push(2);
            skeleton_id_position = Some(out.len());
            out.extend_from_slice(&skeleton_id.to_le_bytes());
            out.extend_from_slice(&version.to_le_bytes());
            try_put_u16(&mut out, cells.len())?;
            for c in cells {
                try_put_str(&mut out, &c.name, 64)?;
                try_put_scalar(&mut out, &c.init)?;
            }
            try_put_u16(&mut out, tables.len())?;
            let mut total_rows = 0usize;
            for t in tables {
                if t.cols.len() > crate::codec::MAX_TABLE_COLUMNS {
                    return Err(WireError::BudgetExceeded);
                }
                total_rows = total_rows.saturating_add(t.rows.len());
                if total_rows > MAX_TABLE_ROWS_TOTAL {
                    return Err(WireError::BudgetExceeded);
                }
                try_put_str(&mut out, &t.name, 64)?;
                try_put_u16(&mut out, t.cols.len())?;
                for col in &t.cols {
                    try_put_str(&mut out, col, 64)?;
                }
                try_put_u16(&mut out, t.rows.len())?;
                for row in &t.rows {
                    if row.len() != t.cols.len() {
                        return Err(WireError::InvalidTag);
                    }
                    for val in row {
                        try_put_scalar(&mut out, val)?;
                    }
                }
            }
            try_put_u16(&mut out, calcs.len())?;
            for c in calcs {
                try_put_str(&mut out, &c.name, 64)?;
                try_put_expr(&mut out, &c.expr, 0)?;
            }
            try_put_u16(&mut out, series.len())?;
            for s in series {
                try_put_str(&mut out, &s.name, 64)?;
                try_put_expr(&mut out, &s.from, 0)?;
                try_put_expr(&mut out, &s.to, 0)?;
                put_u16(&mut out, s.max_points);
                try_put_expr(&mut out, &s.x_expr, 0)?;
                try_put_expr(&mut out, &s.y_expr, 0)?;
            }
            try_put_u16(&mut out, nodes.len())?;
            for n in nodes {
                try_put_node(&mut out, profile, n)?;
            }
            try_put_bytes(&mut out, style_ir, max_style)?;
        }
        Frame::SlotDelta {
            skeleton_id,
            seq,
            patches,
        } => {
            if patches.len() > MAX_SLOT_DELTA_PATCHES {
                return Err(WireError::BudgetExceeded);
            }
            out.push(3);
            out.extend_from_slice(&skeleton_id.to_le_bytes());
            out.extend_from_slice(&seq.to_le_bytes());
            try_put_u16(&mut out, patches.len())?;
            for (slot, val) in patches {
                put_u16(&mut out, *slot);
                try_put_scalar(&mut out, val)?;
            }
        }
        Frame::AppendNode(node) => {
            out.push(4);
            try_put_node(&mut out, profile, node)?;
        }
        Frame::AppendRow { table_idx, values } => {
            if values.len() > 16 {
                return Err(WireError::BudgetExceeded);
            }
            out.push(5);
            put_u16(&mut out, *table_idx);
            try_put_u16(&mut out, values.len())?;
            for v in values {
                try_put_scalar(&mut out, v)?;
            }
        }
        Frame::WidgetEvent {
            action,
            payload_json,
        } => {
            out.push(6);
            try_put_str(&mut out, action, 64)?;
            try_put_str(&mut out, payload_json, MAX_EVENT_PAYLOAD_BYTES)?;
        }
        Frame::Done { skeleton_id } => {
            out.push(7);
            out.extend_from_slice(&skeleton_id.to_le_bytes());
        }
    }
    if out.len() > profile.max_frame_bytes() {
        return Err(WireError::BudgetExceeded);
    }
    Ok((out, skeleton_id_position))
}

fn try_put_u16(out: &mut Vec<u8>, v: usize) -> Result<(), WireError> {
    let n = u16::try_from(v).map_err(|_| WireError::BudgetExceeded)?;
    put_u16(out, n);
    Ok(())
}

fn try_put_bytes(out: &mut Vec<u8>, data: &[u8], max_len: usize) -> Result<(), WireError> {
    if data.len() > max_len {
        return Err(WireError::BudgetExceeded);
    }
    let n = u32::try_from(data.len()).map_err(|_| WireError::BudgetExceeded)?;
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(data);
    Ok(())
}

fn try_put_str(out: &mut Vec<u8>, s: &str, max_len: usize) -> Result<(), WireError> {
    if s.len() > max_len {
        return Err(WireError::BudgetExceeded);
    }
    try_put_u16(out, s.len())?;
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn try_put_scalar(out: &mut Vec<u8>, v: &ScalarValue) -> Result<(), WireError> {
    match v {
        ScalarValue::Number(n) => {
            out.push(0);
            out.extend_from_slice(&canonical_f64(*n).to_le_bytes());
            Ok(())
        }
        ScalarValue::Bool(b) => {
            out.push(1);
            out.push(u8::from(*b));
            Ok(())
        }
        ScalarValue::Str(s) => {
            out.push(2);
            try_put_str(out, s, MAX_STRING_BYTES)
        }
    }
}

fn try_put_expr(out: &mut Vec<u8>, expr: &FormulaExpr, depth: usize) -> Result<(), WireError> {
    if depth > MAX_EXPR_DEPTH {
        return Err(WireError::DepthExceeded);
    }
    match expr {
        FormulaExpr::Lit(v) => {
            out.push(0);
            try_put_scalar(out, v)
        }
        FormulaExpr::Cell(i) => {
            out.push(1);
            put_u16(out, *i);
            Ok(())
        }
        FormulaExpr::Calc(i) => {
            out.push(2);
            put_u16(out, *i);
            Ok(())
        }
        FormulaExpr::LoopVar => {
            out.push(3);
            Ok(())
        }
        FormulaExpr::Unary(op, a) => {
            out.push(4);
            out.push(*op as u8);
            try_put_expr(out, a, depth + 1)
        }
        FormulaExpr::Binary(op, a, b) => {
            out.push(5);
            out.push(*op as u8);
            try_put_expr(out, a, depth + 1)?;
            try_put_expr(out, b, depth + 1)
        }
        FormulaExpr::Ternary(c, t, f) => {
            out.push(6);
            try_put_expr(out, c, depth + 1)?;
            try_put_expr(out, t, depth + 1)?;
            try_put_expr(out, f, depth + 1)
        }
        FormulaExpr::Math(f, args) => {
            if args.len() > 3 {
                return Err(WireError::InvalidTag);
            }
            out.push(7);
            out.push(*f as u8);
            out.push(args.len() as u8);
            for a in args {
                try_put_expr(out, a, depth + 1)?;
            }
            Ok(())
        }
        FormulaExpr::Format(e, fmt) => {
            out.push(8);
            out.push(*fmt as u8);
            try_put_expr(out, e, depth + 1)
        }
        FormulaExpr::Interp(parts) => {
            if parts.len() > 32 {
                return Err(WireError::BudgetExceeded);
            }
            out.push(9);
            out.push(parts.len() as u8);
            for p in parts {
                match p {
                    InterpPart::Literal(s) => {
                        out.push(0);
                        try_put_str(out, s, 256)?;
                    }
                    InterpPart::Expr(e) => {
                        out.push(1);
                        try_put_expr(out, e, depth + 1)?;
                    }
                }
            }
            Ok(())
        }
        FormulaExpr::TableLookup {
            table,
            row_idx,
            col,
        } => {
            out.push(10);
            put_u16(out, *table);
            put_u16(out, *col);
            try_put_expr(out, row_idx, depth + 1)
        }
        FormulaExpr::TableCount {
            table,
            col,
            op,
            rhs,
        } => {
            out.push(11);
            put_u16(out, *table);
            put_u16(out, *col);
            out.push(*op as u8);
            try_put_expr(out, rhs, depth + 1)
        }
    }
}

fn try_put_node(out: &mut Vec<u8>, profile: Profile, node: &WireNode) -> Result<(), WireError> {
    if profile == Profile::Sandboxed && node.kind.is_first_party_only() {
        return Err(WireError::ProfileMismatch);
    }
    if node.kind.is_reserved_unrendered() {
        return Err(WireError::UnsupportedNodeKind);
    }
    if node.attrs.len() > 16 {
        return Err(WireError::BudgetExceeded);
    }
    put_u16(out, node.parent);
    out.push(node.kind as u8);
    out.extend_from_slice(&node.template_id.to_le_bytes());
    put_u16(out, node.style_rule);
    out.push(node.attrs.len() as u8);
    for attr in &node.attrs {
        match attr {
            NodeAttr::TextSink { sink, expr } => {
                if *sink > 5 {
                    return Err(WireError::NonTextStringSink);
                }
                out.push(0);
                out.push(*sink);
                try_put_expr(out, expr, 0)?;
            }
            NodeAttr::NumericProp { prop, value } => {
                if !value.is_finite() {
                    return Err(WireError::InvalidTag);
                }
                out.push(1);
                out.push(*prop);
                out.extend_from_slice(&canonical_f64(*value).to_le_bytes());
            }
            NodeAttr::BindingCell(c) => {
                out.push(2);
                put_u16(out, *c);
            }
            NodeAttr::FormatHint(f) => {
                out.push(3);
                out.push(*f as u8);
            }
            NodeAttr::ChartSpec { mark, series_idx } => {
                if *mark > 5 {
                    return Err(WireError::InvalidTag);
                }
                out.push(4);
                out.push(*mark);
                put_u16(out, *series_idx);
            }
            NodeAttr::EachTable(t) => {
                out.push(5);
                put_u16(out, *t);
            }
            NodeAttr::Visibility(e) => {
                out.push(6);
                try_put_expr(out, e, 0)?;
            }
            NodeAttr::IslandRef {
                component_id,
                slot_name,
                fallback_node,
            } => {
                if profile == Profile::Sandboxed {
                    return Err(WireError::ProfileMismatch);
                }
                out.push(7);
                try_put_str(out, component_id, 64)?;
                try_put_str(out, slot_name, 64)?;
                put_u16(out, fallback_node.unwrap_or(u16::MAX));
            }
            NodeAttr::ForbiddenStringSink(_) => return Err(WireError::NonTextStringSink),
            NodeAttr::MathAst(b) => {
                out.push(9);
                try_put_bytes(out, b, 16_384)?;
            }
            NodeAttr::DiagramSpec(b) => {
                out.push(10);
                try_put_bytes(out, b, 16_384)?;
            }
            NodeAttr::VectorScene(b) => {
                out.push(11);
                try_put_bytes(out, b, 65_536)?;
            }
        }
    }
    match &node.action {
        NodeAction::None => {
            out.push(0);
            Ok(())
        }
        NodeAction::Local { assignments, emit } => {
            if assignments.len() > MAX_ASSIGNMENTS_PER_EVENT {
                return Err(WireError::BudgetExceeded);
            }
            out.push(1);
            out.push(assignments.len() as u8);
            for (i, op) in assignments.iter().enumerate() {
                op.check_target(&assignments[..i])?;
                put_u16(out, op.target_cell);
                try_put_expr(out, &op.expr, 0)?;
            }
            match emit {
                None => {
                    out.push(0);
                    Ok(())
                }
                Some((name, fields)) => {
                    if fields.len() > 16 {
                        return Err(WireError::BudgetExceeded);
                    }
                    out.push(1);
                    try_put_str(out, name, 64)?;
                    out.push(fields.len() as u8);
                    for (idx, (k, e)) in fields.iter().enumerate() {
                        if fields[..idx].iter().any(|(prev, _)| prev == k) {
                            return Err(WireError::InvalidTag);
                        }
                        try_put_str(out, k, 64)?;
                        try_put_expr(out, e, 0)?;
                    }
                    Ok(())
                }
            }
        }
        NodeAction::ServerAction {
            action_name,
            envelope_digest,
        } => {
            if profile == Profile::Sandboxed {
                return Err(WireError::ProfileMismatch);
            }
            out.push(2);
            try_put_str(out, action_name, 64)?;
            out.extend_from_slice(&envelope_digest.to_le_bytes());
            Ok(())
        }
    }
}
