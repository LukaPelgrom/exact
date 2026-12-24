//! Wires carry the scalar spelling. An optional field wraps a supplied scalar in some.
use crate::{FieldDefaultsRow, FieldsId, Plan, PlanError, TypeKind, Value};

impl Plan {
    /// Products without the extension carry no table or decoder.
    #[inline]
    pub fn declared_defaults(&self) -> &[FieldDefaultsRow] {
        #[cfg(exact_field_defaults)]
        {
            &self.field_defaults
        }
        #[cfg(not(exact_field_defaults))]
        {
            &[]
        }
    }

    /// The declaration attached to a record field, in the sparse table.
    #[inline]
    pub fn default_for(&self, field: FieldsId) -> Option<&FieldDefaultsRow> {
        let defaults = self.declared_defaults();
        let i = defaults
            .binary_search_by_key(&field.0, |row| row.field.0)
            .ok()?;
        Some(&defaults[i])
    }

    /// Resolve a declaration against its field type, including optionality.
    pub fn default_value(&self, row: &FieldDefaultsRow) -> Option<Value> {
        let field = self.fields.get(row.field.0 as usize)?;
        let ty = self.types.get(field.ty.0 as usize)?;
        let optional = ty.kind == TypeKind::Option;
        let scalar = if optional {
            self.types.get(ty.elem?.0 as usize)?
        } else {
            ty
        };
        if row.kind != scalar.kind || !scalar.fields.is_empty() {
            return None;
        }
        let text = self.strings.get(row.literal.0 as usize)?;
        let value = match row.kind {
            TypeKind::Bool => Value::Bool(text.parse().ok()?),
            TypeKind::Number => {
                let unsigned = text.strip_prefix('-').unwrap_or(text);
                if !unsigned.as_bytes().first()?.is_ascii_digit()
                    || unsigned.starts_with('0')
                        && unsigned.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
                {
                    return None;
                }
                Value::Number(exact_num::css_f64(text)?)
            }
            TypeKind::String => Value::str(text),
            _ => return None,
        };
        Some(if optional { Value::some(value) } else { value })
    }

    pub(crate) fn validate_field_defaults(&self) -> Result<(), PlanError> {
        let mut previous = None;
        for (i, row) in self.declared_defaults().iter().enumerate() {
            if previous.is_some_and(|id| id >= row.field.0) || self.default_value(row).is_none() {
                return Err(PlanError::BadReference {
                    table: "field_defaults",
                    row: i as u32,
                    field: "literal",
                });
            }
            previous = Some(row.field.0);
        }
        Ok(())
    }
}
