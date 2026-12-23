use super::{loader, MiniPlan, OpcodeTable, Value, VmBudget};
use crate::{CoreFault, SlotId};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub(super) enum Operand {
    Zero,
    Constant,
    Node,
    Target,
}
// Declaration order is the version 1 wire opcode. Each link root references only its handlers.
macro_rules! opcodes {
    (text [$($op:ident: $operand:ident),*], arithmetic [$($extra:ident: $arg:ident),*]) => {
        pub(super) fn opcode_operand(code: u8) -> Option<Operand> {
            const OPERANDS: &[Operand] = &[$(Operand::$operand,)* $(Operand::$arg,)*];
            OPERANDS.get(usize::from(code)).copied()
        }

        pub const fn text_opcode_table() -> OpcodeTable {
            OpcodeTable(&[$($op,)*])
        }

        pub const fn arithmetic_opcode_table() -> OpcodeTable {
            OpcodeTable(&[$($op,)* $($extra,)*])
        }
    };
}

opcodes! {
    text [push_constant: Constant, emit_text: Node],
    arithmetic [divide: Zero, call: Target, return_from_call: Zero]
}

pub struct VmFrame<'a> {
    plan: &'a MiniPlan<'a>,
    stack: Vec<Value<'a>>,
    calls: Vec<usize>,
    pc: usize,
    budget: VmBudget,
    emit: &'a mut dyn FnMut(u32, &str) -> Result<SlotId, CoreFault>,
}
impl<'a> VmFrame<'a> {
    fn pop(&mut self) -> Result<Value<'a>, CoreFault> {
        self.stack.pop().ok_or(CoreFault::StackUnderflow)
    }
    fn integer(&mut self) -> Result<i64, CoreFault> {
        match self.pop()? {
            Value::Int(v) => Ok(v),
            _ => Err(CoreFault::TypeMismatch),
        }
    }
}
impl MiniPlan<'_> {
    #[inline]
    pub(crate) fn execute_nodes(
        &self,
        table: &OpcodeTable,
        budget: VmBudget,
        emit: &mut dyn FnMut(u32, &str) -> Result<SlotId, CoreFault>,
    ) -> Result<(), CoreFault> {
        let mut frame = VmFrame {
            plan: self,
            stack: Vec::new(),
            calls: Vec::new(),
            pc: 0,
            budget,
            emit,
        };
        while let Some(insn) = self.code.get(frame.pc) {
            frame.budget.steps = frame
                .budget
                .steps
                .checked_sub(1)
                .ok_or(CoreFault::StepBudgetExceeded)?;
            let (op, operand) = loader::instruction(insn);
            frame.pc += 1;
            table.handler(op)?(&mut frame, operand)?;
        }
        if !frame.calls.is_empty() {
            return Err(CoreFault::OutOfBounds);
        }
        Ok(())
    }
}
fn push_constant(frame: &mut VmFrame<'_>, arg: u32) -> Result<(), CoreFault> {
    let value = *frame
        .plan
        .constants
        .get(arg as usize)
        .ok_or(CoreFault::OutOfBounds)?;
    if frame.stack.len() >= frame.budget.stack {
        return Err(CoreFault::AllocationRefused);
    }
    frame.stack.try_reserve(1)?;
    frame.stack.push(value);
    Ok(())
}
fn emit_text(frame: &mut VmFrame<'_>, arg: u32) -> Result<(), CoreFault> {
    let Value::Text(text) = frame.pop()? else {
        return Err(CoreFault::TypeMismatch);
    };
    (frame.emit)(arg, text).map(drop)
}
fn divide(frame: &mut VmFrame<'_>, _: u32) -> Result<(), CoreFault> {
    let rhs = frame.integer()?;
    let lhs = frame.integer()?;
    let result = super::checked_divide(lhs, rhs)?;
    frame.stack.push(Value::Int(result));
    Ok(())
}
fn call(frame: &mut VmFrame<'_>, arg: u32) -> Result<(), CoreFault> {
    if frame.calls.len() >= frame.budget.depth {
        return Err(CoreFault::DepthBudgetExceeded);
    }
    frame.calls.try_reserve(1)?;
    frame.calls.push(frame.pc);
    frame.pc = arg as usize;
    Ok(())
}
fn return_from_call(frame: &mut VmFrame<'_>, _: u32) -> Result<(), CoreFault> {
    frame.pc = frame.calls.pop().ok_or(CoreFault::StackUnderflow)?;
    Ok(())
}
