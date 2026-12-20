//! Lower a closed literal list from the already validated plan. Any dependency
//! on an account, persisted value or dynamic layout defers to the first worker frame.
use exact_core_plan::lists::program::{Program, Snapshot};
use exact_plan::{
    bytecode::{instructions_of, Instruction},
    Code, Opcode, Plan, StrId, TypeKind, Value,
};
pub(in crate::desktop) struct First {
    pub table: Snapshot,
    pub size: u32,
}
impl First {
    pub(in crate::desktop) fn lower(p: &Plan) -> Option<Self> {
        if p.slots.len() != 1
            || p.actions.len() != 1
            || p.handlers.len() != 1
            || !p.timers.is_empty()
            || p.router.is_some()
            || !p.resources.is_empty()
            || !p.derives.is_empty()
            || !p.component_defs.is_empty()
        {
            return None;
        }
        let slot = &p.slots[0];
        if slot.owner.is_some()
            || slot.late
            || slot.persist
            || p.type_(slot.ty).kind != TypeKind::Number
        {
            return None;
        }
        let mut init = instructions_of(p.code_at(slot.init));
        let v = init.next()?.ok()?;
        if v.op != Opcode::Number || !v.number.is_finite() {
            return None;
        }
        let mut op = init.next()?.ok()?.op;
        let mut n = v.number;
        if op == Opcode::Neg {
            n = -n;
            op = init.next()?.ok()?.op;
        }
        if op != Opcode::Return || init.next().is_some() {
            return None;
        }
        let initial = Value::Number(n);
        let program = Program::compile(p)?;
        let size = font_size(p)?;
        let table = program.snapshot(|name| (p.str(slot.name) == name).then_some(&initial))?;
        (!table.live && !table.rows.is_empty()).then_some(Self { table, size })
    }
}
fn literal(p: &Plan, code: Code) -> Option<Instruction> {
    let mut it = instructions_of(p.code_at(code));
    let value = it.next()?.ok()?;
    (it.next()?.ok()?.op == Opcode::Return && it.next().is_none()).then_some(value)
}

fn string(p: &Plan, op: Instruction) -> Option<&str> {
    (op.op == Opcode::Str).then(|| p.str(StrId(op.args[0] as u32)))
}
fn font_size(p: &Plan) -> Option<u32> {
    use exact_plan::BindingKind::{Prop, Style};
    use exact_schema::{PropId as P, StyleId as S};
    let mut size = None;
    let mut present = 0_u32;
    for (i, n) in p.nodes.iter().enumerate() {
        for id in n.bindings.iter() {
            let b = p.binding(id);
            let prop = |v: P| b.kind == Prop && b.id == v as u16;
            let style = |v: S| b.kind == Style && b.id == v as u16;
            // Program::compile has already validated the four non-literals below.
            let bit = if i == 0 && prop(P::EstimatedItemHeight) {
                0
            } else if i == 1 && style(S::Height) {
                1
            } else if i == 1 && style(S::BackgroundColor) {
                2
            } else if i == 2 && prop(P::Text) {
                3
            } else {
                let v = literal(p, b.expr)?;
                let text = string(p, v);
                let eq = |s| text == Some(s);
                match i {
                    0 if prop(P::AccessibilityRole) && eq("list") => 4,
                    0 if prop(P::Virtualized) && v.op == Opcode::Bool && v.args[0] == 1 => 5,
                    0 if style(S::Width) && eq("100%") => 6,
                    0 if style(S::Height) && eq("100%") => 7,
                    0 if style(S::Appearance) && eq("none") => 8,
                    0 if style(S::PositionType) && eq("relative") => 9,
                    1 if prop(P::AccessibilityRole) && eq("button") => 10,
                    1 if style(S::TextAlign) && eq("center") => 11,
                    1 if style(S::Display) && eq("flex") => 12,
                    1 if style(S::Width) && eq("100%") => 13,
                    1 if style(S::FlexShrink) && v.op == Opcode::Number && v.number == 0. => 14,
                    1 if style(S::Appearance) && eq("none") => 15,
                    1 if style(S::AlignItems) && eq("center") => 16,
                    1 if style(S::JustifyContent) && eq("center") => 17,
                    2 if style(S::TextAlign) && eq("center") => 18,
                    2 if style(S::TextColor) && matches!(text, Some("#ffffff" | "#fff")) => 19,
                    2 if style(S::FontSize)
                        && v.op == Opcode::Number
                        && v.number.fract() == 0.
                        && (12.0..=24.0).contains(&v.number) =>
                    {
                        size = Some(v.number as u32);
                        20
                    }
                    _ => return None,
                }
            };
            if present & (1 << bit) != 0 {
                return None;
            }
            present |= 1 << bit;
        }
    }
    (present == (1 << 21) - 1).then_some(size?)
}
