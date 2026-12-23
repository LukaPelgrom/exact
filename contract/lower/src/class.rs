//! `class=` (LLP 1017 P6): a node names a `style` or `none`, or chooses
//! among them with a tree of conditions, `class=(a ? A : b ? B : none)`.
//! Either way its rows come in ahead of the node's own attributes, which win
//! for the same name.

use crate::tags::{self, AttrTarget};
use crate::{err, LowerError, Lowerer};
use contract_syntax::class::{self, ClassError};
use contract_syntax::state::state_of;
use contract_syntax::{Attr, Expr, Node, Span};
use exact_kernel_style::StyleId;

pub(super) fn omitted_style_rows(
    attr: &Attr,
) -> impl Iterator<Item = (StyleId, Span, String)> + '_ {
    let Expr::Str(name, _) = &attr.value else {
        unreachable!("an omitted style reads a literal token name")
    };
    tags::rows(attr)
        .into_iter()
        .map(move |row| (row, attr.span, name.clone()))
}

impl Lowerer<'_> {
    /// Validate and index every non-parameterized `style` declaration in `file`.
    pub(crate) fn declare_styles(&mut self, file: &contract_syntax::File) {
        for s in &file.styles {
            if !s.params.is_empty() {
                continue;
            }
            for a in &s.attrs {
                // The expanded element supplies the owner for part validation.
                if a.name.starts_with("::backdrop ") && crate::dataset::part_key(&a.name).is_some()
                {
                    continue;
                }
                // A state part's row is checked as the row it is; `:active`
                // targets resolve directly, and which rows a state takes is the
                // fold's (`states`, LLP 1121 D8).
                let target = if a.name == crate::states::PRESS_OPACITY_TO {
                    None
                } else {
                    tags::attr_valued(&a.name, &a.value).or_else(|| {
                        state_of(&a.name)
                            .filter(|(_, row)| *row != crate::states::PRESS_OPACITY_TO)
                            .and_then(|(_, row)| tags::attr_valued(row, &a.value))
                    })
                };
                let hidden_press_opacity = state_of(&a.name)
                    .map_or(a.name.as_str(), |(_, row)| row)
                    == crate::states::PRESS_OPACITY_TO;
                match target {
                    Some(
                        tags::AttrTarget::Styles(_)
                        | tags::AttrTarget::Flex
                        | tags::AttrTarget::Shorthand,
                    ) => {}
                    Some(tags::AttrTarget::Prop(p)) if p.styleable() => {} // LLP 1069.011 D12, 1081 Q3
                    // A list's projection, chosen when the view compiles from its class's rows
                    // with its own; `grouped::style` keeps it to a `list` after the expansion.
                    Some(tags::AttrTarget::Prop(exact_kernel_style::PropId::ListStyle)) => {}
                    Some(_) => self.errors.push(LowerError {
                        id: "lower-style-attr",
                        message: format!(
                            "`{}` cannot be in `style {}`: a style holds style rows and styleable props (`backgroundMaterial`, `glassGroup`, `buttonStyle`, a list's `listStyle`) only — no `testId`, no handlers, no other props",
                            a.name, s.name
                        ),
                        span: a.span,
                    }),
                    None => {
                        let hint = hidden_press_opacity
                            .then(|| {
                                "; the press's opacity is `opacity` in an `:active` part (LLP 1121 D8)"
                                    .to_string()
                            })
                            .or_else(|| crate::fields::placeholder_hint(&a.name))
                            .or_else(|| crate::lint::css_hint(&a.name))
                            .or_else(|| {
                                tags::renamed(&a.name).map(|n| {
                                    if n.starts_with(":active ") {
                                        crate::lint::active_migration_hint(&a.name, n)
                                    } else {
                                        format!("; `{}` is spelled `{n}` here", a.name)
                                    }
                                })
                            })
                            .or_else(|| {
                                tags::similar_attr(&a.name, true)
                                    .map(|n| format!("; did you mean `{n}`?"))
                            })
                            .unwrap_or_default();
                        self.errors.push(LowerError {
                            id: "lower-unknown-attr",
                            message: format!("`style {}` has no attribute `{}`{hint}", s.name, a.name),
                            span: a.span,
                        });
                    }
                }
            }
            let capture = self
                .sites
                .as_ref()
                .is_some_and(|sites| sites.capture_omissions);
            let (kept, omitted) = self.partition_inherited(&s.attrs, capture);
            if omitted.is_empty() {
                self.omitted_styles.remove(&s.name);
            } else {
                self.omitted_styles.insert(s.name.clone(), omitted);
            }
            if self.styles.insert(s.name.clone(), kept).is_some() {
                self.errors.push(LowerError {
                    id: "lower-style-duplicate",
                    message: format!("`style {}` is declared twice", s.name),
                    span: s.span,
                });
            }
        }
    }

    /// A node's class rows as attributes ([`rows`]), from this file's
    /// styles, as a node that takes no row unwritten has them.
    pub(crate) fn class_rows(
        &self,
        attrs: &[Attr],
    ) -> Result<Option<(String, Vec<Attr>)>, LowerError> {
        if !attrs.iter().any(|a| a.name == "class") {
            return Ok(None);
        }
        let omitted = self.without_inherited(attrs);
        let attrs = omitted.as_deref().unwrap_or(attrs);
        rows(attrs, &|name| self.styles.get(name).map(Vec::as_slice), &[])
    }
}

/// Project each class row over the choice and keep its source label.
/// A missing row uses the tag's fixed value or a link's colour, then
/// falls back to the kernel default. Pair shorthands with their longhands
/// so a missing value cannot clear a row written under another name.
/// The node's own attributes win.
pub fn rows<'s>(
    attrs: &[Attr],
    style: &dyn Fn(&str) -> Option<&'s [Attr]>,
    unwritten: &[(StyleId, Expr)],
) -> Result<Option<(String, Vec<Attr>)>, LowerError> {
    rows_mapped(attrs, style, unwritten, None, None)
}

// Keep automatic side clearance when no overflow policy is authored, when only y
// is authored and stays vertical, or when authored overflow resolves to a clipped
// x axis and a scrolling y axis (including through a class overridden on the node).
fn default_axes(attrs: &[Attr], class: &[Attr]) -> bool {
    let mut touches_x = false;
    let mut touches_y = false;
    for row in class.iter().chain(attrs).flat_map(tags::rows) {
        touches_x |= row == StyleId::OverflowX;
        touches_y |= row == StyleId::OverflowY;
    }
    if !touches_x && !touches_y {
        return true;
    }
    let resolved = crate::overflow::Overflow::of(class.iter().chain(attrs), "scroll");
    if !touches_x {
        resolved.scrolls_y() == Some(true)
    } else {
        resolved.clipped_vertical()
    }
}

pub(crate) fn scroll_sheet(attrs: &[Attr], class: &[Attr], span: Span) -> Vec<Attr> {
    if !default_axes(attrs, class) {
        return Vec::new();
    }
    crate::grouped::split(&crate::grouped::side_rows(attrs, class, span)).0
}

pub(crate) fn rows_mapped<'s>(
    attrs: &[Attr],
    style: &dyn Fn(&str) -> Option<&'s [Attr]>,
    unwritten: &[(StyleId, Expr)],
    covering: Option<(&Lowerer<'_>, &str)>,
    mut choices: Option<&mut std::collections::BTreeMap<String, crate::selection::Choice>>,
) -> Result<Option<(String, Vec<Attr>)>, LowerError> {
    let Some(c) = attrs.iter().find(|a| a.name == "class") else {
        return Ok(None);
    };
    let own = |name: &str| attrs.iter().any(|a| a.name == name);
    let style = |name: &str, span| -> Result<&'s [Attr], LowerError> {
        if name == NONE {
            return Ok(&[]);
        }
        style(name).ok_or_else(|| LowerError {
            id: "lower-unknown-class",
            message: format!("`class={name}`: no `style {name}` in this file"),
            span,
        })
    };
    let named = |name: &str, span| {
        let rows = style(name, span)?
            .iter()
            .filter(|s| !own(&s.name))
            .cloned()
            .collect();
        Ok(Some((name.to_owned(), rows)))
    };
    if let Expr::Ident(name, span) = &c.value {
        return named(name, *span);
    }
    if let Err(error) = class::validate(&c.value) {
        let id = match error {
            ClassError::Invalid(_) => "lower-class-name",
            ClassError::TooManyLeaves(..) => "lower-class-limit",
        };
        return err(id, error.message(), error.span());
    }
    // Resolve names even in branches the compiler can discard.
    for (name, span) in class::style_names(&c.value) {
        style(name, span)?;
    }
    // Inlining may reduce a variant prop to a literal. Keep its class rows
    // literal too, especially appearance and the host-applied state paints.
    let tree = class::fold_expr(&c.value);
    let Expr::Ternary(.., span) = &tree else {
        return named(arm(&tree), tree.span());
    };
    let span = *span;
    let names: Vec<_> = class::alternatives(&tree)
        .expect("a folded class tree is valid")
        .into_iter()
        .map(|name| name.unwrap_or(NONE))
        .collect();
    let styles: Vec<&[Attr]> = names
        .iter()
        .map(|n| style(n, c.span))
        .collect::<Result<_, _>>()?;
    let defaults;
    let projection = if own("listStyle") { attrs } else { styles[0] };
    let unwritten = if projection.iter().any(|a| a.name == "listStyle") {
        let style = crate::grouped::style("list", projection)?;
        defaults = unwritten
            .iter()
            .cloned()
            .chain(crate::grouped::list_bottom(style, span))
            .collect::<Vec<_>>();
        defaults.as_slice()
    } else {
        unwritten
    };
    // Resolve the side defaults on each arm before pairing shorthand
    // and longhand rows. An omitted side then takes its local inset.
    let covered = match covering {
        Some((cx, "scroll")) => styles.iter().all(|s| default_axes(attrs, s)).then_some(cx),
        Some((cx, "list")) => {
            let mut grouped = true;
            for s in &styles {
                grouped &= crate::grouped::grouped_choice(attrs, styles[0], s)?;
            }
            grouped.then_some(cx)
        }
        _ => None,
    };
    let sided = covered
        .map(|cx| {
            styles
                .iter()
                .map(|s| cx.class_with_sides(attrs, s, c.span))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let grouped = sided.is_some();
    let styles: Vec<&[Attr]> = sided
        .as_ref()
        .map_or(styles, |s| s.iter().map(Vec::as_slice).collect());
    let all: Vec<&Attr> = styles.iter().flat_map(|s| s.iter()).collect();
    let arms: Vec<Vec<Attr>> = styles.iter().map(|s| by_row(s, &all, unwritten)).collect();
    let arm_rows = |name: &str| {
        &arms[names
            .iter()
            .position(|n| *n == name)
            .expect("each leaf is an arm")]
    };
    let mut rows: Vec<Attr> = Vec::new();
    for s in arms.iter().flatten() {
        if own(&s.name) || rows.iter().any(|r| r.name == s.name) {
            continue;
        }
        // Attribute the choice to a written arm even when the first class
        // takes its value from the list sheet.
        let s = if grouped && !s.written {
            arms.iter()
                .flatten()
                .find(|r| r.written && r.name == s.name)
                .unwrap_or(s)
        } else {
            s
        };
        let value_in = |name: &str| {
            arm_rows(name)
                .iter()
                .rfind(|r| r.name == s.name)
                .map_or_else(
                    || absent(s, unwritten, span).unwrap_or(Expr::None(span)),
                    |r| r.value.clone(),
                )
        };
        // @ref LLP 1069.011 D12 — a prop has no `none` to fall to.
        let styleable = matches!(crate::tags::attr(&s.name), Some(crate::tags::AttrTarget::Prop(p)) if p.styleable());
        if styleable && names.iter().any(|n| matches!(value_in(n), Expr::None(_))) {
            return err(
                "lower-style-prop",
                format!("Only some arms of `class=` set `{}`. Set it on the node, in every style, or in none of them", s.name),
                s.span,
            );
        }
        if let Some(choices) = &mut choices {
            let leaf = |name: &str| match arm_rows(name)
                .iter()
                .rfind(|r| r.name == s.name && (!grouped || r.written))
            {
                Some(row) => crate::selection::Choice::row(&value_in(name), row.span),
                None => crate::selection::Choice::unwritten(s.span),
            };
            choices.insert(s.name.clone(), choice(&tree, &leaf, c.span)?);
        }
        let value = project(&tree, &value_in);
        // No author's row may hold a metric the compiler writes (an
        // `hr`'s hairline): a choice with a side that takes one
        // unwritten is unwritten, as a state's fold over one is.
        let written = s.written && !crate::states::metric_in(&value);
        rows.push(Attr {
            value,
            written,
            ..s.clone()
        });
    }
    Ok(Some((names.join("/"), rows)))
}

const NONE: &str = "none";

fn arm(leaf: &Expr) -> &str {
    match leaf {
        Expr::Ident(name, _) => name,
        Expr::None(_) => NONE,
        _ => unreachable!("validated class arm"),
    }
}

/// One row's value across a choice tree, each arm's from `value_in`. The
/// same literal on both sides of a condition is that literal: what lets a
/// shared `font-family` be chosen.
fn project(tree: &Expr, value_in: &dyn Fn(&str) -> Expr) -> Expr {
    let Expr::Ternary(cond, yes, no, span) = tree else {
        return value_in(arm(tree));
    };
    let (yes, no) = (project(yes, value_in), project(no, value_in));
    match (&yes, &no) {
        (Expr::Str(x, _), Expr::Str(y, _)) if x == y => yes,
        (Expr::Number(x, _), Expr::Number(y, _)) if x == y => yes,
        (Expr::None(_), Expr::None(_)) => yes,
        _ => Expr::Ternary(cond.clone(), Box::new(yes), Box::new(no), *span),
    }
}

/// The development map's choice of one row across a choice tree.
fn choice(
    tree: &Expr,
    leaf: &dyn Fn(&str) -> crate::selection::Choice,
    class: Span,
) -> Result<crate::selection::Choice, LowerError> {
    let Expr::Ternary(cond, yes, no, _) = tree else {
        return Ok(leaf(arm(tree)));
    };
    crate::selection::Choice::choose(
        (**cond).clone(),
        choice(yes, leaf, class)?,
        choice(no, leaf, class)?,
        None,
        Some((class, tree.span())),
    )
}

/// What `a`'s rows are on a node whose class choice leaves them unset: the
/// value they take unwritten when each takes the same one, `none` when none
/// takes one, and `None` when they differ, so that `a` is paired row by row
/// ([`by_row`]). A state part's row takes none here: its base is the fold's
/// (`Lowerer::fold_states`).
fn absent(a: &Attr, unwritten: &[(StyleId, Expr)], span: Span) -> Option<Expr> {
    if state_of(&a.name).is_some() {
        return Some(Expr::None(span));
    }
    let mut values = crate::anatomy::rows_of(a)
        .into_iter()
        .map(|row| unwritten.iter().rfind(|(id, _)| *id == row).map(|(_, e)| e));
    let first = values.next().flatten();
    values
        .all(|v| v == first)
        .then(|| first.cloned().unwrap_or(Expr::None(span)))
}

/// Split a shorthand when another attribute in any arm
/// writes the same row in that state layer or its rows differ when omitted.
fn by_row(style: &[Attr], all: &[&Attr], unwritten: &[(StyleId, Expr)]) -> Vec<Attr> {
    let layer = |a: &Attr| state_of(&a.name).map(|(s, _)| s.to_string());
    style
        .iter()
        .flat_map(|a| {
            let ids = crate::anatomy::rows_of(a);
            let shared = all.iter().any(|o| {
                o.name != a.name
                    && layer(o) == layer(a)
                    && crate::anatomy::rows_of(o).iter().any(|id| ids.contains(id))
            });
            let mixed = absent(a, unwritten, a.span).is_none();
            (shared || mixed)
                .then(|| longhands(a))
                .flatten()
                .unwrap_or_else(|| vec![a.clone()])
        })
        .collect()
}

/// `a` as one attribute per row it writes, each named by the row's own
/// longhand and valued as `a`'s lowering projects it onto that row. `None`
/// where a row has no longhand, for `font` (whose shorthand also marks the
/// node), and for a computed value of a box shorthand, which only its own
/// lowering splits (`shorthands::computed_list`).
fn longhands(a: &Attr) -> Option<Vec<Attr>> {
    fn literal(e: &Expr) -> bool {
        match e {
            Expr::Str(..) | Expr::Number(..) | Expr::None(_) => true,
            Expr::Ternary(_, yes, no, _) => literal(yes) && literal(no),
            _ => false,
        }
    }
    let (state, name) = match state_of(&a.name) {
        Some((s, row)) => (Some(s), row),
        None => (None, a.name.as_str()),
    };
    let ids = crate::anatomy::rows_of(a);
    let values: Vec<Expr> = match tags::attr_valued(name, &a.value)? {
        AttrTarget::Styles([_]) => vec![a.value.clone()],
        AttrTarget::Styles(rows) if crate::values::four_sided(rows) => {
            match crate::shorthands::sides(name, &a.value).ok()? {
                Some(sides) => sides,
                None if literal(&a.value) => vec![a.value.clone(); rows.len()],
                None => return None,
            }
        }
        AttrTarget::Shorthand if name != "font" => (0..ids.len())
            .map(|i| crate::shorthands::component(&a.value, name, i).ok())
            .collect::<Option<_>>()?,
        AttrTarget::Flex => (0..ids.len())
            .map(|i| crate::values::flex_component(&a.value, i).ok())
            .collect::<Option<_>>()?,
        _ => return None,
    };
    ids.iter()
        .zip(values)
        .map(|(id, value)| {
            let longhand = crate::style_names::STYLE_NAMES
                .iter()
                .find(|(_, _, t)| matches!(t, AttrTarget::Styles(rows) if *rows == [*id]))?
                .0;
            let name = match state {
                Some(s) => contract_syntax::state::state_attr(&format!(":{s}"), longhand),
                None => longhand.to_string(),
            };
            Some(Attr {
                name,
                value,
                ..a.clone()
            })
        })
        .collect()
}

impl Lowerer<'_> {
    /// Whether an absolutely positioned box can be among `nodes` or under
    /// them (LLP 1074 T1): a `position` that is not a literal `static` or
    /// `relative`, its own or its class's; a component, a slot or a native
    /// view, whose insides aren't seen here; a canvas; a row that exits or
    /// moves in its layout (the web host takes a leaving row out of flow). A
    /// box that clips or transforms with none of these under it is the
    /// containing block of nothing, so it needs no `position: relative`.
    pub(crate) fn may_hold_absolute(&self, nodes: &[Node]) -> bool {
        nodes.iter().any(|n| match n {
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                let positioned = |a: &Attr| {
                    a.name == "position"
                        && !matches!(&a.value, Expr::Str(v, _) if v == "static" || v == "relative" || v == "sticky")
                };
                let moves = |a: &Attr| {
                    matches!(
                        a.name.as_str(),
                        "-exact-exit-animation" | "-exact-layout-transition"
                    )
                };
                let relevant = |a: &Attr| positioned(a) || moves(a);
                let class_holds = || match attrs.iter().find(|a| a.name == "class").map(|a| &a.value) {
                    None => false,
                    Some(Expr::Ident(name, _)) => self.styles.get(name).is_some_and(|rows| {
                        rows.iter().any(|row| relevant(row) && !attrs.iter().any(|a| a.name == row.name))
                    }),
                    Some(_) => self.class_rows(attrs).ok().flatten()
                        .is_some_and(|(_, rows)| rows.iter().any(relevant)),
                };
                attrs.iter().any(relevant)
                    || class_holds()
                    || crate::tags::tag(tag).is_none()
                    || tag == "canvas"
                    || self.may_hold_absolute(children)
            }
            Node::Use { name, children, .. } => {
                // If this use targets a compiled def, inspect its actual lowered body + slot fill
                // instead of conservatively assuming it contains an absolutely positioned element;
                // matches inline expansion on clipping parents (`LLP 1074` T1).
                let def_holds = self
                    .components
                    .defs
                    .iter()
                    .find(|((n, _), _)| n == name)
                    .is_none_or(|(_, def)| self.may_hold_absolute(&def.component.view));
                def_holds || self.may_hold_absolute(children)
            }
            Node::Children { .. } => true,
            node => node
                .child_lists()
                .into_iter()
                .any(|list| self.may_hold_absolute(list)),
        })
    }
}

/// Deduplicate per-element bindings keeping the last write per `(kind, id)` in
/// first-seen order. Avoids allocating a `BTreeMap` on small elements (<= 24 rows).
pub(crate) fn dedup_bindings<O>(
    bindings: &mut Vec<exact_plan::BindingsRow>,
    origins: &mut Option<Vec<O>>,
    track_competing: bool,
) -> std::collections::BTreeSet<u16> {
    let mut competing = std::collections::BTreeSet::new();
    if bindings.len() <= 1 {
        return competing;
    }
    let mut unique = 0;
    let mut seen = std::collections::BTreeMap::new();
    for index in 0..bindings.len() {
        let (kind, id) = (bindings[index].kind, bindings[index].id);
        let previous = if bindings.len() <= 24 {
            bindings[..unique]
                .iter()
                .position(|b| b.kind == kind && b.id == id)
        } else {
            let position = *seen.entry((kind as u8, id)).or_insert(unique);
            (position < unique).then_some(position)
        };
        let target = if let Some(i) = previous {
            if track_competing && kind == exact_plan::BindingKind::Style {
                competing.insert(id);
            }
            i
        } else {
            unique += 1;
            unique - 1
        };
        if target != index {
            bindings.swap(target, index);
            if let Some(origins) = origins.as_mut() {
                origins.swap(target, index);
            }
        }
    }
    bindings.truncate(unique);
    if let Some(origins) = origins.as_mut() {
        origins.truncate(unique);
    }
    competing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(name: &str, value: Expr) -> Attr {
        Attr {
            name: name.into(),
            value,
            span: Span::default(),
            written: true,
        }
    }

    fn lit(value: &str) -> Expr {
        Expr::Str(value.into(), Span::default())
    }

    #[test]
    fn default_axes_follows_computed_vertical_overflow() {
        let cond = Expr::Ident("wide".into(), Span::default());
        let both_clipped = Expr::Ternary(
            Box::new(cond.clone()),
            Box::new(lit("hidden")),
            Box::new(lit("clip")),
            Span::default(),
        );
        let mixed = Expr::Ternary(
            Box::new(cond),
            Box::new(lit("hidden")),
            Box::new(lit("auto")),
            Span::default(),
        );
        assert!(default_axes(&[], &[]));
        assert!(default_axes(&[attr("overflow-x", lit("hidden"))], &[]));
        assert!(default_axes(&[attr("overflow-y", lit("auto"))], &[]));
        assert!(default_axes(&[attr("overflow-x", both_clipped)], &[]));
        assert!(default_axes(
            &[
                attr("overflow-x", lit("scroll")),
                attr("overflow", lit("hidden auto")),
            ],
            &[]
        ));
        assert!(default_axes(
            &[attr("overflow-x", lit("hidden"))],
            &[attr("overflow", lit("auto"))],
        ));
        assert!(!default_axes(&[attr("overflow-y", lit("hidden"))], &[]));
        assert!(!default_axes(&[attr("overflow", lit("hidden"))], &[]));
        assert!(!default_axes(&[attr("overflow-x", mixed)], &[]));
        assert!(!default_axes(
            &[attr("overflow-x", lit("auto"))],
            &[attr("overflow", lit("hidden auto"))],
        ));
    }
}
