//! Build-time font-stack inspection and shared `font-stacks.json` serialization (`LLP 1019`, `P9`, `P11`).
use crate::predicates::binds_style;
use exact_core_plan::{literal_value, BindingKey};
use exact_kernel_style::{generated::PropId, StyleId};
use exact_plan::{value::quote_json, BindingsRow, Plan, Value};
use std::fmt::Write;

/// Whether `p` declares any custom font stack (`stacks.len() > 8`), declared font family
/// (`!families.is_empty()`), or bundled font face (`!faces.is_empty()`).
/// Generic-only `font-family` (`system-ui`, `ui-monospace`, `serif`, etc.) uses platform
/// generic font descriptors without linking bundled font discovery (`P9`, `LLP 1019`).
pub fn plan_uses_custom_fonts(p: &Plan) -> bool {
    !p.faces.is_empty() || !p.families.is_empty() || p.stacks.len() > 8
}

/// Whether `p` can put a heading in a family other than the system's (stacks 0 to 2).
/// A computed role or family counts. A literal `inherit` or `unset` names no family.
pub fn plan_uses_family_headings(p: &Plan) -> bool {
    let heading = |b: BindingsRow| {
        b.is_prop(PropId::AccessibilityRole) && b.direct_text(p).is_none_or(|r| r == "heading")
    };
    let family = |b: BindingsRow| {
        b.is_style(StyleId::FontFamily)
            && !literal_value(p, &b).is_some_and(|v| {
                matches!(v, Value::Number(n) if n < 3.) || crate::style::unsets(b.id, &v)
            })
    };
    p.bindings.iter().any(heading) && p.bindings.iter().any(family)
}

/// Whether `p` binds `font-family` (including built-in generic families like `monospace`/`serif`)
/// or `font-style` (`italic`), used by Apple builds to enable `exact_typography` projection.
pub fn plan_uses_font_typography(p: &Plan) -> bool {
    plan_uses_custom_fonts(p) || binds_style(p, &[StyleId::FontFamily, StyleId::FontStyle])
}

/// Keep the styles the Android measurer and canvas need even with the default font.
pub fn plan_uses_android_typography(p: &Plan) -> bool {
    let styles = [
        StyleId::FontVariantNumeric,
        StyleId::LetterSpacing,
        StyleId::LineHeight,
        StyleId::LineClamp,
        StyleId::WhiteSpace,
    ];
    plan_uses_font_typography(p)
        || crate::plan_uses_paragraphs(p)
        || binds_style(p, &styles)
        || crate::plan_uses_text_decoration(p)
}

/// Serialize custom font stacks (`index >= 8`) and declared family face records from `plan`
/// into a deterministic JSON document (`{"stacks":{...},"faces":{...}}`) for mobile runtime
/// resolution (`LLP 1019`, `P11`).
pub fn serialize_custom_font_stacks(plan: &Plan) -> Option<Vec<u8>> {
    use exact_plan::StackMemberKind as K;
    if plan.stacks.len() <= 8 && plan.families.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(256);
    out.push_str("{\"stacks\":{");
    let stacks_start = out.len();
    for (idx, stack) in plan.stacks.iter().enumerate().skip(8) {
        let mut first = true;
        for m in stack.members.iter().map(|id| plan.stack_member(id)) {
            let name = match m.kind {
                K::Family => m.family.map_or("", |fid| plan.str(plan.familie(fid).name)),
                other => other.name(),
            };
            if name.is_empty() {
                continue;
            }
            if core::mem::take(&mut first) {
                let comma = if out.len() > stacks_start { "," } else { "" };
                let _ = write!(out, "{comma}\"{idx}\":[");
            } else {
                out.push(',');
            }
            quote_json(name, &mut out);
        }
        if !first {
            out.push(']');
        }
    }
    let any_stack = out.len() > stacks_start;
    out.push_str("},\"faces\":{");
    let faces_start = out.len();
    for fam in &plan.families {
        let name = plan.str(fam.name);
        if name.is_empty() {
            continue;
        }
        let mut first = true;
        for f in fam.faces.iter().map(|fid| plan.face(fid)) {
            let src = plan.str(f.source);
            if src.is_empty() {
                continue;
            }
            if core::mem::take(&mut first) {
                if out.len() > faces_start {
                    out.push(',');
                }
                quote_json(name, &mut out);
                out.push_str(":[");
            } else {
                out.push(',');
            }
            out.push_str("{\"source\":");
            quote_json(src, &mut out);
            let (w, m, it) = (f.weight, f.weight_max, f.italic);
            let _ = write!(out, ",\"weight\":{w},\"weightMax\":{m},\"italic\":{it}}}");
        }
        if !first {
            out.push(']');
        }
    }
    if !any_stack && out.len() == faces_start {
        return None;
    }
    out.push_str("}}");
    Some(out.into_bytes())
}

/// Whether `p` declares any `<select>` control (`NodeType::Control` with `PropId::Type == "select"`).
pub fn plan_uses_select(p: &exact_plan::Plan) -> bool {
    let control_type = exact_kernel_style::generated::NodeType::Control as u8;
    let type_prop = exact_kernel_style::generated::PropId::Type as u16;
    p.nodes.iter().any(|n| {
        n.node_type == control_type
            && n.bindings.iter().any(|id| {
                let b = p.binding(id);
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == type_prop
                    && exact_core_plan::direct(&p.code_at(b.expr), exact_plan::Opcode::Str)
                        .is_some_and(|s| p.str(exact_plan::StrId(s)) == "select")
            })
    })
}

/// Android sp samples needed to scale named text styles at the device font scale.
pub fn material_sp(plan: &Plan) -> Option<String> {
    let links = crate::dynamic(exact_core_plan::StyleColumn::Web);
    let named = |binding| exact_core_plan::names_text_style(plan, &binding, links);
    plan.bindings.iter().any(named).then(|| {
        exact_core::style_ir::named::MATERIAL_SP
            .map(|n| n.to_string())
            .join(",")
    })
}
