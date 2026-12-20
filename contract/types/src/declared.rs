//! A declared `source`'s parameters, which type the arguments a call passes
//! (LLP 1162.001).

use crate::{checks, Scope, Shapes, Ty};
use contract_syntax::{Expr, File};

/// Record each declared `source`'s parameter types, `None` for one that does
/// not resolve, which lowering refuses.
pub(crate) fn record(file: &File, shapes: &mut Shapes) {
    for decl in &file.sources {
        let params = (decl.params.iter())
            .map(|p| p.ty.as_ref().and_then(|t| shapes.resolve(t).ok()))
            .collect();
        shapes.declared_sources.insert(decl.name.clone(), params);
    }
}

/// The type of `source`'s declared parameter `index` when it accepts `arg`,
/// inferred as `t`. Another argument keeps its own type, which lowering
/// refuses as `type-source-declared`.
pub(crate) fn argument(
    arg: &Expr,
    index: usize,
    source: &str,
    t: &Ty,
    scope: &Scope,
    shapes: &Shapes,
) -> Option<Ty> {
    let declared = shapes.declared_sources.get(source)?.get(index)?.as_ref()?;
    checks::accepts_expr(declared, arg, t, scope, shapes).then(|| declared.clone())
}
