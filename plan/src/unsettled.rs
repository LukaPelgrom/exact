use crate::{DerivesRow, Opcode, Operand, Plan, PlanError};

impl Plan {
    /// The body and owner behind an at-read derive load; settled loads stay values.
    /// Static readers use this accessor before interpreting a load as an opaque value.
    pub fn unsettled_body(&self, index: u32) -> Option<&DerivesRow> {
        self.derives.get(index as usize).filter(|row| row.unsettled)
    }

    /// Follow a body consisting of one at-read load. Shape readers receive
    /// the resolved body and its owner; inner loads remain explicit.
    pub fn read_code<'a>(
        &'a self,
        mut code: &'a [u8],
    ) -> (&'a [u8], Option<Option<crate::ArmsId>>) {
        let mut owner = None;
        for _ in 0..64 {
            let Some(row) = self.executable_alias(code) else {
                break;
            };
            code = self.code(row.body);
            owner = Some(row.owner);
        }
        (code, owner)
    }

    /// Follow a body consisting of one at-read load without materializing a paged pool.
    pub fn read_code_at(
        &self,
        code: crate::Code,
    ) -> (crate::CodeSlice<'_>, Option<Option<crate::ArmsId>>) {
        let mut slice = self.code_at(code);
        let mut owner = None;
        for _ in 0..64 {
            let Some(row) = self.executable_alias(&slice) else {
                break;
            };
            slice = self.code_at(row.body);
            owner = Some(row.owner);
        }
        (slice, owner)
    }

    fn executable_alias(&self, code: &[u8]) -> Option<&DerivesRow> {
        let [op, a, b, c, d, ret] = code else {
            return None;
        };
        (*op == Opcode::LoadDerive as u8 && *ret == Opcode::Return as u8)
            .then(|| self.unsettled_body(u32::from_le_bytes([*a, *b, *c, *d])))?
    }

    /// Resolve an executable alias in the frames its owner can read.
    pub fn read_code_in<'a, 'f, T>(
        &'a self,
        code: &'a [u8],
        frames: &'f [T],
        region: impl Fn(&T) -> Option<u32>,
    ) -> Option<(&'a [u8], &'f [T])> {
        let mut code = code;
        let mut frames = frames;
        let mut calls = 0;
        while let Some(row) = self.executable_alias(code) {
            calls += 1;
            if calls > 64 {
                return None;
            }
            frames = self.owner_frames(frames, row.owner, &region)?;
            code = self.code(row.body);
        }
        Some((code, frames))
    }

    /// The lexical frame prefix available to an executable row, in the VM
    /// and in static projections. A root row reads no instance frames.
    pub fn owner_frames<'f, T>(
        &self,
        frames: &'f [T],
        owner: Option<crate::ArmsId>,
        region: impl Fn(&T) -> Option<u32>,
    ) -> Option<&'f [T]> {
        let end = match owner {
            None => 0,
            Some(owner) => {
                let target = self.arm(owner).region.0;
                frames.iter().rposition(|f| region(f) == Some(target))? + 1
            }
        };
        Some(&frames[..end])
    }

    /// Frames removed when a reader calls a row owned by an enclosing arm.
    /// `None` means that owner is outside the reader's lexical scope.
    pub fn frame_cut(
        &self,
        mut reader: Option<crate::ArmsId>,
        owner: Option<crate::ArmsId>,
    ) -> Option<u32> {
        let mut cut = 0;
        while reader != owner {
            reader = self.region(self.arm(reader?).region).arm;
            cut += 1;
        }
        Some(cut)
    }

    pub(crate) fn validate_unsettled_in(
        &self,
        code: &mut crate::code_pool::CodeReader<'_>,
    ) -> Result<(), PlanError> {
        for (i, row) in self.derives.iter().enumerate() {
            if !row.unsettled {
                if row.owner.is_some() {
                    return Err(PlanError::BadReference {
                        table: "derives",
                        row: i as u32,
                        field: "owner",
                    });
                }
                continue;
            }
            let bytes = code.get(row.body).expect("validated derive range");
            let mut reader = crate::bytes::Reader::new(&bytes);
            while !reader.is_empty() {
                let op = Opcode::from_wire(reader.u8()?).expect("validated opcode");
                if op == Opcode::LoadDerive {
                    let n = reader.u32()?;
                    if self.unsettled_body(n).is_some() && n as usize >= i {
                        return Err(PlanError::DeriveOrder {
                            row: i as u32,
                            dependency: n,
                        });
                    }
                    continue;
                }
                for operand in op.operands() {
                    reader.bytes(operand_width(operand))?;
                }
            }
        }
        Ok(())
    }
}

#[inline]
fn operand_width(operand: &Operand) -> usize {
    match operand {
        Operand::U8 | Operand::Enum(_) => 1,
        Operand::U16 => 2,
        Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
        Operand::F64 => 8,
    }
}

// Stop before the first derive so a straight-line literal needs no work stack.
#[inline]
fn skip_literals(mut code: &[u8]) -> Option<&[u8]> {
    while let Some((&byte, tail)) = code.split_first() {
        let op = Opcode::from_wire(byte)?;
        match op {
            Opcode::LoadDerive => break,
            Opcode::Number
            | Opcode::Bool
            | Opcode::Str
            | Opcode::None
            | Opcode::Unit
            | Opcode::Some
            | Opcode::Return => {}
            _ => return None,
        }
        code = match op.operands() {
            [] => tail,
            [operand] => tail.get(operand_width(operand)..)?,
            _ => return None,
        };
    }
    Some(code)
}

/// Whether the body only pushes literals, including through at-read derives
/// (LLP 1035.002 D5). Truncated operands and unknown opcodes fail this check.
#[inline]
pub fn is_literal(plan: &Plan, code: &[u8]) -> bool {
    skip_literals(code).is_some_and(|tail| tail.is_empty() || is_literal_with_derives(plan, tail))
}

#[cold]
fn is_literal_with_derives(plan: &Plan, first: &[u8]) -> bool {
    let mut bodies = crate::bytes::SmallStack::<crate::Code, 8>::default();
    let mut seen = crate::bytes::SmallSet::<u32, 8>::default();
    let mut body = crate::CodeSlice::borrowed(first);
    loop {
        let mut tail = &body[..];
        loop {
            let Some(rest) = skip_literals(tail) else {
                return false;
            };
            if rest.is_empty() {
                break;
            }
            let [_, a, b, c, d, next @ ..] = rest else {
                return false;
            };
            let id = u32::from_le_bytes([*a, *b, *c, *d]);
            let Some(row) = plan.unsettled_body(id) else {
                return false;
            };
            if seen.insert(id) {
                bodies.push(row.body);
            }
            tail = next;
        }
        let Some(next) = bodies.pop() else {
            return true;
        };
        body = plan.code_at(next);
    }
}

#[cfg(test)]
mod tests {
    use crate::{asm::Asm, builder::PlanBuilder, DerivesId, PlanError, TypeKind, Value};

    #[test]
    fn static_alias_read_stops_at_the_runtime_call_depth() {
        use crate::Opcode;
        let mut b = PlanBuilder::new(0, 1);
        let ty = b.primitive(TypeKind::Number);
        let body = b.constant(&Value::Number(1.0));
        let mut row = b.derive("base", ty, body);
        b.set_derive_unsettled(row, None);
        for _ in 1..65 {
            let mut a = Asm::default();
            a.load_derive(row);
            let body = b.code(a);
            row = b.derive("alias", ty, body);
            b.set_derive_unsettled(row, None);
        }
        let mut a = Asm::default();
        a.load_derive(row);
        let reader = b.code(a);
        let p = b.finish().unwrap();
        let (code, _) = p.read_code(p.code(reader));
        assert_eq!(code[0], Opcode::LoadDerive as u8);
        assert!(p
            .read_code_in(p.code(reader), &[] as &[u32], |f| Some(*f))
            .is_none());
        let (code, _) = p.read_code(code);
        assert_eq!(code[0], Opcode::Number as u8);
    }

    #[test]
    fn executable_rows_refuse_self_and_forward_calls() {
        for dependency in [0, 1] {
            let mut b = PlanBuilder::new(0, 1);
            let ty = b.primitive(TypeKind::Number);
            let mut a = Asm::default();
            a.load_derive(DerivesId(dependency));
            let code = b.code(a);
            let first = b.derive("first", ty, code);
            b.set_derive_unsettled(first, None);
            let code = b.constant(&Value::Number(1.0));
            let second = b.derive("second", ty, code);
            b.set_derive_unsettled(second, None);
            assert!(matches!(
                b.finish(),
                Err(PlanError::DeriveOrder { row: 0, .. })
            ));
        }
    }
}
