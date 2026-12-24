use crate::display_scope::{guard_payload, input_type, reads_at_use, DisplayScope};
use alloc::vec::Vec;
use exact_core::vm::KeyTable;
use exact_plan::bytecode::stack::{
    fits_kind, Detail, Expression, Input, Operand, Resume, StackTypes,
};
use exact_plan::{
    bytecode::{returns_value, Instruction},
    ArmsId, BindingsRow, Code, Opcode as Op, Plan, Stdlib, TypeKind as Kind, TypesId,
};

use Detail::{Nested, Plain, Typed};
use Input::{Declared, Known, Pending};
use Kind::{Bool, List, Option as Optional, Record, String};

type Types = StackTypes<{ super::MAX_CHOICE_DEPTH }>;

struct Checked<'a> {
    seen: KeyTable<Option<Operand>>,
    pending: Vec<Body>,
    calls: bool,
    mode: Expression,
    scope: Option<&'a DisplayScope<'a>>,
}

#[derive(Clone, Copy)]
enum Goal {
    Choice,
    Input(TypesId, bool),
    Positions,
    Payload(Kind),
    Producer(TypesId, bool),
}

#[derive(Clone, Copy)]
struct Body {
    arm: Option<ArmsId>,
    expr: Code,
    goal: Goal,
    depth: usize,
    save: Option<u32>,
}

fn choice<const COMPONENTS: bool, const SELECT: u32, const FILTER: bool, const ROWS: u8>(
    p: &Plan,
    arm: Option<ArmsId>,
    b: &BindingsRow,
    scope: Option<&DisplayScope<'_>>,
    calls: bool,
    mode: Expression,
) -> Option<Kind> {
    let check = result::<COMPONENTS, SELECT, FILTER, ROWS>;
    let mut checked = Checked {
        scope,
        calls,
        mode,
        seen: KeyTable::default(),
        pending: Vec::new(),
    };
    let mut types = Types::default();
    let root = Body {
        arm,
        expr: b.expr,
        goal: Goal::Choice,
        depth: 0,
        save: None,
    };
    // Direct readers can check each body once from its declared inputs.
    // Even an empty suspension stack can link its cleanup into the product.
    if !FILTER || ROWS != 2 {
        let value = check(p, b, root, &mut checked, &mut types, None)?;
        while let Some(input) = checked.pending.pop() {
            check(p, b, input, &mut checked, &mut types, None)?;
        }
        return Some(value.0);
    }
    let mut kind = None;
    let mut suspended = Vec::new();
    let mut current = Some((root, Resume::default()));
    while let Some((body, mut resume)) = current {
        let start = checked.pending.len();
        match check(p, b, body, &mut checked, &mut types, Some(&mut resume)) {
            Some(value) => {
                if let Some(at) = body.save {
                    *checked.seen.by_index_mut(at) = Some(value);
                } else if matches!(body.goal, Goal::Choice) {
                    kind = Some(value.0);
                }
            }
            // A computed payload can carry a bound absent from the plan's
            // declared type. Finish that input before checking its consumer.
            None if resume.mode().is_some() => suspended.push((start, body, resume)),
            None => return None,
        }
        // Resume the innermost consumer once all the inputs it queued have finished.
        current = if suspended
            .last()
            .is_some_and(|(at, ..)| *at == checked.pending.len())
        {
            let (_, body, resume) = suspended.pop()?;
            Some((body, resume))
        } else {
            checked.pending.pop().map(|body| (body, Resume::default()))
        };
    }
    kind
}

pub(crate) fn boolean_choice<const COMPONENTS: bool>(
    p: &Plan,
    arm: Option<ArmsId>,
    b: &BindingsRow,
) -> bool {
    choice::<COMPONENTS, 0, false, 1>(p, arm, b, None, false, Expression::Guard) == Some(Bool)
}

pub(crate) fn filter_choice<const COMPONENTS: bool, const ROWS: u8>(
    scope: &DisplayScope<'_>,
    arm: Option<ArmsId>,
    b: &BindingsRow,
) -> bool {
    let check = choice::<COMPONENTS, { crate::GUARD_CALLS }, true, ROWS>;
    check(scope.plan, arm, b, Some(scope), true, Expression::Guard) == Some(String)
}

#[cfg(not(exact_core_no_std))]
pub(crate) fn scalar_choice<const SELECT: u32>(
    p: &Plan,
    arm: Option<ArmsId>,
    b: &BindingsRow,
    calls: bool,
    degrees: bool,
) -> bool {
    let mode = if degrees {
        Expression::Arithmetic
    } else {
        Expression::Guard
    };
    match choice::<true, SELECT, false, 1>(p, arm, b, None, calls, mode) {
        Some(Kind::Number) => true,
        Some(String) => !degrees,
        _ => false,
    }
}

// The domain walk bounds the returned values. Check the stack on every path
// to a decision, including predicates and alternatives inside derives.
fn result<const COMPONENTS: bool, const SELECT: u32, const FILTER: bool, const ROWS: u8>(
    plan: &Plan,
    binding: &BindingsRow,
    Body {
        arm,
        expr,
        goal,
        depth,
        ..
    }: Body,
    checked: &mut Checked<'_>,
    types: &mut Types,
    resume: Option<&mut Resume>,
) -> Option<Operand> {
    let b = &BindingsRow { expr, ..*binding };
    // The domain walk bounds filter alternatives separately from the
    // evaluations nested inside their condition.
    let limit = if FILTER {
        exact_core_eval::MAX_CALL_DEPTH
    } else {
        super::MAX_CHOICE_DEPTH - 1
    };
    if depth > limit {
        return None;
    }
    let rotation = crate::paint::rotates(b);
    let guard_calls = SELECT & crate::GUARD_CALLS != 0 && checked.calls;
    let computed = || FILTER && ROWS == 2;
    let guard = matches!(goal, Goal::Choice | Goal::Input(..));
    // Direct calls use the guard table. A call inside a typed input still
    // lets a call-free condition use arithmetic on the result.
    let code = plan.code_at(b.expr);
    let producer = || computed() && !guard;
    let mode = if !FILTER {
        checked.mode
    } else if producer() {
        Expression::Producer
    } else if let Some(mode) = resume.as_deref().and_then(Resume::mode) {
        mode
    } else if super::Scan::instructions(&code).any(|s| s.op == Op::Call) {
        Expression::TypedGuard
    } else {
        Expression::Arithmetic
    };
    let (expected, mounted) = match goal {
        Goal::Choice | Goal::Payload(_) | Goal::Positions => (None, FILTER),
        Goal::Input(ty, mounted) | Goal::Producer(ty, mounted) => (Some(ty), FILTER && mounted),
    };
    let scope = checked.scope;
    let inputs = scope.and_then(DisplayScope::callers::<COMPONENTS>);
    // Reuse an input only at the same depth, evaluation phase and level of type checking.
    let visit =
        |checked: &mut Checked<'_>, index: usize, depth: usize, mounted: bool, mode: bool| {
            let mode = (u128::from(mounted) << 1) | u128::from(mode);
            let key = ((index as u128) << 64) | ((depth as u128) << 2) | mode;
            checked.seen.get_or_insert_with(key, || None)
        };
    let checked_input = |checked: &mut Checked<'_>, reader, op, id, next, depth| {
        let ty = input_type::<COMPONENTS>(plan, reader, op, id, rotation, mounted)?;
        let slot = op == Op::LoadSlot;
        if slot && (!mounted || plan.slots[id as usize].owner.is_none()) {
            return Some(Declared(ty));
        }
        // A derive that supplies the paint itself still has to obey the
        // guard table. Its typed inputs can use ordinary expressions.
        let in_producer = computed()
            && (!guard || slot || plan.type_(ty).kind != String || !returns_value(&code, next)?);
        let index = id as usize + if slot { plan.derives.len() } else { 0 };
        let lazy = !slot && (!FILTER || plan.derives[index].unsettled);
        let depth = if lazy { depth + 1 } else { 0 };
        let (at, fresh) = visit(checked, index, depth, mounted, in_producer);
        if !fresh {
            return Some(match *checked.seen.by_index(at) {
                Some(value @ (_, Nested(_))) if producer() => Known(value),
                _ => Declared(ty),
            });
        }
        let mut check_value = |arm, expr, at_mount, depth, save| {
            let goal = if in_producer {
                Goal::Producer(ty, at_mount)
            } else {
                Goal::Input(ty, at_mount)
            };
            checked.pending.push(Body {
                arm,
                expr,
                goal,
                depth,
                save,
            });
        };
        if slot {
            let local = &plan.slots[id as usize];
            check_value(local.owner, local.init, true, 0, None);
        } else if let Some(args) = inputs.and_then(|i| i.arguments.get(id.into())) {
            // A placeholder takes its value from each caller, even in hidden arms.
            for &(owner, expr, captured) in args {
                check_value(owner, expr, true, if captured { 0 } else { depth }, None);
            }
        } else {
            let row = &plan.derives[id as usize];
            let mounted = mounted && reads_at_use(plan, row);
            let payload = in_producer && matches!(plan.type_(ty).kind, List | Optional);
            check_value(row.owner, row.body, mounted, depth, payload.then_some(at));
            if payload {
                return Some(Pending);
            }
        }
        Some(Declared(ty))
    };
    // Keep producer checks out of direct readers even when the compiler
    // emits the stack walk as a separate function.
    let expression = if computed() {
        Types::expression::<true>
    } else {
        Types::expression::<false>
    };
    let (result, value) = expression(
        types,
        plan,
        &code,
        mode,
        expected,
        resume,
        |step: Instruction, receiver: Option<Operand>, next| {
            let arg = step.args[0];
            let primitive = |kind| Some(Known((kind, Plain)));
            match step.op {
                Op::LoadSlot | Op::LoadDerive => {
                    checked_input(checked, arm, step.op, arg as u32, next, depth)
                }
                Op::LoadResource
                    if producer() || SELECT & super::VIEWPORT_GUARD != 0 && rotation =>
                {
                    let resource = plan.resources.get(arg as usize)?;
                    if !producer()
                        && (plan.str(resource.source) != "exactViewport"
                            || plan.type_(resource.ty).kind != Record)
                    {
                        return None;
                    }
                    Some(Declared(resource.ty))
                }
                op if producer() && exact_core_eval::reads_resource(op) => primitive(Bool),
                Op::LoadItem | Op::LoadBound | Op::LoadIndex if ROWS != 0 => {
                    let payload = guard_payload::<COMPONENTS, false>;
                    let source = payload(plan, inputs, arm, arg as usize, step.op)?;
                    // The renderer evaluates the subject before entering the row.
                    let subject_depth = if FILTER { 0 } else { depth };
                    let input = |checked: &mut Checked<'_>, op, id| {
                        checked_input(checked, source.arm, op, id, next, subject_depth)
                    };
                    if FILTER {
                        let (owner, expr) = (source.arm, source.subject);
                        let index =
                            plan.derives.len() + plan.slots.len() + source.arms.start as usize;
                        let count = step.op == Op::LoadIndex;
                        let (at, fresh) = visit(checked, index, 0, true, count);
                        if fresh {
                            scope?.available::<COMPONENTS>(owner, expr).then_some(())?;
                            if computed() {
                                let goal = match step.op {
                                    Op::LoadIndex => Goal::Positions,
                                    Op::LoadItem => Goal::Payload(List),
                                    _ => Goal::Payload(Optional),
                                };
                                checked.pending.push(Body {
                                    arm: owner,
                                    expr,
                                    goal,
                                    depth: subject_depth,
                                    save: (!count).then_some(at),
                                });
                                if !count {
                                    return Some(Pending);
                                }
                            } else if count {
                                let id = crate::direct(&plan.code_at(expr), Op::LoadSlot)?;
                                (input(checked, Op::LoadSlot, id)?.kind(plan)? == List)
                                    .then_some(())?;
                            }
                        }
                        if computed() && !count {
                            return checked.seen.by_index(at).map(Known);
                        }
                    }
                    Input::direct_payload(plan, source, step.op, |op, id| input(checked, op, id))
                }
                Op::Call if guard_calls && fits_kind(receiver?, String) => {
                    match super::guard_call(b, step.op, arg)? {
                        Stdlib::Trim => primitive(String),
                        Stdlib::IsEmpty => primitive(Bool),
                        _ => None,
                    }
                }
                _ => None,
            }
        },
    )?;
    let ty = match goal {
        Goal::Choice => return Some((result, value)),
        Goal::Payload(kind) if computed() => {
            (result == kind).then_some(())?;
            return types.element(plan, value);
        }
        Goal::Positions => return (result == List).then_some((List, value)),
        Goal::Producer(ty, _) if computed() => {
            types.assign(plan, (result, value), ty)?;
            return Some((result, value));
        }
        Goal::Input(ty, _) => ty,
        _ => return None,
    };
    let row = plan.type_(ty);
    (row.kind == result).then_some(())?;
    if result == String && !row.fields.is_empty() && value != Typed(ty) {
        // A caller owes the declared enum, even if its slot has no writes.
        (!FILTER).then_some(())?;
        super::binding_closed_values_with::<SELECT>(plan, b, true, |v| {
            v.conforms(plan, ty).then_some(())
        })?;
    }
    Some((result, value))
}

// Selection only needs to know what a successfully settled subject can publish.
// Admission also checks the subject body before trusting its declared type.
#[cfg(not(exact_core_no_std))]
pub(crate) fn frame_kind(p: &Plan, arm: Option<ArmsId>, op: Op, depth: u64) -> Option<Kind> {
    let source = guard_payload::<true, false>(p, None, arm, depth as usize, op)?;
    Input::direct_payload(p, source, op, |op, id| {
        input_type::<true>(p, source.arm, op, id, false, false).map(Declared)
    })?
    .kind(p)
}
