//! Style syntax interpreted before a binding is emitted.
use super::{four_sided, tags, Attr, Expr, StyleId};

/// Compose the outgoing adjustment and the incoming waiver in one policy row.
/// Both are literal choices, so no string parsing is needed during layout.
pub(crate) fn additional(
    value: &Expr,
    waiver: Option<&Expr>,
    controller: bool,
) -> Result<Expr, super::LowerError> {
    if let Some(Expr::Ternary(condition, yes, no, span)) = waiver {
        return Ok(Expr::Ternary(
            condition.clone(),
            Box::new(additional(value, Some(yes), controller)?),
            Box::new(additional(value, Some(no), controller)?),
            *span,
        ));
    }
    let ignore = match waiver {
        Some(Expr::Str(words, _)) => words.as_str(),
        _ => "auto",
    };
    let words = match style_input(value) {
        Expr::Ternary(condition, yes, no, span) => {
            return Ok(Expr::Ternary(
                condition.clone(),
                Box::new(additional(yes, waiver, controller)?),
                Box::new(additional(no, waiver, controller)?),
                *span,
            ))
        }
        Expr::Str(words, _) if exact_kernel_style::safe_area::additional(words).is_some() => {
            words.as_str()
        }
        Expr::Number(0., _) | Expr::None(_) => "0",
        _ => {
            return super::err(
                "lower-attr-value",
                "Use one to four signed px lengths or zero for the additional safe area",
                value.span(),
            )
        }
    };
    let target = if controller {
        "controller"
    } else {
        "additional"
    };
    Ok(Expr::Str(
        format!("{target} {words} / {ignore}"),
        value.span(),
    ))
}

pub(crate) fn safe_area_padding(value: &Expr) -> Result<Expr, super::LowerError> {
    match style_input(value) {
        Expr::Ternary(condition, yes, no, span) => Ok(Expr::Ternary(
            condition.clone(),
            Box::new(safe_area_padding(yes)?),
            Box::new(safe_area_padding(no)?),
            *span,
        )),
        Expr::Str(words, span) if exact_kernel_style::safe_area::padding(words, 0.).is_some() => {
            Ok(Expr::Str(format!("padding {words}"), *span))
        }
        Expr::Number(0., span) => Ok(Expr::Str("padding 0".into(), *span)),
        _ => super::err(
            "lower-attr-value",
            "Use one to four safe-area padding values (auto, zero or nonnegative px below 1024px)",
            value.span(),
        ),
    }
}

/// Forwarding a prop through another component can add several enum annotations.
pub(crate) fn enum_argument(mut value: &Expr) -> Option<&Expr> {
    let mut argument = None;
    while let Expr::Typed(inner, contract_syntax::TypeExpr::Enum(..), _) = value {
        value = inner;
        argument = Some(value);
    }
    argument
}

/// The enum constrains the argument at the call site. Each longhand
/// uses its own type when the compiler splits a shorthand.
pub(crate) fn style_input(value: &Expr) -> &Expr {
    enum_argument(value).unwrap_or(value)
}

/// Emit a literal directly. Computed arguments keep their shared binding.
pub(crate) fn style_binding(value: &Expr) -> &Expr {
    match style_input(value) {
        literal @ Expr::Str(..) => literal,
        _ => value,
    }
}

impl crate::Lowerer<'_> {
    // A gap accepts fewer units than a box length. Check each known result
    // before its branch can mount, leaving the original binding intact.
    pub(super) fn check_gap_results(
        &self,
        a: &Attr,
        check: impl Fn(&Attr) -> Result<(), super::LowerError>,
    ) -> Result<(), super::LowerError> {
        let lookup = |name: &str| self.fns.get(name).copied();
        for result in crate::components_frames::style_results(&a.value) {
            if let Some(text) = crate::keyframes::computed_string(result, &lookup) {
                let span = result.span();
                check(&Attr {
                    name: a.name.clone(),
                    value: Expr::Str(text, span),
                    span,
                    written: a.written,
                })?;
            }
        }
        Ok(())
    }
}

/// Syntax consumed before a style value can become bytecode.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum StyleSyntax {
    Value,
    Shorthand,
    Sides,
    FontFamily,
    Motion,
    Grid,
    IntrinsicHeight,
    ContentVisibility,
    ModePins,
    PortableKeywords,
    EnumKeywords,
}

pub(crate) fn style_syntax(target: &tags::AttrTarget) -> StyleSyntax {
    match target {
        tags::AttrTarget::Flex | tags::AttrTarget::Shorthand => StyleSyntax::Shorthand,
        tags::AttrTarget::Styles(rows) => row_syntax(rows),
        _ => StyleSyntax::Value,
    }
}

pub(super) fn row_syntax(rows: &[StyleId]) -> StyleSyntax {
    use StyleSyntax::*;
    if let &[row] = rows {
        return row_kind(row);
    }
    if four_sided(rows) {
        return Sides;
    }
    rows.iter()
        .filter_map(|&row| {
            let priority = match row_kind(row) {
                Motion => (0, Motion),
                Grid => (1, Grid),
                ContentVisibility => (2, ContentVisibility),
                PortableKeywords => (3, PortableKeywords),
                EnumKeywords => (4, EnumKeywords),
                _ if row.codec() == exact_kernel_style::StyleCodec::Enum => (4, EnumKeywords),
                _ => return None,
            };
            Some(priority)
        })
        .min_by_key(|(priority, _)| *priority)
        .map_or(Value, |(_, syntax)| syntax)
}

fn row_kind(row: StyleId) -> StyleSyntax {
    use StyleSyntax::*;
    match row {
        StyleId::FontFamily => FontFamily,
        StyleId::Transition
        | StyleId::Animation
        | StyleId::ExitAnimation
        | StyleId::LayoutTransition => Motion,
        StyleId::GridTemplateColumns | StyleId::GridTemplateRows => Grid,
        StyleId::ContainIntrinsicHeight => IntrinsicHeight,
        StyleId::ContentVisibility => ContentVisibility,
        StyleId::Mode => ModePins,
        StyleId::Resize | StyleId::UserSelect => PortableKeywords,
        _ if row.codec() == exact_kernel_style::StyleCodec::Enum => EnumKeywords,
        _ => Value,
    }
}

/// A grid track list with each length token it names written as the token's
/// value (`minmax(card-min-width, 1fr)`, the loader having written
/// `var(--card-min-width)` as the name), as a browser substitutes `var()` before
/// it parses the tracks (CSS Variables 1 §3). Only a token with one value in
/// every app mode is written in; the kernel's track parser refuses any other.
pub(crate) fn grid_tokens(cx: &crate::cx::LowerCx, a: &Attr) -> Option<Attr> {
    fn write(cx: &crate::cx::LowerCx, e: &mut Expr, changed: &mut bool) {
        match e {
            Expr::Str(text, _) => {
                let mut out = String::with_capacity(text.len());
                let mut rest = text.as_str();
                while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
                    let (before, word) = rest.split_at(start);
                    let end = word
                        .find(|c: char| {
                            !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                        })
                        .unwrap_or(word.len());
                    // A word that follows a digit is the number's unit (`1fr`, `9.5rem`).
                    let unit = before.ends_with(|c: char| c.is_ascii_digit() || c == '.');
                    out.push_str(before);
                    match crate::theme::measure_written(cx, &word[..end]).filter(|_| !unit) {
                        Some((exact_forma::Kind::Length, values)) if values.len() == 1 => {
                            out.push_str(&values[0]);
                            *changed = true;
                        }
                        _ => out.push_str(&word[..end]),
                    }
                    rest = &word[end..];
                }
                out.push_str(rest);
                *text = out;
            }
            Expr::Ternary(_, yes, no, _)
            | Expr::Match {
                some: yes,
                none: no,
                ..
            } => {
                write(cx, yes, changed);
                write(cx, no, changed);
            }
            Expr::Let { body, .. } => write(cx, body, changed),
            _ => {}
        }
    }
    let mut out = a.clone();
    let mut changed = false;
    write(cx, &mut out.value, &mut changed);
    changed.then_some(out)
}
