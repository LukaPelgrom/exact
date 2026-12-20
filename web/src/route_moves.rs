use crate::plan::Plan;
use exact_plan::{Opcode, Stdlib};

fn shortens(f: Stdlib) -> bool {
    use Stdlib::{Back, Go, Open, Reset, Select};
    matches!(f, Back | Go | Open | Select | Reset)
}

pub(crate) fn moves_router(f: Stdlib) -> bool {
    matches!(f, Stdlib::Push | Stdlib::Replace) || shortens(f)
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
    pub(super) depth: bool,
    pub(super) needs_stack: bool,
}

pub(crate) fn operations(plan: &Plan) -> Operations {
    let calls = plan.facts.route_ops.get_or_init(|| {
        let mut ops = Operations::default();
        let router = plan.router.map(|id| u64::from(id.0));
        plan.each_code(&mut |code| {
            let instructions = exact_plan::bytecode::instructions(plan.code(code))
                .flatten()
                .collect::<Vec<_>>();
            let calls = instructions.iter().filter(|op| op.op == Opcode::Call);
            for f in calls.filter_map(|op| Stdlib::from_wire(op.args[0] as u8)) {
                ops.depth |= f == Stdlib::Depth;
                ops.needs_stack |= f == Stdlib::Stack || moves_router(f);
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
    });
    // Development can invoke route operations without an authored call.
    let dev = plan.facts.development;
    Operations {
        back: dev || calls.back,
        replace: dev || calls.replace,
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
    if values.len() != other.len() {
        return None;
    }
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
    let mut stack: Option<Vec<RouterOperand>> = Some(Vec::new());
    let mut destinations = std::collections::BTreeMap::<usize, Vec<RouterOperand>>::new();
    for inst in code {
        if let Some(branch) = destinations.remove(&inst.pc) {
            if let Some(values) = &mut stack {
                merge_router_operands(values, &branch)?;
            } else {
                stack = Some(branch);
            }
        }
        let Some(values) = &mut stack else { continue };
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
        if matches!(inst.op, O::StoreSlot | O::Command | O::CallActionProp | O::Send | O::Refresh | O::MoreResource | O::RetryResource) {
            values.fill(Other);
        }
        if matches!(
            inst.op,
            O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter
        ) {
            let target = id as usize;
            if target <= inst.pc {
                return None;
            }
            match destinations.entry(target) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(values.clone());
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    merge_router_operands(entry.get_mut(), values)?;
                }
            }
        }
        if matches!(inst.op, O::Jump | O::Map | O::Filter | O::Return) {
            stack = None;
        }
    }
    Some(())
}
