use super::*;

impl Plan {
    /// Text fields in the value published by resource and mutation failures.
    pub const FAILURE_FIELDS: [&str; 3] = ["code", "message", "reason"];

    /// Whether the declared type matches every field of the built-in failure record.
    pub fn is_failure_record(&self, id: TypesId) -> bool {
        let failure = self.type_(id);
        self.failure_shape(failure, true) && self.str(failure.name) == "Failure"
    }

    fn failure_shape(&self, ty: &TypesRow, require_plain_text: bool) -> bool {
        ty.kind == TypeKind::Record
            && ty.fields.len as usize == Self::FAILURE_FIELDS.len()
            && ty
                .fields
                .iter()
                .zip(Self::FAILURE_FIELDS)
                .all(|(id, name)| {
                    let field = self.field(id);
                    let ty = self.type_(field.ty);
                    self.str(field.name) == name
                        && ty.kind == TypeKind::String
                        && (!require_plain_text || ty.fields.is_empty())
                })
    }

    /// The private action for an accepted failure (LLP 1172.013 E11).
    pub fn failure_action(&self, index: usize) -> Option<ActionsId> {
        self.mutation_failures
            .binary_search_by_key(&index, |row| row.mutation.0 as usize)
            .ok()
            .map(|i| self.mutation_failures[i].action)
    }

    pub(crate) fn validate_mutation_failures(&self) -> Result<(), PlanError> {
        let mut previous = None;
        for (i, row) in self.mutation_failures.iter().enumerate() {
            let bad = |field| PlanError::BadReference {
                table: "mutation_failures",
                row: i as u32,
                field,
            };
            if previous.is_some_and(|id| id >= row.mutation.0) {
                return Err(bad("mutation"));
            }
            previous = Some(row.mutation.0);
            let params = self.action(row.action).params;
            if params.len != 1 {
                return Err(bad("action"));
            }
            let ty = self.type_(self.param(ParamsId(params.start)).ty);
            if !self.failure_shape(ty, false) {
                return Err(bad("action"));
            }
        }
        Ok(())
    }
}
