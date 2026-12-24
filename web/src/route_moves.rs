use crate::plan::Plan;
use exact_plan::{Opcode, Stdlib};

fn shortens(f: Stdlib) -> bool {
    use Stdlib::{Back, Go, Open, Reset, Select};
    matches!(f, Back | Go | Open | Select | Reset)
}

pub(crate) fn moves_router(f: Stdlib) -> bool {
    matches!(f, Stdlib::Push | Stdlib::Replace) || shortens(f)
}

pub(super) fn statement(op: Opcode) -> bool {
    use Opcode::*;
    matches!(
        op,
        StoreSlot | Command | CallActionProp | Send | Refresh | MoreResource | RetryResource
    )
}

#[derive(Default)]
pub(crate) struct Operations {
    pub(super) back: bool,
    pub(super) replace: bool,
    pub(super) select: bool,
    pub(crate) reset: bool,
    pub(super) shorten: bool,
    pub(super) saved: bool,
    pub(super) store: bool,
}

// A running session supports the declared navigation verbs. Its activation
// and the fixed document's stack bindings depend on active::reached.
fn declared<'a>(plan: &'a Plan) -> &'a Operations {
    plan.facts.route_ops.get_or_init(|| {
        let mut ops = Operations::default();
        let router = plan.router.map(|id| u64::from(id.0));
        plan.each_code(&mut |code| {
            let instructions = exact_plan::bytecode::instructions(plan.code(code))
                .flatten()
                .collect::<Vec<_>>();
            let calls = instructions.iter().filter(|op| op.op == Opcode::Call);
            for f in calls.filter_map(|op| Stdlib::from_wire(op.args[0] as u8)) {
                ops.back |= f == Stdlib::Back;
                ops.replace |= f == Stdlib::Replace;
                ops.select |= f == Stdlib::Select;
                ops.reset |= f == Stdlib::Reset;
                ops.shorten |= shortens(f);
            }
            if let Some(router) = router.filter(|router| {
                instructions
                    .iter()
                    .any(|op| op.op == Opcode::StoreSlot && op.args[0] == *router)
            }) {
                ops.store = true;
                ops.shorten |=
                    !ops.shorten && stores_live(plan, &instructions, router, false).is_none();
                ops.saved |= !ops.saved && stores_live(plan, &instructions, router, true).is_none();
            }
        });
        ops
    })
}

pub(crate) fn back_or_select(plan: &Plan) -> bool {
    if plan.router.is_none() || !crate::active::reached(plan).moves {
        return false;
    }
    let calls = declared(plan);
    calls.back || calls.select || calls.reset
}

pub(crate) fn operations(plan: &Plan) -> Operations {
    let calls = declared(plan);
    // Development can invoke route operations without an authored call.
    let dev = plan.facts.development;
    Operations {
        back: dev || calls.back,
        replace: dev
            || calls.replace
            || plan.route_hold_slot().is_some()
            || crate::route_window::enabled(plan),
        select: dev || calls.select,
        reset: dev || calls.reset,
        ..*calls
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouterOperand {
    Other,
    Live,
    LiveMove,
}

fn merge_router_operands(values: &mut [RouterOperand], other: &[RouterOperand]) -> Option<()> {
    (values.len() == other.len()).then_some(())?;
    for (value, other) in values.iter_mut().zip(other) {
        if value != other {
            *value = RouterOperand::Other;
        }
    }
    Some(())
}

// Track only the origin of the router argument and statically join alternatives.
#[rustfmt::skip]
pub(super) fn stores_live(
    plan: &Plan,
    code: &[exact_plan::bytecode::Instruction],
    router: u64,
    allow_shrinking: bool,
) -> Option<()> {
    use RouterOperand::*;
    use exact_plan::Opcode as O;
    let join = |values: &mut Vec<_>, incoming: Vec<_>| merge_router_operands(values, &incoming);
    super::forward(code.iter().copied().map(Some), join, |values, inst| {
        let id = inst.args[0];
        let (pop, produces) = plan.stack_effect(inst)?;
        let first = values.len().checked_sub(pop)?;
        let push = match inst.op {
            O::Call => {
                let f = Stdlib::from_wire(id as u8)?;
                let direct = values.get(first) == Some(&Live)
                    && moves_router(f)
                    && (allow_shrinking || !shortens(f));
                Some(if direct { LiveMove } else { Other })
            }
            O::LoadSlot if id == router => Some(Live),
            _ => produces.then_some(Other),
        };
        if inst.op == O::StoreSlot
            && id == router
            && values.last() != Some(&LiveMove)
            && !(allow_shrinking && values.last() == Some(&Live))
        {
            return None;
        }
        values.truncate(first);
        values.extend(push);
        if statement(inst.op) {
            values.fill(Other);
        }
        Some(())
    })?;
    Some(())
}
