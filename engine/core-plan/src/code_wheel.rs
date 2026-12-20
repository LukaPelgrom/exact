use super::Scan;
use exact_plan::{Opcode, StrId};

/// A wheel veto must be known before AppKit starts native scrolling. A branch
/// before the command requires a decision the host cannot make locally.
pub fn wheel_consumption(plan: &exact_plan::Plan, id: exact_plan::ActionsId) -> Option<bool> {
    let (bytes, _) = plan.read_code_at(plan.action(id).body);
    let mut straight = true;
    for ins in Scan::instructions(&bytes) {
        match ins.op {
            Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Return => {
                straight = false
            }
            Opcode::Command if plan.str(StrId(ins.args[0] as u32)) == "preventDefault" => {
                return straight.then_some(true);
            }
            _ => {}
        }
    }
    Some(false)
}

pub(crate) fn conditional_wheel_veto(
    plan: &exact_plan::Plan,
    host: crate::AdmissionHost,
    key: &str,
) -> bool {
    crate::support::WHEEL_ROWS
        && host == crate::AdmissionHost::AppKit
        && key == "command.preventDefault"
        && plan.handlers.iter().any(|h| {
            h.event == exact_plan::EventKind::Wheel && wheel_consumption(plan, h.action).is_none()
        })
}
