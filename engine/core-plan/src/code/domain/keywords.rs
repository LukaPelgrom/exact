use super::*;
use Opcode::{BindLocal, DropLocal, Jump, JumpIfFalse, JumpIfNone, Pop, StoreSlot, Str, Unwrap};

fn escapes(steps: &[Step], end: u64) -> bool {
    steps.iter().any(|&(_, op, to)| {
        op == Opcode::Return
            || (matches!(
                op,
                Jump | JumpIfFalse | JumpIfNone | Opcode::Filter | Opcode::Map
            ) && to > end)
    })
}

// A jump past the match could supply an unlisted result.
pub(super) fn arms(steps: &[Step], ret: u64) -> Option<(&[Step], Step, Step)> {
    let [ref guard @ .., (decision, JumpIfNone, other), (_, Unwrap, _), (_, BindLocal, _), yes, (_, DropLocal, _), (_, Jump, end), (none, Pop, _), no] =
        *steps
    else {
        return None;
    };
    if other != none || end != ret || escapes(guard, decision) {
        return None;
    }
    Some((guard, yes, no))
}

pub(super) fn matched<'a>(
    p: &Plan,
    steps: &'a [Step],
    ret: u64,
) -> Option<(&'a [Step], [Value; 2])> {
    let (guard, (_, Str, yes), (_, Str, no)) = arms(steps, ret)? else {
        return None;
    };
    Some((guard, [literal(p, Str, yes)?, literal(p, Str, no)?]))
}

pub(super) fn stores(
    p: &Plan,
    b: &BindingsRow,
    slot: SlotsId,
    code: &[u8],
    add: impl FnMut(Value) -> Option<()>,
) -> Option<()> {
    let (steps, _) = decode(code)?;
    let mut values = Vec::new();
    // A jump past an earlier assignment could enter this store with an unknown value.
    for assignment in steps.split_inclusive(|s| s.1 == StoreSlot) {
        if let [rhs @ .., (pc, StoreSlot, id)] = assignment {
            if *id == u64::from(slot.0) {
                branch::<0>(p, b, rhs, *pc, &mut values, &mut BTreeSet::new(), 0)?;
            } else if escapes(rhs, *pc) {
                return None;
            }
        }
    }
    values.into_iter().try_for_each(add)
}
