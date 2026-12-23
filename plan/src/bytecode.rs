//! Pure `#![no_std]` plan bytecode instruction decoding, extent limits,
//! and shared JS-target lowering tables (LLP 1230 D2).

pub mod stack;

use alloc::format;
use alloc::string::String;

use crate::bytes::{Reader, SmallSet, SmallStack};
pub use crate::is_literal;
pub use crate::strings::MAX_STRING;
use crate::{Opcode, Operand, Plan, ResourcesId, Stdlib, TypeKind, TypesId};

/// The most values a list, record or option the VM builds may hold, a shared
/// one counted once per place it appears: that expanded tree is what
/// equality, shape checks and conversions walk.
pub const MAX_VALUE_NODES: u64 = 1 << 24;

/// The most string bytes such a value may hold, counted the same way.
pub const MAX_VALUE_BYTES: u64 = MAX_STRING as u64;

/// The deepest such a value may nest: [`crate::Value::decode`]'s bound.
pub const MAX_VALUE_DEPTH: u32 = 64;

/// The most list steps one evaluation takes (LLP 1017.003 D3).
pub const MAX_LIST_STEPS: u32 = 1 << 16;

/// One decoded bytecode instruction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instruction {
    /// Its byte offset in the body.
    pub pc: usize,
    /// The opcode.
    pub op: Opcode,
    /// Integer operands in declared order.
    pub args: [u64; 3],
    /// The `f64` operand, if the opcode has one.
    pub number: f64,
}

/// Malformed bytecode encountered while decoding at `pc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError {
    /// Byte offset where decoding failed.
    pub pc: usize,
}

/// Decode the instruction at `r`.
#[inline]
pub fn decode(r: &mut Reader<'_>) -> Result<Instruction, DecodeError> {
    let pc = r.position();
    let malformed = |_| DecodeError { pc };
    let op = Opcode::from_wire(r.u8().map_err(malformed)?).ok_or(DecodeError { pc })?;
    let mut args = [0; 3];
    let mut number = 0.0;
    match op.operands() {
        &[] => {}
        &[Operand::U8 | Operand::Enum(_)] => args[0] = r.u8().map_err(malformed)? as u64,
        &[Operand::U16] => args[0] = r.u16().map_err(malformed)? as u64,
        &[Operand::U32 | Operand::Str | Operand::Idx(_)] => {
            args[0] = r.u32().map_err(malformed)? as u64;
        }
        &[Operand::F64] => number = r.f64().map_err(malformed)?,
        operands => {
            for (i, operand) in operands.iter().enumerate() {
                match operand {
                    Operand::U8 | Operand::Enum(_) => args[i] = r.u8().map_err(malformed)? as u64,
                    Operand::U16 => args[i] = r.u16().map_err(malformed)? as u64,
                    Operand::U32 | Operand::Str | Operand::Idx(_) => {
                        args[i] = r.u32().map_err(malformed)? as u64
                    }
                    Operand::F64 => number = r.f64().map_err(malformed)?,
                }
            }
        }
    }
    Ok(Instruction {
        pc,
        op,
        args,
        number,
    })
}

/// Every instruction of `code` in order, without following jumps; stops
/// after the first malformed one.
pub fn instructions(code: &[u8]) -> impl Iterator<Item = Result<Instruction, DecodeError>> + '_ {
    instructions_at(code, 0)
}

fn instructions_at(
    code: &[u8],
    pc: usize,
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + '_ {
    let mut r = Reader::at(code, pc);
    let mut failed = false;
    core::iter::from_fn(move || {
        if failed || r.is_empty() {
            return None;
        }
        let next = decode(&mut r);
        failed = next.is_err();
        Some(next)
    })
}

/// The single 32-bit operand of a load followed immediately by a return.
#[inline]
pub fn direct(body: &[u8], load: Opcode) -> Option<u32> {
    let [op, a, b, c, d, ret] = *body else {
        return None;
    };
    (op == load as u8 && ret == Opcode::Return as u8).then(|| u32::from_le_bytes([a, b, c, d]))
}

/// Does the expression return the value on top of the stack unchanged?
/// A helper may drop locals and a branch may jump over its alternative.
/// A malformed exit or a backward jump has no answer.
pub fn returns_value(code: &[u8], next: usize) -> Option<bool> {
    let mut reader = Reader::new(code);
    reader.bytes(next).ok()?;
    loop {
        let step = decode(&mut reader).ok()?;
        match step.op {
            Opcode::DropLocal => {}
            Opcode::Jump => {
                let skip = (step.args[0] as usize).checked_sub(reader.position())?;
                reader.bytes(skip).ok()?;
            }
            op => return Some(op == Opcode::Return),
        }
    }
}

/// Every instruction of an owned [`crate::CodeSlice`] in order without
/// materializing a paged bytecode pool.
pub fn instructions_of<'a>(
    code: crate::CodeSlice<'a>,
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    let mut pos = 0usize;
    let mut failed = false;
    core::iter::from_fn(move || {
        let slice = code.as_slice();
        if failed || pos >= slice.len() {
            return None;
        }
        let mut r = Reader::at(slice, pos);
        let next = decode(&mut r);
        pos = r.position();
        failed = next.is_err();
        Some(next)
    })
}

/// The field concatenated by a complete `resource.map(page => page.items).flat()` expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageProjection {
    /// Source of the page chain, indexed in the resource table.
    pub resource: usize,
    /// List field in each page record.
    pub field: usize,
    /// Element type of the flattened list.
    pub item: TypesId,
    /// Byte offset to report when the projection exceeds a limit.
    pub pc: usize,
}

/// Accept only the complete expression. A callback that uses the index,
/// captures another cell or applies any other operation runs in the VM.
pub fn page_projection(p: &Plan, body: &[u8]) -> Option<PageProjection> {
    let mut code = instructions(body);
    let mut take = |op| {
        let ins = code.next()?.ok()?;
        (ins.op == op).then_some(ins)
    };
    let resource = ResourcesId(take(Opcode::LoadResource)?.args[0] as u32);
    p.pagination(resource)?;
    let end = take(Opcode::Map)?.args[0] as usize;
    if take(Opcode::LoadLocal)?.args[0] != 0 {
        return None;
    }
    let field = take(Opcode::Field)?.args[0] as usize;
    let call = take(Opcode::Call)?;
    take(Opcode::Return)?;
    if call.pc != end || call.args[0] != Stdlib::Flat as u64 || code.next().is_some() {
        return None;
    }
    let page = p.type_(p.type_(p.resource(resource).ty).elem?);
    let list = p.type_(p.field(page.fields.iter().nth(field)?).ty);
    if page.kind != TypeKind::Record || list.kind != TypeKind::List {
        return None;
    }
    Some(PageProjection {
        resource: resource.0 as usize,
        field,
        item: list.elem?,
        pc: call.pc,
    })
}

/// The projection of a settled root derive with a matching list element type.
pub fn page_derive(p: &Plan, index: usize) -> Option<PageProjection> {
    let row = p.derives.get(index)?;
    if row.unsettled || row.owner.is_some() {
        return None;
    }
    let view = page_projection(p, &p.code_at(row.body))?;
    let result = p.type_(row.ty);
    (result.kind == TypeKind::List && result.elem == Some(view.item)).then_some(view)
}

/// Instructions reachable through at-read derive rows, each row scanned once.
/// This is a dependency walk; nested offsets remain local to their bodies.
pub fn transitive_instructions<'a>(
    plan: &'a Plan,
    code: &'a [u8],
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    dependencies::<false>(plan, code)
}

/// Follow the calculations that supply an expression, including settled
/// derives, each component caller's arguments and captured initializers.
pub fn input_instructions<'a>(
    plan: &'a Plan,
    code: &'a [u8],
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    dependencies::<true>(plan, code)
}

fn dependencies<'a, const INPUTS: bool>(
    plan: &'a Plan,
    code: &'a [u8],
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    let mut bodies = SmallStack::<crate::Code, 8>::default();
    let mut seen = SmallSet::<u32, 8>::default();
    let mut current = instructions_of(crate::CodeSlice::borrowed(code));

    core::iter::from_fn(move || loop {
        let Some(next) = current.next() else {
            current = instructions_of(plan.code_at(bodies.pop()?));
            continue;
        };
        let Ok(ins) = &next else { return Some(next) };
        let id = ins.args[0] as u32;
        if INPUTS && ins.op == Opcode::LoadSlot {
            if let Some(slot) = plan.slots.get(id as usize) {
                if slot.owner.is_some() && seen.insert(plan.derives.len() as u32 + id) {
                    bodies.push(slot.init);
                }
            }
        } else if ins.op == Opcode::LoadDerive {
            let row = plan.derives.get(id as usize);
            if let Some(row) = row.filter(|r| (INPUTS || r.unsettled) && seen.insert(id)) {
                let prop = (INPUTS && row.unsettled)
                    .then(|| plan.component_prop(id))
                    .flatten();
                if let Some((def, index)) = prop {
                    for site in plan.component_uses.iter().filter(|site| site.def == def) {
                        if let Some(arg) = site.args.iter().nth(index as usize) {
                            bodies.push(plan.arg(arg).expr);
                        }
                    }
                } else {
                    bodies.push(row.body);
                }
            }
        }
        return Some(next);
    })
}

/// Assemble the canonical page identity or name the invalid input field (LLP 1262).
/// Lowered bodies resolve shadowing and inline calls. Each reactive read contributes
/// its value once, in first-use order, including a derive read as a single value.
pub fn page_query_key(
    plan: &Plan,
    resource: crate::ResourcesId,
    next: crate::Code,
) -> Result<crate::asm::Asm, &'static str> {
    page_query_key_in(plan, &mut plan.code.reader(), resource, next)
}

pub(crate) fn page_query_key_in(
    plan: &Plan,
    reader: &mut crate::code_pool::CodeReader<'_>,
    resource: crate::ResourcesId,
    next: crate::Code,
) -> Result<crate::asm::Asm, &'static str> {
    use crate::asm::{Arg, Asm};
    use Opcode::*;

    let mut seen = SmallSet::<(u8, u32), 8>::default();
    let mut seen_total = 0u32;
    let mut checked = SmallSet::<u32, 8>::default();
    let mut bodies = SmallStack::<(crate::Code, bool), 8>::default();

    let row = plan.resource(resource);
    let args = row.args.iter().map(|id| ("args", plan.arg(id).expr, 1));
    let gate = row.gate.iter().map(|id| ("gate", plan.arg(id).expr, 0));
    let mut key = Asm::new();
    for (field, code, params) in args.chain(gate).chain([("next_expr", next, 2)]) {
        // Derives have no page parameters. Only their values enter the key.
        bodies.push((code, true));
        while let Option::Some((body, direct)) = bodies.pop() {
            let bytes = reader.get(body).ok_or(field)?;
            let mut r = Reader::new(&bytes);
            while !r.is_empty() {
                let step = decode(&mut r).map_err(|_| field)?;
                let index = step.args[0] as u32;
                match step.op {
                    LoadParam if !direct || index >= params => return Err(field),
                    Call => {
                        let call = Stdlib::from_wire(index as u8).ok_or(field)?;
                        if !page_call_allowed(call, direct) {
                            return Err(field);
                        }
                        continue;
                    }
                    LoadItem | LoadIndex | LoadBound | NativeProps | StoreSlot | Send | Command
                    | CallActionProp | Refresh | MoreResource | RetryResource => return Err(field),
                    LoadSlot => {
                        if plan.slots.get(index as usize).ok_or(field)?.owner.is_some() {
                            return Err(field);
                        }
                    }
                    LoadDerive => {
                        if checked.insert(index) {
                            let derive = plan.derives.get(index as usize).ok_or(field)?;
                            if derive.owner.is_some() {
                                return Err(field);
                            }
                            bodies.push((derive.body, false));
                        }
                    }
                    LoadResource | CurrentResource | PendingResource | FailedResource
                    | FailureResource | PendingMutation | FailedMutation | FailureMutation
                    | HasMoreResource | CappedResource | PendingMoreResource
                    | FailedMoreResource | FailureMoreResource => {}
                    _ => continue,
                }
                if direct && seen.insert((step.op as u8, index)) {
                    seen_total += 1;
                    key.op(step.op, &[Arg::Idx(index)]);
                }
            }
        }
    }
    key.list(seen_total);
    Ok(key)
}

fn page_call_allowed(function: Stdlib, direct: bool) -> bool {
    use Stdlib::*;
    match function {
        // A derive exposes the current shared files as a reactive value.
        SharedFiles => !direct,
        PerformanceNow | Frame | RangeFrame | Measure | ElementFromPoint | ElementsFromPoint
        | QuerySelectorAll => false,
        // These callbacks have their own opcodes with inline bodies.
        Map | Filter => false,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | First | At | FormatDate | StartsWith | EndsWith | ParseNumber | Ceil | Round
        | CalendarDiff | Open | Push | Replace | Back | Select | Go | Reset | FormatDay | Sin
        | Cos | Fragment => true,
    }
}

/// Whether `function` charges list steps on the evaluation's iteration budget
/// (`MAX_LIST_STEPS`, LLP 1088 §9.1). Exhaustive over [`Stdlib`] so new
/// entries must declare their budget behaviour.
pub const fn stdlib_list_stepped(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat => true,
        SortBy | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml
        | ToLowerCase | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | Map | Filter
        | Frame | RangeFrame | Measure | ElementFromPoint | ElementsFromPoint
        | QuerySelectorAll | Open | Push | Replace | Back | Select | Go | Reset | SharedFiles
        | PerformanceNow | FormatTime | Length | IsEmpty | ToString | Floor | Max | Min | Stack
        | Top | Depth | Params | SearchParam | Trim | First | At | FormatDate | StartsWith
        | EndsWith | ParseNumber | Ceil | Round | CalendarDiff | FormatDay | Sin | Cos
        | Fragment => false,
    }
}

/// Whether `function` builds a string whose UTF-8 byte length must be bounded
/// by [`MAX_STRING`] (beyond stepped list calls like `join` and `sortBy`).
/// Exhaustive over [`Stdlib`].
pub const fn stdlib_checks_string_extent(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T => true,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | ToFixed | FormatNumber | FormatDecimal | Map | Filter | Frame | RangeFrame | Measure
        | ElementFromPoint | ElementsFromPoint | QuerySelectorAll | Open | Push | Replace
        | Back | Select | Go | Reset | SharedFiles | PerformanceNow | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | First | At | FormatDate | StartsWith | EndsWith | ParseNumber | Ceil | Round
        | CalendarDiff | FormatDay | Sin | Cos | Fragment => false,
    }
}

/// Whether `function` returns an optional value (`Option<T>`). Exhaustive over [`Stdlib`].
pub const fn stdlib_returns_option(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        First | At | ParseNumber | CalendarDiff | ElementFromPoint => true,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | Map | Filter | Frame
        | RangeFrame | Measure | ElementsFromPoint | QuerySelectorAll | Open | Push | Replace
        | Back | Select | Go | Reset | SharedFiles | PerformanceNow | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | FormatDate | StartsWith | EndsWith | Ceil | Round | FormatDay | Sin | Cos
        | Fragment => false,
    }
}

/// JavaScript infix operator for arithmetic, string concatenation, and
/// ordered comparison opcodes.
pub const fn js_binary_operator(op: Opcode) -> Option<&'static str> {
    match op {
        Opcode::Add | Opcode::Concat => Some("+"),
        Opcode::Sub => Some("-"),
        Opcode::Mul => Some("*"),
        Opcode::Div => Some("/"),
        Opcode::Rem => Some("%"),
        Opcode::Lt => Some("<"),
        Opcode::Le => Some("<="),
        Opcode::Gt => Some(">"),
        Opcode::Ge => Some(">="),
        _ => None,
    }
}

/// JavaScript source keeps the sign of zero that `String(-0)` drops.
pub fn js_number(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".into()
    } else {
        exact_num::js(n)
    }
}

/// Finite `f64` as a parenthesized-when-negative JavaScript number literal,
/// keeping a leading `-` apart from any preceding unary or binary operator.
pub fn js_number_literal(n: f64) -> Option<String> {
    n.is_finite().then(|| js_number_expr(n))
}

/// Any `f64` (including `NaN`, `Infinity`, and `-Infinity`) as a JavaScript
/// expression.
pub fn js_number_expr(n: f64) -> String {
    let literal = js_number(n);
    if literal.starts_with('-') {
        format!("({literal})")
    } else {
        literal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::Asm;
    use crate::builder::PlanBuilder;

    #[test]
    fn checking_a_missing_input_preserves_the_callback_stack_and_pending_branches() {
        use stack::{Detail::Plain, Expression, Input, Resume, StackTypes};
        let builder = PlanBuilder::new(0, 0);
        let p = builder.plan();
        let mut body = Asm::new();
        let end = body.label();
        let other = body.label();
        body.number(1.)
            .list(1)
            .each_item(Opcode::Map, end)
            .bool(true)
            .jump_if_false(other)
            .load_slot(crate::SlotsId(0))
            .load_derive(crate::DerivesId(0))
            .simple(Opcode::Add)
            .jump(end)
            .place(other)
            .load_local(0)
            .place(end);
        let code = body.finish();
        for supplied in [TypeKind::Number, TypeKind::Bool] {
            let mut types = StackTypes::<32>::default();
            let mut resume = Resume::default();
            let mut reads = alloc::vec::Vec::new();
            let mut check = |resume: &mut Resume, ready: bool| {
                types.expression::<true>(
                    p,
                    &code,
                    Expression::Producer,
                    None,
                    Some(resume),
                    |op, _, _| {
                        reads.push(op.op);
                        match op.op {
                            Opcode::LoadSlot => Some(Input::Known((TypeKind::Number, Plain))),
                            Opcode::LoadDerive if ready => Some(Input::Known((supplied, Plain))),
                            Opcode::LoadDerive => Some(Input::Pending),
                            _ => panic!("unexpected input {:?}", op.op),
                        }
                    },
                )
            };
            assert_eq!(check(&mut resume, false), None);
            assert!(resume.mode() == Some(Expression::Producer));
            let result = check(&mut resume, true);
            assert!(resume.mode().is_none());
            assert_eq!(
                reads,
                [Opcode::LoadSlot, Opcode::LoadDerive, Opcode::LoadDerive]
            );
            if supplied == TypeKind::Number {
                let (kind, detail) = result.unwrap();
                assert_eq!(kind, TypeKind::List);
                assert_eq!(types.element(p, detail), Some((TypeKind::Number, Plain)));
            } else {
                assert_eq!(result, None);
            }
        }
    }

    #[test]
    fn invalid_operator_inputs_do_not_fall_through_to_the_resolver() {
        let builder = PlanBuilder::new(0, 0);
        for op in [
            Opcode::Neg,
            Opcode::Not,
            Opcode::Eq,
            Opcode::Lt,
            Opcode::Add,
            Opcode::Concat,
        ] {
            let mut body = Asm::new();
            match op {
                Opcode::Neg => body.bool(true),
                Opcode::Not => body.number(0.),
                Opcode::Eq => body.bool(true).number(0.),
                Opcode::Lt | Opcode::Add => body.bool(true).bool(false),
                _ => body.number(1.).number(2.),
            };
            body.simple(op);
            let value = stack::StackTypes::<32>::default().expression::<true>(
                builder.plan(),
                &body.finish(),
                stack::Expression::Producer,
                None,
                None,
                |step, _, _| panic!("delegated an invalid {:?}", step.op),
            );
            assert_eq!(value, None, "{op:?}");
        }
    }

    #[test]
    fn only_a_forward_exit_preserves_the_value() {
        let mut body = Asm::new();
        let end = body.label();
        body.drop_local().jump(end);
        let other = body.position() as usize;
        body.bool(false).place(end).drop_local();
        let code = body.finish();
        assert_eq!(returns_value(&code, 0), Some(true));
        assert_eq!(returns_value(&code, other), Some(false));
        assert_eq!(returns_value(&code[..other], 0), None);

        let mut cycle = Asm::new();
        let start = cycle.label();
        cycle.place(start).drop_local().jump(start);
        assert_eq!(returns_value(&cycle.finish(), 0), None);
    }

    #[test]
    fn a_callback_and_its_caller_can_join_at_the_same_offset() {
        use stack::{Detail::Plain, Expression, StackTypes};
        let builder = PlanBuilder::new(0, 0);
        let p = builder.plan();
        for damage in [
            None,
            Some(Opcode::BindLocal),
            Some(Opcode::DropLocal),
            Some(Opcode::Bool),
        ] {
            let mut body = Asm::new();
            let other = body.label();
            let fallback = body.label();
            let another = body.label();
            let end = body.label();
            body.bool(true)
                .jump_if_false(other)
                .number(1.)
                .list(1)
                .jump(end)
                .place(other)
                .number(2.)
                .list(1)
                .each_item(Opcode::Map, end);
            match damage {
                Some(Opcode::BindLocal) => {
                    body.bool(true).bind_local();
                }
                Some(Opcode::DropLocal) => {
                    body.drop_local().number(0.).bind_local();
                }
                _ => {}
            }
            body.bool(false)
                .jump_if_false(fallback)
                .load_local(0)
                .jump(end)
                .place(fallback)
                .bool(false)
                .jump_if_false(another);
            if damage == Some(Opcode::Bool) {
                body.bool(false);
            } else {
                body.number(4.);
            }
            body.jump(end).place(another).number(3.).place(end);
            let mut types = StackTypes::<32>::default();
            let code = body.finish();
            assert_eq!(
                stack::inputs_in_scope(&code, |_, _| false),
                !matches!(damage, Some(Opcode::BindLocal | Opcode::DropLocal))
            );
            let value =
                types
                    .expression::<true>(p, &code, Expression::Producer, None, None, |_, _, _| None);
            if damage.is_none() {
                let (kind, items) = value.unwrap();
                assert_eq!(kind, TypeKind::List);
                assert_eq!(types.element(p, items), Some((TypeKind::Number, Plain)));
            } else {
                assert_eq!(value, None);
            }
            for mode in [Expression::Guard, Expression::Producer] {
                assert_eq!(
                    types.expression::<false>(p, &code, mode, None, None, |_, _, _| None),
                    None
                );
            }
        }
    }

    #[test]
    fn a_computed_input_cannot_query_the_mounted_tree() {
        use stack::StackTypes;
        let mut builder = PlanBuilder::new(0, 0);
        let selector = builder.str(r#"[data-place~="lake"]"#);
        let mut types = StackTypes::<32>::default();
        for call in [
            Stdlib::QuerySelectorAll,
            Stdlib::ElementFromPoint,
            Stdlib::ElementsFromPoint,
        ] {
            let mut body = Asm::new();
            if call == Stdlib::QuerySelectorAll {
                body.str(selector);
            } else {
                body.number(1.).number(2.);
            }
            body.call(call);
            let code = body.finish();
            let value = types.expression::<true>(
                builder.plan(),
                &code,
                stack::Expression::Producer,
                None,
                None,
                |_, _, _| None,
            );
            assert_eq!(value, None, "{call:?}");
        }
    }

    #[test]
    fn an_absent_item_cannot_enable_an_unsupported_call() {
        use stack::{Expression, StackTypes};
        let builder = PlanBuilder::new(0, 0);
        for call in [
            Stdlib::Map,
            Stdlib::Filter,
            Stdlib::Frame,
            Stdlib::RangeFrame,
            Stdlib::Measure,
            Stdlib::SharedFiles,
            Stdlib::QuerySelectorAll,
        ] {
            let mut body = Asm::new();
            let end = body.label();
            body.list(0).each_item(Opcode::Map, end);
            for _ in 0..call.arity() {
                body.load_local(0);
            }
            body.call(call).place(end);
            let result = StackTypes::<32>::default().expression::<true>(
                builder.plan(),
                &body.finish(),
                Expression::Producer,
                None,
                None,
                |_, _, _| None,
            );
            assert_eq!(result, None, "{call:?}");
        }
    }

    #[test]
    fn scalar_calls_consume_wire_arguments_in_stack_order() {
        use crate::TypeKind::{Bool, Number, String};
        use stack::{Detail::Plain, StackTypes};
        let mut types = StackTypes::<32>::default();
        let builder = PlanBuilder::new(0, 0);
        let p = builder.plan();
        for (call, args, result) in [
            (Stdlib::PerformanceNow, vec![], Number),
            (Stdlib::Trim, vec![String], String),
            (Stdlib::StartsWith, vec![String, String], Bool),
            (
                Stdlib::FormatNumber,
                vec![Number, String, Number, String],
                String,
            ),
            (
                Stdlib::FormatNumber,
                vec![Number, String, String, String],
                String,
            ),
            (
                Stdlib::FormatDate,
                vec![String, Number, String, String],
                String,
            ),
            (
                Stdlib::FormatDate,
                vec![Number, Number, String, String],
                String,
            ),
        ] {
            assert_eq!(args.len(), call.arity());
            let args: Vec<_> = args.into_iter().map(|k| (k, Plain)).collect();
            let mut stack = args.clone();
            assert_eq!(types.call(p, call, &mut stack), Some((result, Plain)));
            assert!(stack.is_empty());
            for i in 0..args.len() {
                let mut short = args[i + 1..].to_vec();
                assert_eq!(types.call(p, call, &mut short), None, "{call:?} {i}");
                let mut invalid = args.clone();
                invalid[i] = (Bool, Plain);
                assert_eq!(types.call(p, call, &mut invalid), None, "{call:?} {i}");
            }
        }
        for call in [Stdlib::At, Stdlib::First, Stdlib::Length, Stdlib::Map] {
            assert_eq!(
                call.fixed_result(p, || panic!("requires a polymorphic input")),
                None
            );
        }
    }

    #[test]
    fn either_branch_can_supply_the_declared_failure_record() {
        use stack::{Detail::*, StackTypes};
        use TypeKind::{Record, String};
        let mut builder = PlanBuilder::new(0, 0);
        let text = builder.primitive(String);
        let fields = Plan::FAILURE_FIELDS.map(|name| (name, text));
        let declared = (Record, Typed(builder.record("Failure", &fields)));
        let other = (Record, Typed(builder.record("Other", &fields)));
        let partial = (Record, Typed(builder.record("Failure", &fields[..2])));
        let failure = (Record, Failure);
        let p = builder.plan();
        let mut types = StackTypes::<32>::default();
        assert_eq!(types.combine(p, failure, declared), Some(declared));
        assert_eq!(types.combine(p, declared, failure), Some(declared));
        for invalid in [other, partial] {
            assert_eq!(types.combine(p, failure, invalid), None);
            assert_eq!(types.combine(p, invalid, declared), None);
        }
    }

    #[test]
    fn constructors_check_fields_and_keep_the_common_nested_payload() {
        use stack::{Detail::*, StackTypes};
        use TypeKind::{Bool, List, Number, Option as Optional, Record, String};
        let mut builder = PlanBuilder::new(0, 0);
        let number = builder.primitive(Number);
        let numbers = builder.list(number);
        let label = builder.primitive(String);
        let row = builder.record("Row", &[("name", label), ("values", numbers)]);
        let p = builder.plan();
        let mut types = StackTypes::<32>::default();
        let marker = (Bool, Plain);
        let name = (String, Plain);
        let values = (List, Scalar(Number));
        let mut stack = vec![marker, name, values];
        let id = u64::from(row.0);
        assert_eq!(
            types.construct(p, Opcode::Record, id, &mut stack),
            Some((Record, Typed(row)))
        );
        assert_eq!(stack, [marker]);
        let empty = types.construct(p, Opcode::List, 0, &mut stack).unwrap();
        assert_eq!(empty, (List, Empty));
        for items in [[empty, values], [values, empty]] {
            stack.extend(items);
            let rows = types.construct(p, Opcode::List, 2, &mut stack).unwrap();
            assert_eq!(types.element(p, rows.1), Some(values));
            stack.push(rows);
            let present = types.construct(p, Opcode::Some, 0, &mut stack).unwrap();
            assert_eq!(present.0, Optional);
            assert_eq!(types.element(p, present.1), Some(rows));
            let absent = types.construct(p, Opcode::None, 0, &mut stack).unwrap();
            assert_eq!(types.combine(p, present, absent), Some(present));
            assert_eq!(stack, [marker]);
        }
        for (op, arg, mut stack) in [
            (Opcode::Record, id, vec![name, (List, Scalar(String))]),
            (Opcode::Record, id, vec![values, name]),
            (Opcode::Record, id, vec![name]),
            (Opcode::Record, u64::from(numbers.0), vec![]),
            (Opcode::Some, 0, vec![]),
            (Opcode::List, 2, vec![values]),
            (Opcode::List, 2, vec![values, (List, Scalar(String))]),
        ] {
            let before = stack.clone();
            assert_eq!(types.construct(p, op, arg, &mut stack), None, "{op:?}");
            assert_eq!(stack, before);
        }
    }

    #[test]
    fn list_assignment_preserves_domains_at_joins_and_in_records() {
        use stack::{declared, type_fits, Detail::*, StackTypes};
        use TypeKind::{List, Number, String};
        let mut builder = PlanBuilder::new(0, 0);
        let single = builder.string_enum(&["Lake".into()]);
        let both = builder.string_enum(&["Lake".into(), "Hill".into()]);
        let small = builder.list_with_maximum(single, core::num::NonZeroU32::new(1));
        let large = builder.list_with_maximum(both, core::num::NonZeroU32::new(2));
        let limit = builder.list_with_maximum(both, core::num::NonZeroU32::new(u32::MAX));
        let all = builder.list(both);
        let row = builder.record("Row", &[("places", large)]);
        let hill = (String, Literal(builder.str("Hill")));
        let moon = (String, Literal(builder.str("Moon")));
        let p = builder.plan();
        let mut types = StackTypes::<32>::default();
        assert!(type_fits(p, small, large) && type_fits(p, large, all));
        assert!(!type_fits(p, large, small) && !type_fits(p, all, large));
        let lake = declared(p, single);
        for (mut values, valid) in [
            (vec![lake, hill], true),
            (vec![lake, moon], false),
            (vec![lake, hill, lake], false),
        ] {
            let n = values.len() as u64;
            let list = types.construct(p, Opcode::List, n, &mut values).unwrap();
            let either = types.combine(p, list, declared(p, small)).unwrap();
            for source in [list, either] {
                assert_eq!(types.assign(p, source, large).is_some(), valid);
                let mut stack = vec![source];
                let made = types.construct(p, Opcode::Record, row.0.into(), &mut stack);
                assert_eq!(made.is_some(), valid);
            }
        }
        let mut stack = vec![declared(p, all), (Number, Constant(0)), (Number, Upper(2))];
        let slice = types.call(p, Stdlib::Slice, &mut stack).unwrap();
        assert_eq!(slice.0, List);
        assert!(types.assign(p, slice, large).is_none());
        for (other, fits) in [(large, true), (limit, false)] {
            let mut args = vec![declared(p, large), declared(p, other)];
            let joined = types.call(p, Stdlib::Concat, &mut args).unwrap();
            assert_eq!(types.assign(p, joined, limit).is_some(), fits);
            assert!(types.assign(p, joined, all).is_some());
        }
    }

    #[test]
    fn calls_preserve_nested_payloads_and_leave_the_stack_alone_on_failure() {
        use stack::{Detail::*, StackTypes};
        use TypeKind::{Bool, List, Number, Option as Optional, String};
        let builder = PlanBuilder::new(0, 0);
        let p = builder.plan();
        let mut types = StackTypes::<32>::default();
        let numbers = (List, Scalar(Number));
        let strings = (List, Scalar(String));
        let rows = (List, types.payload(numbers));
        let units = (List, types.payload((TypeKind::Unit, Plain)));
        let boolean = (Bool, Plain);
        let number = (Number, Plain);
        let string = (String, Plain);
        let cases = [
            (Stdlib::Length, vec![strings], number),
            (Stdlib::IsEmpty, vec![numbers], boolean),
            (Stdlib::ToString, vec![boolean], string),
            (Stdlib::Slice, vec![strings, number, number], strings),
            (Stdlib::SortBy, vec![rows, numbers, boolean], rows),
            (Stdlib::Sum, vec![numbers], number),
            (Stdlib::Sum, vec![(List, Empty)], number),
            (Stdlib::First, vec![rows], (Optional, rows.1)),
            (
                Stdlib::At,
                vec![strings, number],
                (Optional, Scalar(String)),
            ),
            (Stdlib::Flat, vec![rows], numbers),
            (Stdlib::Concat, vec![(List, Empty), strings], strings),
            (Stdlib::Join, vec![strings, string], string),
            (Stdlib::Includes, vec![numbers, number], boolean),
            (Stdlib::Includes, vec![(List, Empty), boolean], boolean),
            (Stdlib::IndexOf, vec![string, string], number),
            (Stdlib::T, vec![string, string, strings], string),
        ];
        for f in Stdlib::ALL {
            // Map and filter use callback opcodes. Other polymorphic calls
            // need an operand example because they have no fixed signature.
            if !matches!(f, Stdlib::Map | Stdlib::Filter)
                && (f.params().contains(&"any") || f.returns() == "any")
            {
                assert!(cases.iter().any(|case| case.0 == f), "missing {f:?}");
            }
        }
        for (call, args, result) in cases {
            let mut stack = vec![boolean];
            stack.extend(&args);
            assert_eq!(args.len(), call.arity());
            assert_eq!(types.call(p, call, &mut stack), Some(result), "{call:?}");
            assert_eq!(stack, [boolean]);
        }
        for (call, mut args) in [
            (Stdlib::ToString, vec![units]),
            (Stdlib::Sum, vec![strings]),
            (Stdlib::Flat, vec![numbers]),
            (Stdlib::At, vec![strings, boolean]),
            (Stdlib::Concat, vec![numbers, strings]),
            (Stdlib::Join, vec![units, string]),
            (Stdlib::IndexOf, vec![numbers, string]),
            (Stdlib::Includes, vec![strings, number]),
            (Stdlib::Includes, vec![rows, numbers]),
            (Stdlib::T, vec![string, string, numbers]),
            (Stdlib::ParseNumber, vec![boolean]),
            (Stdlib::Range, vec![]),
        ] {
            let before = args.clone();
            assert_eq!(types.call(p, call, &mut args), None, "{call:?}");
            assert_eq!(args, before, "{call:?}");
        }
    }

    #[test]
    fn js_number_formatting_handles_signed_zero_and_non_finite() {
        assert_eq!(js_number_literal(0.0).as_deref(), Some("0"));
        assert_eq!(js_number_literal(-0.0).as_deref(), Some("(-0)"));
        assert_eq!(js_number_literal(-3.5).as_deref(), Some("(-3.5)"));
        assert_eq!(js_number_literal(42.0).as_deref(), Some("42"));
        assert_eq!(js_number_literal(-1e300).as_deref(), Some("(-1e+300)"));
        assert_eq!(js_number_literal(f64::NAN), None);
        assert_eq!(js_number(-f64::NAN), "NaN");
        assert_eq!(js_number_expr(f64::NAN), "NaN");
        assert_eq!(js_number_expr(f64::INFINITY), "Infinity");
        assert_eq!(js_number_expr(f64::NEG_INFINITY), "(-Infinity)");
    }

    #[test]
    fn stdlib_tables_and_transitive_walk_agree() {
        assert!(stdlib_list_stepped(Stdlib::Join));
        assert!(stdlib_list_stepped(Stdlib::Slice));
        assert!(!stdlib_list_stepped(Stdlib::Length));
        assert!(stdlib_checks_string_extent(Stdlib::EncodeRouteSegment));
        assert!(!stdlib_checks_string_extent(Stdlib::Trim));
        assert!(stdlib_returns_option(Stdlib::ParseNumber));
        assert!(!stdlib_returns_option(Stdlib::Sum));
        assert_eq!(js_binary_operator(Opcode::Add), Some("+"));
        assert_eq!(js_binary_operator(Opcode::Ge), Some(">="));
        assert_eq!(js_binary_operator(Opcode::Not), None);

        let mut builder = PlanBuilder::new(0, 1);
        let mut a = Asm::new();
        a.number(1.0);
        let body = builder.code(a);
        let plan = builder.finish().unwrap();
        let ops: Vec<_> = transitive_instructions(&plan, plan.code(body))
            .map(Result::unwrap)
            .collect();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0].op, Opcode::Number);
        assert_eq!(ops[1].op, Opcode::Return);
    }
}
