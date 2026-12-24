use super::PlanBuilder;
use crate::generated::*;

impl PlanBuilder {
    /// A record type with named fields in order.
    pub fn record(&mut self, name: &str, fields: &[(&str, TypesId)]) -> TypesId {
        let start = self.plan.fields.len() as u32;
        for (fname, ty) in fields {
            let name = self.str(fname);
            self.plan.fields.push(FieldsRow { name, ty: *ty });
        }
        let name = self.str(name);
        self.push_type(TypesRow {
            kind: TypeKind::Record,
            elem: None,
            fields: FieldsRange {
                start,
                len: fields.len() as u32,
            },
            name,
        })
    }

    /// Add a scalar literal to a field of the record just built.
    #[cfg(exact_field_defaults)]
    pub fn field_default(&mut self, field: FieldsId, kind: TypeKind, text: &str) {
        let literal = self.str(text);
        self.plan.field_defaults.push(FieldDefaultsRow {
            field,
            kind,
            literal,
        });
    }
}
