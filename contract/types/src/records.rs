//! Record constructors and updates (LLP 1249 D2). After normalization fills
//! declared defaults, a constructor must supply each field exactly once.
//! A postfix update copies the fields it leaves out from its base.

use super::{checks, err, infer, Scope, Shapes, Ty, TypeError};
use contract_syntax::{Expr, Span};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[cfg(test)]
std::thread_local! {
    /// Field-name comparisons and index probes performed during record field checks and lookups.
    static RECORD_FIELD_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_field_work(steps: usize) {
    RECORD_FIELD_WORK.with(|count| count.set(count.get() + steps));
}

/// Lazily built `field_name -> position` cache per shape, keyed by shape name
/// and validated against the shape's current field count so test-only mutations
/// to `Shapes::map` never observe a stale index.
#[derive(Debug, Default)]
pub(crate) struct ShapeFieldIndexes {
    by_shape: HashMap<String, (usize, Arc<HashMap<String, usize>>)>,
}

const INDEXED_SHAPE_FIELDS: usize = 16;

fn field_index(
    shapes: &Shapes,
    shape: &str,
    fields: &[(String, Ty)],
) -> Arc<HashMap<String, usize>> {
    if let Ok(mut guard) = shapes.field_indexes.lock() {
        if let Some((len, index)) = guard.by_shape.get(shape) {
            if *len == fields.len() {
                return Arc::clone(index);
            }
        }
        let mut built = HashMap::with_capacity(fields.len());
        for (i, (name, _)) in fields.iter().enumerate() {
            built.entry(name.clone()).or_insert(i);
        }
        #[cfg(test)]
        count_field_work(fields.len());
        let arc = Arc::new(built);
        guard
            .by_shape
            .insert(shape.to_owned(), (fields.len(), Arc::clone(&arc)));
        return arc;
    }
    let mut built = HashMap::with_capacity(fields.len());
    for (i, (name, _)) in fields.iter().enumerate() {
        built.entry(name.clone()).or_insert(i);
    }
    #[cfg(test)]
    count_field_work(fields.len());
    Arc::new(built)
}

/// Resolve a field's position and borrowed type in `shape`.
pub(crate) fn field<'a>(shapes: &'a Shapes, shape: &str, name: &str) -> Option<(usize, &'a Ty)> {
    let fields = shapes.map.get(shape)?;
    if fields.len() < INDEXED_SHAPE_FIELDS {
        for (i, (n, ty)) in fields.iter().enumerate() {
            #[cfg(test)]
            count_field_work(1);
            if n == name {
                return Some((i, ty));
            }
        }
        return None;
    }
    let index = field_index(shapes, shape, fields);
    #[cfg(test)]
    count_field_work(1);
    let &i = index.get(name)?;
    fields.get(i).map(|(_, ty)| (i, ty))
}

/// Compiler records that follow the same construction and update rules as
/// app records (LLP 1249 D2). A `Picked` value carries metadata only.
pub const COMPILER_RECORDS: &[&str] = &[
    "MediaMetadata",
    "TextDecorations",
    "TextDecorationSpan",
    "AtomFace",
    "DOMRect",
    "Picked",
];

/// Whether this shape has a constructor and supports record updates.
pub fn is_record_call(name: &str, shapes: &Shapes) -> bool {
    (shapes.declared.contains(name) || COMPILER_RECORDS.contains(&name))
        && !shapes.fns.contains_key(name)
}

/// Whether this call resolves to the constructor in its lexical scope. A
/// binding of the name takes a call without arguments, and a positional call
/// beside a compiler record.
pub fn builds_record(
    name: &str,
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> bool {
    is_record_call(name, shapes)
        && (!args.is_empty() && constructs(name, args, shapes)
            || scope.call_binding(name, span, shapes).is_none())
}

/// Declared shapes own their names. Compiler records require named fields,
/// so a positional call can still bind an action with the same name.
pub fn constructs(name: &str, args: &[Expr], shapes: &Shapes) -> bool {
    is_record_call(name, shapes)
        && (shapes.declared.contains(name) || matches!(args.first(), Some(Expr::NamedArg(..))))
}

/// How each `base with { ... }` resolved its nominal shape, by its span
/// (`LLP 1249` D2): consumers without a full expression type environment
/// (`contract lean` and `RefinementChecker`) query [`Shapes::record_update_shape`];
/// lowering compiles `base` directly and reads its returned [`Ty::Record`].
#[derive(Debug, Default)]
pub(crate) struct RecordUpdateShapes {
    by_span: BTreeMap<Span, String>,
}

impl Shapes {
    /// The nominal shape resolved for a `base with { ... }` expression at `span`.
    pub fn record_update_shape(&self, span: Span) -> Option<String> {
        self.record_updates
            .lock()
            .ok()
            .and_then(|map| map.by_span.get(&span).cloned())
    }
}

/// The base a copy starts from (the one positional argument), if any.
pub fn base(args: &[Expr]) -> Option<&Expr> {
    args.first().filter(|a| !matches!(a, Expr::NamedArg(..)))
}

/// Type `base with { field: expr, ... }` (`LLP 1249` D2): `base` must have a
/// buildable record shape, and every named field must exist on that shape once
/// with a value of its declared type.
pub(crate) fn infer_record_update(
    base_expr: &Expr,
    fields: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    let base_ty = infer(base_expr, scope, shapes)?;
    if base_ty == Ty::Unknown {
        return Ok(Ty::Unknown);
    }
    let Ty::Record(shape) = base_ty else {
        return err(
            "type-record-base",
            format!("`with {{ … }}` updates a record value, given `{base_ty}`"),
            base_expr.span(),
        );
    };
    if !is_record_call(&shape, shapes) {
        return err(
            "type-record-base",
            format!(
                "`{shape}` is a compiler-owned record and cannot be updated with `with {{ … }}`"
            ),
            base_expr.span(),
        );
    }
    if let Ok(mut guard) = shapes.record_updates.lock() {
        if let Some(prev) = guard.by_span.get(&span) {
            if prev != &shape {
                return err(
                    "type-record-base",
                    format!(
                        "`with {{ … }}` updates `{prev}` in one use and `{shape}` in another: declare the prop's type"
                    ),
                    span,
                );
            }
        } else {
            guard.by_span.insert(span, shape.clone());
        }
    }
    check_named_fields(&shape, fields, scope, shapes, Fields::Update)?;
    Ok(Ty::Record(shape))
}

/// Type `shape(args)`: the shape, once every field is named exactly once
/// with a value of its type.
pub(crate) fn infer_record(
    shape: &str,
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    infer_fields(shape, args, span, scope, shapes, Fields::Record)
}

#[derive(Clone, Copy)]
pub(crate) enum Fields<'a> {
    Record,
    Update,
    Add(&'a str),
    Put,
    /// `set`'s named fields: any subset of the fields other than this key.
    Set(&'a str),
}

pub(crate) fn infer_fields(
    shape: &str,
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
    mode: Fields<'_>,
) -> Result<Ty, TypeError> {
    let base = base(args);
    if let Some(stray) = args
        .iter()
        .skip(usize::from(base.is_some()))
        .find(|a| !matches!(a, Expr::NamedArg(..)))
    {
        return err(
            "type-record-base",
            format!("`{shape}(…)` takes only `field=value` arguments"),
            stray.span(),
        );
    }
    if let (Fields::Record, Some(base)) = (mode, base) {
        let ty = infer(base, scope, shapes)?;
        if !matches!(&ty, Ty::Record(name) if name == shape) {
            return err(
                "type-record-base",
                format!("copying `{shape}` requires a base of type `{shape}`, given `{ty}`"),
                base.span(),
            );
        }
        check_named_fields(shape, &args[1..], scope, shapes, Fields::Update)?;
        return err(
            "type-legacy-record-copy",
            format!(
                "`{shape}(base, …)` was retired in Contract Slate (LLP 1249): write `base with {{ field: value, … }}` (or `base` directly when updating no fields)"
            ),
            span,
        );
    }
    let given = check_named_fields(shape, args, scope, shapes, mode)?;
    if base.is_none() && !matches!(mode, Fields::Set(_) | Fields::Update) {
        let mut missing = Vec::new();
        let mut optional = matches!(mode, Fields::Record);
        for ((name, ty), present) in shapes.map[shape].iter().zip(given) {
            if !present && !matches!(mode, Fields::Add(key) if key == name) {
                missing.push(name.as_str());
                optional &= matches!(ty, Ty::Option(_));
            }
        }
        if !missing.is_empty() {
            let fields = format!("`{}`", missing.join("`, `"));
            let message = if optional {
                let args = missing.join("=none, ");
                format!("`{shape}(…)` is missing {fields}. For unknown values, add `{args}=none`.")
            } else if matches!(mode, Fields::Record) {
                format!(
                    "{} {} missing from `{shape}(…)`. Supply fields with no declared default or use `base with {{ field: value }}` to copy the rest from `base`",
                    fields,
                    if missing.len() == 1 { "is" } else { "are" }
                )
            } else {
                format!("supply {fields} in the `{shape}(…)` constructor")
            };
            return err("type-record-missing", message, span);
        }
    }
    Ok(Ty::Record(shape.to_owned()))
}

fn check_named_fields(
    shape: &str,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    mode: Fields<'_>,
) -> Result<Vec<bool>, TypeError> {
    let generated_key = match mode {
        Fields::Add(key) => Some(key),
        _ => None,
    };
    let fields = &shapes.map[shape];
    let list = || {
        fields
            .iter()
            .map(|(f, _)| f.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let call = match mode {
        Fields::Set(_) => "set(…)",
        Fields::Update => "with { … }",
        _ => "",
    };
    let index = (fields.len() >= INDEXED_SHAPE_FIELDS).then(|| field_index(shapes, shape, fields));
    let mut given = vec![false; fields.len()];
    for arg in args {
        let Expr::NamedArg(name, value, at) = arg else {
            continue;
        };
        if generated_key == Some(name) {
            return err(
                "type-write-add-key",
                format!(
                    "`add` generates `{name}`; omit it from `{shape}(…)` or use `put` with the key"
                ),
                *at,
            );
        }
        if matches!(mode, Fields::Set(key) if key == name) {
            return err(
                "type-write-key-change",
                format!("`set` cannot change the key `{name}`; `remove` the row and write it again with `add` or `put`"),
                *at,
            );
        }
        let found = if let Some(index) = &index {
            #[cfg(test)]
            count_field_work(1);
            index
                .get(name.as_str())
                .copied()
                .and_then(|i| fields.get(i).map(|(_, ty)| (i, ty)))
        } else {
            let mut hit = None;
            for (i, (n, ty)) in fields.iter().enumerate() {
                #[cfg(test)]
                count_field_work(1);
                if n == name {
                    hit = Some((i, ty));
                    break;
                }
            }
            hit
        };
        let Some((pos, want)) = found else {
            return err(
                "type-record-unknown-field",
                format!("`{shape}` has no field `{name}`; its fields are {}", list()),
                *at,
            );
        };
        if given[pos] {
            let where_in = if call.is_empty() {
                format!("`{shape}(…)`")
            } else {
                format!("`{call}`")
            };
            return err(
                "type-record-duplicate",
                format!("`{name}` is given twice in {where_in}"),
                *at,
            );
        }
        given[pos] = true;
        let t = infer(value, scope, shapes)?;
        if !checks::accepts_expr(want, value, &t, scope, shapes) {
            return err(
                "type-argument",
                format!("field `{name}` of `{shape}` is `{want}`, given `{t}`"),
                value.span(),
            );
        }
    }
    Ok(given)
}

/// A mismatch between differently named shapes with identical fields must explain that
/// shape identity is its name. The edit keeps the shape a `use` brings, which is the
/// one already shared.
pub(crate) fn nominal(e: &mut TypeError, shapes: &Shapes, file: &contract_syntax::File) {
    let mut named: Vec<&str> = Vec::new();
    // The odd pieces are inside backticks.
    for quoted in e.message.split('`').skip(1).step_by(2) {
        let words = quoted.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
        for w in words.filter(|w| shapes.declared.contains(*w)) {
            if !named.contains(&w) {
                named.push(w);
            }
        }
    }
    let fields = |name: &str| {
        let mut f = shapes.map.get(name).cloned().unwrap_or_default();
        f.sort_by(|a, b| a.0.cmp(&b.0));
        f
    };
    let pair = named.iter().enumerate().find_map(|(i, a)| {
        named[i + 1..]
            .iter()
            .find(|b| fields(a) == fields(b))
            .map(|b| (*a, *b))
    });
    let Some((a, b)) = pair else {
        return;
    };
    // Whether a shape is declared in the refused line's file; the loader
    // has merged the used files' declarations by now, each with its span.
    let here = |name: &str| {
        file.shapes
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.span.source_id == e.span.source_id)
    };
    let edit = match (here(a), here(b)) {
        (Some(false), Some(true)) => format!("write `{a}` for `{b}`, naming `{a}` in the `use` of the file that declares it, and delete `shape {b}`"),
        (Some(true), Some(false)) => format!("write `{b}` for `{a}`, naming `{b}` in the `use` of the file that declares it, and delete `shape {a}`"),
        _ => "declare it once, in a file both use, and `use` it in the other".to_string(),
    };
    e.message.push_str(&format!(
        "; `{a}` and `{b}` have the same fields, but a shape matches only itself, by name: {edit}"
    ));
}

#[cfg(test)]
mod tests {
    use super::RECORD_FIELD_WORK;
    use std::fmt::Write as _;

    #[test]
    fn nested_arguments_do_not_multiply_field_lookups() {
        let members = r#"enum<"a", "b">"#;
        let calls = r#"some([X].append("a").slice(0))"#;
        for (ty, literal, bound, input) in [
            ("number", "0", "", "some([X, 0])"),
            (members, r#""a""#, "", r#"some([X, "a"])"#),
            (members, r#""a""#, "", calls),
            (members, r#""a""#, "2", calls),
            (
                members,
                r#""a""#,
                "2",
                r#"first([sortBy([X, "a"], x => x, "desc")])"#,
            ),
        ] {
            let arg = (0..6).fold(String::from("r.value"), |x, _| {
                format!("read({})", input.replace('X', &x))
            });
            let src = format!("type Row = {{ value: {ty} }}\nfn read(xs: option<{ty}[{bound}]>) -> {ty} = {literal}\nfn run(r: Row) -> {ty} = {arg}\n");
            let file = contract_syntax::parse(&src).unwrap();
            RECORD_FIELD_WORK.set(0);
            crate::check_declarations(&file, None).unwrap();
            let work = RECORD_FIELD_WORK.get();
            assert!(
                work <= 2,
                "{work} field lookups for {ty}[{bound}] in {input}"
            );
        }
    }

    fn wide_record_source(field_count: usize, update_tail: &str) -> String {
        let mut src = String::from("type Wide = {\n");
        for i in 0..field_count {
            writeln!(src, "  f{i}: number,").unwrap();
        }
        src.push_str("}\ncomponent App:\n  state w = Wide(");
        // Supply fields in reverse order so declaration-order and linear-scan
        // worst cases are exercised.
        for (idx, i) in (0..field_count).rev().enumerate() {
            if idx > 0 {
                src.push_str(", ");
            }
            write!(src, "f{i}={i}").unwrap();
        }
        src.push_str(")\n  derive u = ");
        if update_tail.is_empty() {
            src.push_str("w with { ");
            for (idx, i) in (0..field_count).rev().enumerate() {
                if idx > 0 {
                    src.push_str(", ");
                }
                write!(src, "f{i}: {}", i + 1).unwrap();
            }
            src.push_str(" }");
        } else {
            src.push_str(update_tail);
        }
        src.push_str("\n  view:\n    text `${u.f0}`\n");
        src
    }

    fn seeded_quadratic_field_comparisons(field_count: usize) -> usize {
        // One constructor + one full `with` update, each doing linear shape
        // lookups + linear `seen.contains` checks across reverse-ordered fields.
        let one_expr =
            (field_count * (field_count + 1)) / 2 + (field_count * (field_count - 1)) / 2;
        2 * one_expr
    }

    #[test]
    fn wide_record_constructor_and_update_work_scales_linearly() {
        for field_count in [64usize, 128, 256, 512] {
            let src = wide_record_source(field_count, "");
            let file = contract_syntax::parse(&src).unwrap();
            RECORD_FIELD_WORK.with(|count| count.set(0));
            crate::check(&file, |_| false)
                .unwrap_or_else(|e| panic!("field_count={field_count} refused: {e}"));
            let work = RECORD_FIELD_WORK.with(|count| count.get());
            // One shape-index build (N) + constructor probes (N) + update probes (N)
            // + member read + small constant slack for multi-pass checks.
            let linear_bound = 8 * field_count + 32;
            assert!(
                work <= linear_bound,
                "field_count={field_count}: work={work} exceeded linear bound {linear_bound}"
            );
            let seeded = seeded_quadratic_field_comparisons(field_count);
            assert!(
                seeded > linear_bound,
                "field_count={field_count}: seeded quadratic count {seeded} must exceed bound {linear_bound}"
            );
        }
    }

    #[test]
    fn wide_record_retains_duplicate_unknown_and_missing_diagnostics() {
        let field_count = 64;

        // Duplicate field in constructor (span points at the duplicate NamedArg).
        let mut dup_ctor = String::from("type Wide = {\n");
        for i in 0..field_count {
            writeln!(dup_ctor, "  f{i}: number,").unwrap();
        }
        dup_ctor.push_str("}\ncomponent App:\n  state w = Wide(");
        for i in 0..field_count {
            if i > 0 {
                dup_ctor.push_str(", ");
            }
            write!(dup_ctor, "f{i}={i}").unwrap();
        }
        dup_ctor.push_str(", f0=999)\n  view:\n    text `${w.f0}`\n");
        let err = crate::check(&contract_syntax::parse(&dup_ctor).unwrap(), |_| false)
            .err()
            .expect("duplicate constructor field must fail");
        assert_eq!(err.id, "type-record-duplicate", "{err}");
        assert!(
            err.message.contains("`f0` is given twice in `Wide(…)`"),
            "{err}"
        );

        // Duplicate field in `with` update.
        let dup_update = wide_record_source(field_count, "w with { f63: 1, f0: 2, f63: 3 }");
        let err = crate::check(&contract_syntax::parse(&dup_update).unwrap(), |_| false)
            .err()
            .expect("duplicate update field must fail");
        assert_eq!(err.id, "type-record-duplicate", "{err}");
        assert!(
            err.message.contains("`f63` is given twice in `with { … }`"),
            "{err}"
        );

        // Unknown field in `with` update.
        let unknown_update = wide_record_source(field_count, "w with { f0: 1, nope: 2 }");
        let err = crate::check(&contract_syntax::parse(&unknown_update).unwrap(), |_| false)
            .err()
            .expect("unknown update field must fail");
        assert_eq!(err.id, "type-record-unknown-field", "{err}");
        assert!(err.message.contains("`Wide` has no field `nope`"), "{err}");

        // Missing fields in constructor reported in declaration order.
        let mut missing_ctor = String::from("type Wide = {\n");
        for i in 0..field_count {
            writeln!(missing_ctor, "  f{i}: number,").unwrap();
        }
        missing_ctor.push_str("}\ncomponent App:\n  state w = Wide(");
        for (idx, i) in (0..field_count)
            .filter(|&i| i != 7 && i != 50)
            .rev()
            .enumerate()
        {
            if idx > 0 {
                missing_ctor.push_str(", ");
            }
            write!(missing_ctor, "f{i}={i}").unwrap();
        }
        missing_ctor.push_str(")\n  view:\n    text `${w.f0}`\n");
        let err = crate::check(&contract_syntax::parse(&missing_ctor).unwrap(), |_| false)
            .err()
            .expect("missing constructor fields must fail");
        assert_eq!(err.id, "type-record-missing", "{err}");
        assert!(
            err.message.contains("`f7`, `f50` are missing"),
            "missing fields must stay in declaration order: {err}"
        );
    }
}
