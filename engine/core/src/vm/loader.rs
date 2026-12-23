//! Little-endian header: magic, version, then byte lengths of constants,
//! node descriptors and instructions. Text constants carry a u32 byte length.
use super::{opcode_operand, CoreFault, MiniPlan, OpcodeTable, Operand, Value};
use alloc::vec::Vec;

pub struct PlanLoader;
impl PlanLoader {
    pub fn load<'a>(bytes: &'a [u8], table: &OpcodeTable) -> Result<MiniPlan<'a>, CoreFault> {
        let mut bytes = bytes;
        if take(&mut bytes, 4)? != b"X3MP" {
            return Err(CoreFault::InvalidPlan);
        }
        let version = word(&mut bytes)?;
        if !matches!(version, 1 | 2) {
            return Err(CoreFault::InvalidPlan);
        }
        let pool_len = word(&mut bytes)? as usize;
        let node_len = word(&mut bytes)? as usize;
        let code_len = word(&mut bytes)? as usize;
        let pool = take(&mut bytes, pool_len)?;
        let nodes = take(&mut bytes, node_len)?;
        let (code, tail) = take(&mut bytes, code_len)?.as_chunks::<5>();
        if (version == 1 && !bytes.is_empty())
            || !tail.is_empty()
            || nodes.iter().any(|kind| *kind != 1)
        {
            return Err(CoreFault::InvalidPlan);
        }
        let mut cursor = pool;
        let mut count = 0;
        while !cursor.is_empty() {
            constant(&mut cursor)?;
            count += 1;
        }
        for insn in code {
            let (op, arg) = instruction(insn);
            let kind = opcode_operand(op).ok_or(CoreFault::InvalidOpcode)?;
            table.handler(op)?;
            let valid = match kind {
                Operand::Zero => arg == 0,
                Operand::Constant => (arg as usize) < count,
                Operand::Node => (arg as usize) < nodes.len(),
                Operand::Target => (arg as usize) < code.len(),
            };
            if !valid {
                return Err(CoreFault::OutOfBounds);
            }
        }
        let layout = if version == 2 {
            super::layout::load(bytes, nodes.len())?
        } else {
            Vec::new()
        };
        let mut constants = Vec::new();
        constants.try_reserve_exact(count)?;
        cursor = pool;
        while !cursor.is_empty() {
            constants.push(constant(&mut cursor)?);
        }
        Ok(MiniPlan {
            constants,
            node_count: nodes.len(),
            layout,
            code,
        })
    }
}
fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8], CoreFault> {
    bytes.split_off(..n).ok_or(CoreFault::InvalidPlan)
}
pub(super) fn word(bytes: &mut &[u8]) -> Result<u32, CoreFault> {
    let (word, rest) = bytes.split_first_chunk().ok_or(CoreFault::InvalidPlan)?;
    *bytes = rest;
    Ok(u32::from_le_bytes(*word))
}
fn constant<'a>(bytes: &mut &'a [u8]) -> Result<Value<'a>, CoreFault> {
    match take(bytes, 1)? {
        [1] => {
            let len = word(bytes)? as usize;
            Ok(Value::Text(
                core::str::from_utf8(take(bytes, len)?).map_err(|_| CoreFault::InvalidPlan)?,
            ))
        }
        [2] => Ok(Value::Int(i64::from_le_bytes(
            take(bytes, 8)?
                .try_into()
                .map_err(|_| CoreFault::InvalidPlan)?,
        ))),
        _ => Err(CoreFault::InvalidPlan),
    }
}
pub(super) fn instruction(&[op, a, b, c, d]: &[u8; 5]) -> (u8, u32) {
    (op, u32::from_le_bytes([a, b, c, d]))
}
