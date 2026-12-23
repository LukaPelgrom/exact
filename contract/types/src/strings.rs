//! `t("key", name=value)` against the app's strings tables (LLP 1060 D2).

use super::{err, infer, Ref, Scope, Shapes, Ty, TypeError};
use contract_syntax::{Expr, Span};
use std::collections::BTreeMap;

/// The app's strings tables (LLP 1060 D1), as the driver read them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strings {
    /// The locale every `t` is checked against and every table falls back to.
    pub base: String,
    /// Locale → key → text, the base's table included.
    pub tables: BTreeMap<String, BTreeMap<String, String>>,
}

impl Strings {
    /// The base locale's table.
    pub fn base_table(&self) -> &BTreeMap<String, String> {
        &self.tables[&self.base]
    }
}

/// A `fn` or a component binding in the call's scope can shadow the strings call.
pub fn is_text_call(name: &str, span: Span, scope: &Scope, shapes: &Shapes) -> bool {
    name == "t"
        && !shapes.fns.contains_key(name)
        && !matches!(
            scope.call_binding(name, span, shapes),
            Some((Ref::Action(_) | Ref::Prop(_), _))
        )
}

/// `setLocale(tag)`: one string, the BCP 47 tag of the language the strings
/// read (`"de"`, `"pt-BR"`), or `""` for the host's; a literal is checked
/// here, any other at run time. Only an app with strings tables has a
/// language to choose.
pub(crate) fn set_locale_args(
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    const USAGE: &str = "`setLocale(tag)` takes the BCP 47 tag of the language the app's strings read, `setLocale(\"de\")`, or `setLocale(\"\")` for the host's locale";
    let [arg] = args else {
        return err("type-set-locale", USAGE, span);
    };
    if !infer(arg, scope, shapes)?.is_string() {
        return err("type-set-locale", USAGE, arg.span());
    }
    if let Expr::Str(tag, at) = arg {
        let fits = tag.is_empty()
            || (tag.len() <= 64
                && tag.split('-').all(|part| {
                    !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())
                }));
        if !fits {
            return err(
                "type-set-locale",
                format!("\"{tag}\" is not a BCP 47 tag; {USAGE}"),
                *at,
            );
        }
    }
    if shapes.strings.is_none() {
        return err(
            "type-strings-missing",
            "`setLocale` chooses which of the app's strings tables, `strings/<locale>.json` beside `app.contract`, its `t(…)` texts read; there are none",
            span,
        );
    }
    Ok(())
}

/// A literal key the base table has, and a named argument for exactly the
/// placeholders its base text has, each a number, string, or bool.
pub(crate) fn check_call(
    args: &[Expr],
    span: Span,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    let Some(Expr::Str(key, key_span)) = args.first() else {
        return err(
            "type-strings-key",
            "`t` takes its key first, as a string literal the compiler can check: `t(\"greeting\")`",
            args.first().map_or(span, Expr::span),
        );
    };
    let mut given: BTreeMap<&str, Span> = BTreeMap::new();
    for arg in &args[1..] {
        let Expr::NamedArg(name, value, at) = arg else {
            return err(
                "type-strings-argument",
                "a placeholder is filled by name: `t(\"key\", name=value)`",
                arg.span(),
            );
        };
        if given.insert(name, *at).is_some() {
            return err(
                "type-strings-argument",
                format!("`{name}` is given twice"),
                *at,
            );
        }
        let t = infer(value, scope, shapes)?;
        if !t.is_string() && !matches!(t, Ty::Number | Ty::Bool) {
            return crate::err_for_type(
                &t,
                "type-strings-argument",
                format!("`{name}` fills in text, so it is a number, string, or bool, not `{t}`"),
                value.span(),
            );
        }
    }
    let Some(strings) = &shapes.strings else {
        return err(
            "type-strings-missing",
            "`t` reads the app's strings tables, `strings/<locale>.json` beside `app.contract`; there are none",
            span,
        );
    };
    let base = &strings.base;
    let Some(text) = strings.base_table().get(key) else {
        let hint =
            contract_syntax::suggestion(key, strings.base_table().keys().map(String::as_str))
                .map(|guess| format!("; did you mean \"{guess}\"?"))
                .unwrap_or_default();
        return err(
            "type-strings-unknown-key",
            format!("strings/{base}.json has no key \"{key}\"{hint}"),
            *key_span,
        );
    };
    let wanted: Vec<&str> = exact_plan::strings::placeholders(text).collect();
    if let Some(missing) = wanted.iter().find(|name| !given.contains_key(*name)) {
        return err(
            "type-strings-placeholder",
            format!("\"{key}\" has `{{{missing}}}` in strings/{base}.json: give it, `{missing}=…`"),
            span,
        );
    }
    if let Some((unused, at)) = given.iter().find(|(name, _)| !wanted.contains(name)) {
        return err(
            "type-strings-argument",
            format!("\"{key}\" has no `{{{unused}}}` in strings/{base}.json"),
            *at,
        );
    }
    Ok(Ty::String)
}
