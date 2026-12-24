use crate::{
    binding_name, catalog,
    code::{self, Value},
    inspect, node_bindings,
    paint::{PaintField, PaintValue},
    support::{Field, Lower},
    vocab::PropId,
    AdmissionHost, BindingKey, Declaration, Links, RegionLinks, StyleColumn, STYLE_MASK,
};
use alloc::{format, string::String, vec, vec::Vec};
use exact_core::style_ir::literal as styles;
use exact_core::{
    layout_seam::{Constraints, LayoutKind},
    style_ir::{StyleOperand, StylePropId, StyleRule, StyleValue},
    vm::LayoutProgram,
};
use exact_plan::{BindingKind, BindingsRow, NodesId, Plan, StrId};

/// Fallback in points for linking a grouped row before UIKit supplies
/// its inset (LLP 1263.004 D5).
pub const UIKIT_GROUPED_ROW_INSET: i32 = 20;

#[derive(PartialEq)]
pub(super) enum Binding {
    Text(StrId),
    NoLayout,
    Paint(PaintField, bool),
    Style(StylePropId, StyleValue),
    Linked(StylePropId, StyleValue),
    Clear(StylePropId),
}

/// Empty links, absolute app paths and URLs are valid. Only non-native hosts accept fragments.
#[inline]
pub fn href(s: &str) -> bool {
    s.is_empty()
        || (!cfg!(exact_native) && s.starts_with('#'))
        || (s.starts_with('/') && !s.starts_with("//"))
        || valid_href_scheme(s)
}

pub fn valid_href_scheme(s: &str) -> bool {
    s.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.chars().enumerate().all(|(i, c)| {
                c.is_ascii_alphabetic() || (i > 0 && (c.is_ascii_digit() || "+-.".contains(c)))
            })
    })
}

// Restored or fetched strings can differ from the initial value.
fn may_supply(p: &Plan, b: &BindingsRow, test: impl Fn(&str) -> bool) -> bool {
    let mut found = false;
    !code::closed_string_words(p, b, |word| found |= test(word)) || found
}

/// Only external destinations need the URL launcher.
pub fn plan_uses_hrefs(p: &Plan) -> bool {
    let external = |s: &str| !s.is_empty() && (!s.starts_with('/') || s.starts_with("//"));
    p.bindings
        .iter()
        .any(|b| b.is_prop(PropId::Href) && may_supply(p, &b, external))
}

/// An explicit role takes precedence over the role implied by a nonempty href.
pub fn plan_uses_link_role(p: &Plan) -> bool {
    let link = |word: &str, implicit| {
        role_token(word).map_or(implicit, |t| t.eq_ignore_ascii_case("link"))
    };
    p.nodes.iter().any(|n| {
        let property = |id| node_bindings(p, &n).filter(|b| b.is_prop(id)).last();
        let href = property(PropId::Href);
        let role = property(PropId::AccessibilityRole);
        let choices = |b| code::tested_strings::<true>(p, b);
        // Only pair arms that read the same settled Boolean on this node.
        if let (Some((Some(x), urls)), Some((Some(y), roles))) = (
            href.as_ref().and_then(choices),
            role.as_ref().and_then(choices),
        ) {
            if x == y {
                return (0..2).any(|i| link(roles[i].1, !urls[i].1.is_empty()));
            }
        }
        let implicit = href.is_some_and(|b| may_supply(p, &b, |s| !s.is_empty()));
        role.map_or(implicit, |b| may_supply(p, &b, |s| link(s, implicit)))
    })
}

/// First authored role recognized by the scene catalogue.
fn role_token(word: &str) -> Option<&str> {
    word.split_ascii_whitespace().find(|token| {
        catalog::ROLES
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(token))
    })
}

/// Whether this catalogue accepts the named value on the first revision.
#[inline(never)]
pub(super) fn first_word(rule: Lower, word: &str) -> bool {
    use exact_core::scene_delta::StringProperty;
    match rule {
        Lower::Property(Field::Role) => word.trim().is_empty() || role_token(word).is_some(),
        Lower::Property(Field::String(StringProperty::NavigationBar)) if cfg!(exact_native) => {
            exact_core::scene_delta::Properties::navigation_mode(word).is_ok()
        }
        _ => true,
    }
}

pub(super) fn binding<const SELECT: u32>(
    plan: &Plan,
    binding: &BindingsRow,
    rule: Lower,
    v: Value,
    links: Links,
) -> Option<Binding> {
    let names = links.styles.and_then(|s| s.named);
    binding_in::<SELECT>(plan, binding, rule, v, links, names)
}

/// A literal's binding where the literal parser holds `names`: a product's own named
/// styles' link, or every link where a plan is read to generate one.
fn binding_in<const SELECT: u32>(
    plan: &Plan,
    binding: &BindingsRow,
    rule: Lower,
    v: Value,
    links: Links,
    names: Option<exact_core::style_ir::named::NamedStyles>,
) -> Option<Binding> {
    let styles = links.styles.map(|s| s.parse);
    match (rule, v) {
        (Lower::Property(Field::Heading), Value::Number(n)) if crate::field::valid_level(n) => {
            Some(Binding::NoLayout)
        }
        (
            Lower::Property(Field::String(exact_core::scene_delta::StringProperty::Href)),
            Value::Str(s),
        ) => href(plan.str(s)).then_some(Binding::NoLayout),
        (_, Value::Str(s))
            if SELECT & crate::PROPERTY_WORDS != 0 && !first_word(rule, plan.str(s)) =>
        {
            None
        }
        (Lower::ControlType, Value::Str(_)) => Some(Binding::NoLayout),
        (Lower::Property(Field::Role | Field::String(_)), Value::Str(_)) => Some(Binding::NoLayout),
        (Lower::Metadata, _) if SELECT & crate::LISTS != 0 => Some(Binding::NoLayout),
        // A style row another host honours: its literal is held by the plan and read by
        // nothing here.
        (Lower::Metadata, _) if binding.kind == BindingKind::Style => Some(Binding::NoLayout),
        (Lower::Property(Field::Text), Value::Str(s)) => Some(Binding::Text(s)),
        // A literal of the column's kind, as the current engine's rule for a property
        // value takes it: a number is also a string, and an integer has no fraction.
        (Lower::Column(_, kind), v) if SELECT & crate::CARRIED != 0 => {
            use exact_core::scene_delta::columns::Kind;
            match (kind, v) {
                (Kind::Str, Value::Str(_) | Value::Number(_))
                | (Kind::Bool, Value::Bool(_))
                | (Kind::Float, Value::Number(_)) => Some(Binding::NoLayout),
                (Kind::Int, Value::Number(n))
                    if crate::vocab::f64_fract_is_zero(n)
                        && n >= i64::MIN as f64
                        && n < -(i64::MIN as f64) =>
                {
                    Some(Binding::NoLayout)
                }
                _ => None,
            }
        }
        (Lower::PlaceholderColour, Value::Str(s)) if SELECT & STYLE_MASK != 0 => {
            let decl = styles?(plan, binding, &exact_plan::Value::str(plan.str(s)))?;
            matches!(decl, Declaration::PlaceholderColour(_)).then_some(Binding::NoLayout)
        }
        (Lower::Paint(_), _) if SELECT & STYLE_MASK != 0 => {
            let value = crate::literal_value(plan, binding)?;
            let value = resolve_theme_literal(plan, binding, links.theme, value);
            let decl = links
                .styles
                .and_then(|s| s.metric?(plan, binding, &value, links.style_column?))
                .or_else(|| styles?(plan, binding, &value))?;
            let field = match decl {
                Declaration::Palette(_) => PaintField::SymbolPalette,
                Declaration::Gradient(_) => PaintField::Gradient,
                Declaration::Shadows(_) => PaintField::Shadows,
                Declaration::KeyframeAnims(list) if list.is_exit() => PaintField::ExitAnimation,
                Declaration::KeyframeAnims(_) => PaintField::Animation,
                #[cfg(not(exact_core_no_std))]
                Declaration::Transition(_) => return Some(Binding::NoLayout),
                Declaration::EmptyShadow | Declaration::EmptyAnim(_) | Declaration::Clear => {
                    return Some(Binding::NoLayout)
                }
                Declaration::Paint(op) => {
                    return Some(Binding::Paint(
                        op.field,
                        matches!(op.value, PaintValue::Current),
                    ))
                }
                _ => return None,
            };
            Some(Binding::Paint(field, false))
        }
        (Lower::Style(id), _)
            if id == StylePropId::GRID_COLUMNS && links.styles?.grid.is_none() =>
        {
            None
        }
        (Lower::Style(id), v) if SELECT & STYLE_MASK != 0 => {
            // A line-height token can name a number. The linked parser needs its type.
            let theme = links.theme.filter(|_| id != StylePropId::LINE_HEIGHT);
            let value = match v {
                Value::Bool(b) => styles::Literal::Bool(b),
                Value::Number(n) => styles::Literal::Number(n),
                Value::Str(s) => {
                    let raw = plan.str(s);
                    let named = theme.and_then(|t| {
                        if id == StylePropId::FIELD_SIZING {
                            None
                        } else if t.contextual {
                            crate::theme::token(plan, raw, true)
                        } else if id == StylePropId::COLOR {
                            (t.colour)(plan, raw).map(|text| (0, text))
                        } else {
                            crate::theme::fixed_scalar(plan, raw)
                        }
                    });
                    named.map_or(styles::Literal::Str(raw), |token| {
                        crate::theme::literal(token, crate::theme::takes_number(binding.id))
                    })
                }
            };
            if let Some(v) = styles::value_in(id, value, names) {
                return Some(Binding::Style(id, v));
            }
            if id == StylePropId::FONT_FAMILY {
                match value {
                    styles::Literal::Number(n)
                        if n.is_finite()
                            && crate::vocab::f64_fract_is_zero(n)
                            && n >= 0.0
                            && (n as usize) < plan.stacks.len() =>
                    {
                        return Some(Binding::Linked(id, StyleValue::Keyword(n as u16)));
                    }
                    styles::Literal::Str(s) => {
                        let raw = |s| crate::theme::font_family_stack(plan, s);
                        let index = match theme {
                            Some(t) if t.contextual => raw((t.colour)(plan, s).unwrap_or(s)),
                            Some(_) => crate::theme::family(plan, s).or_else(|| raw(s)),
                            None => raw(s),
                        };
                        if let Some(idx) = index {
                            return Some(Binding::Linked(id, StyleValue::Keyword(idx)));
                        }
                    }
                    _ => {}
                }
            }
            let original =
                resolve_theme_literal(plan, binding, theme, crate::literal_value(plan, binding)?);
            // The controller supplies outer margins separately. Inside a card
            // the cell and its separator share the platform's text inset.
            let grouped = !binding.written
                && original.as_str().is_some_and(|s| {
                    s.starts_with("-exact-grouped-row-inset")
                        || matches!(
                            s,
                            "-exact-grouped-row-padding-end" | "-exact-grouped-label-inset"
                        )
                });
            let column = if !binding.written
                && links.style_column == Some(StyleColumn::Web)
                && links.admission_host() == AdmissionHost::UIKit
                && (id == StylePropId::FONT_SIZE
                    || grouped
                    || original.as_str() == Some("-exact-grouped-list-bottom"))
            {
                Some(StyleColumn::Ios)
            } else {
                links.style_column
            };
            let decl = links
                .styles
                .and_then(|s| s.metric?(plan, binding, &original, column?))
                .or_else(|| styles?(plan, binding, &original))?;
            // Static products link the default length before a host exists. Replace only
            // its row component, retaining any explicit cardInset in the linked sum.
            let decl = match (decl, links.uikit_row_inset) {
                // UIKit paints these separators inside the grouped row allocation.
                (Declaration::Set(StyleValue::Factor(width)), _)
                    if !binding.written
                        && id.border_width_side().is_some()
                        && original.as_str() == Some("-exact-grouped-edge-width")
                        && links.admission_host() == AdmissionHost::UIKit =>
                {
                    Declaration::Set(StyleValue::OverlayWidth(width))
                }
                (Declaration::Set(value), Some(inner))
                    if grouped && column == Some(StyleColumn::Ios) =>
                {
                    Declaration::Set(match value {
                        StyleValue::ControllerPadding(outer, _) => {
                            StyleValue::ControllerPadding(outer, inner)
                        }
                        _ => {
                            let fixed = value.length(0).ok()?? - UIKIT_GROUPED_ROW_INSET * 64;
                            StyleValue::Length(fixed.checked_add(inner)?)
                        }
                    })
                }
                (decl, _) => decl,
            };
            match decl {
                Declaration::Set(v) if links.styles?.missing_environment(id, v).is_some() => None,
                Declaration::Set(v) => Some(Binding::Linked(id, v)),
                Declaration::Clear => Some(Binding::Clear(id)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A literal beyond the scalar parser is compiled into the node's style program,
/// including on an otherwise stateful mount. Settlement has no parser to run for it.
pub fn linked_literal(p: &Plan, b: &BindingsRow, links: Links) -> Option<StyleValue> {
    match linked_declaration(p, b, links)? {
        Declaration::Set(value) => Some(value),
        _ => None,
    }
}

/// The generator needs a parse arm for a clear even when the row reads it directly.
pub fn linked_declaration(p: &Plan, b: &BindingsRow, links: Links) -> Option<Declaration> {
    if b.kind != BindingKind::Style {
        return None;
    }
    let rule @ Lower::Style(_) = crate::rule_of(b, None)? else {
        return None;
    };
    let v = code::Scan::scalar(&p.code_at(b.expr))?;
    match binding::<{ crate::STYLED }>(p, b, rule, v, links)? {
        Binding::Linked(_, v) => Some(Declaration::Set(v)),
        Binding::Clear(_) => Some(Declaration::Clear),
        _ => None,
    }
}

/// Whether a style declaration can name a text style: a literal that is one, as a mount
/// reads it, or a closed alternative of a computed one. A product whose plan has such a
/// declaration links the named styles' reader, and no other product does.
pub fn names_text_style(p: &Plan, b: &BindingsRow, links: Links) -> bool {
    if b.kind != BindingKind::Style || b.id != crate::vocab::StyleId::FontSize as u16 {
        return false;
    }
    let rule = Lower::Style(StylePropId::FONT_SIZE);
    match code::Scan::default().literal(&p.code_at(b.expr)) {
        Ok(v) => {
            // Every link is held here: this decides whether the product links the names.
            let names = Some(exact_core::style_ir::named::NAMED_STYLES);
            match binding_in::<{ crate::STYLED }>(p, b, rule, v, links, names) {
                Some(Binding::Style(_, v) | Binding::Linked(_, v)) => v.named_font().is_some(),
                _ => false,
            }
        }
        Err(_) => links
            .styles
            .is_some_and(|s| crate::computed::names_style(p, b, s.parse)),
    }
}

pub(super) fn with_support(
    p: &Plan,
    space: Constraints,
    lookup: impl Fn(&str) -> Option<Lower>,
    scan: &mut code::Scan,
    links: Links,
) -> Result<Vec<u8>, String> {
    let report = inspect(p, &lookup, scan, links)?;
    crate::require_supported::<{ u32::MAX }>(&report)?;
    if crate::visibility::selected(&report.used) {
        return Err("Use CoreEngine for hidden text because it requires scene projection".into());
    }
    if links
        .styles
        .and_then(|s| (s.paint?.prepare)(p, s.parse, s.metric, links.style_column))
        .is_some_and(|rows| rows.has_any_row(p))
    {
        return Err("host style rows require a Contract session; use boot".into());
    }
    // Translation without a session is the dynamic reader's, and the evaluator's own
    // names say whether a plan needs one, whatever a caller's links claim.
    if crate::needs_session(p, &report.used, exact_core_eval::supports) {
        return Err("stateful format-6 plan requires a Contract session; use boot".into());
    }
    for b in p.bindings.iter() {
        let resource = match linked_literal(p, &b, links) {
            Some(StyleValue::GridColumns(_)) => "a grid template",
            Some(StyleValue::Inset(_)) => "a safe-area inset",
            Some(StyleValue::Math(_)) => "a calculated length",
            // Standalone translation also lacks the session's text transformation.
            _ if crate::style_selection::typography_style(&b)
                || b.is_style(crate::vocab::StyleId::TextTransform) =>
            {
                "measurement typography"
            }
            _ => continue,
        };
        return Err(format!("{resource} requires a Contract session; use boot"));
    }
    scene::<{ u32::MAX }>(
        p,
        space,
        lookup,
        scan,
        links,
        false,
        &mount_order(p, links.regions),
    )
}

pub(super) fn scene<const SELECT: u32>(
    p: &Plan,
    space: Constraints,
    lookup: impl Fn(&str) -> Option<Lower>,
    scan: &mut code::Scan,
    links: Links,
    defer_properties: bool,
    nodes: &[NodesId],
) -> Result<Vec<u8>, String> {
    let mut indices = vec![0; p.nodes.len()];
    let mut program = LayoutProgram::new(space);
    for (index, &id) in nodes.iter().enumerate() {
        let n = p.node(id);
        let key = super::ordinal("node", catalog::NODES, n.node_type.into());
        let kind = match lookup(&key) {
            Some(Lower::Node(kind)) => kind,
            _ if links.property_mask & crate::CONTROLS != 0 => LayoutKind::Container,
            _ => return Err(key),
        };
        indices[id.0 as usize] = index as u32;
        let parent = n.parent.map(|p| indices[p.0 as usize]);
        let mut text = None;
        let mut rules = vec![StyleRule::initial_content_box()];
        if SELECT & crate::PROPERTY_WORDS != 0 {
            crate::tags::defaults::<false>(p, &n, &mut rules);
        }
        for binding_id in n.bindings.iter() {
            let b = p.binding(binding_id);
            if defer_properties || SELECT & crate::LISTS != 0 && crate::implicit_control_size(&b) {
                continue;
            }
            let key = binding_name(&b);
            let v = scan.literal(&p.code_at(b.expr)).map_err(|e| match e {
                code::ExpressionError::Opcode(op) => format!("translation lacks opcode.{op:?}"),
                code::ExpressionError::Shape => format!("invalid literal expression for {key}"),
            })?;
            match lookup(&key)
                .and_then(|rule| binding::<SELECT>(p, &b, rule, v, links))
                .or_else(|| {
                    (links.property_mask & crate::CONTROLS != 0).then_some(Binding::NoLayout)
                })
                .ok_or(key)?
            {
                Binding::NoLayout | Binding::Paint(..) => {}
                Binding::Clear(property) => rules.retain(|r| r.property != property),
                Binding::Text(s) => text = Some(s),
                Binding::Style(property, value) | Binding::Linked(property, value) => {
                    rules.push(StyleRule {
                        selector: Default::default(),
                        specificity: 0,
                        order: rules.len() as u32,
                        property,
                        operand: StyleOperand::binding(value, b.written),
                    })
                }
            }
        }
        if SELECT & crate::LISTS != 0 && links.property_mask & crate::LISTS != 0 {
            crate::lists::cells::rules(p, id, &links, &mut rules);
        }
        let kind = if let Some(progress) = crate::sites::progress(p, &n) {
            progress
        } else if let Some(control) = crate::sites::form_control(p, &n) {
            control
        } else if let Some(view) = crate::sites::view_kind(p, &n) {
            view
        } else {
            match kind {
                LayoutKind::Text
                    if links.property_mask & crate::CONTROLS != 0
                        && nodes.iter().any(|&other| p.node(other).parent == Some(id))
                        && !crate::sites::literal_prop(
                            p,
                            &n,
                            crate::vocab::PropId::SemanticTag,
                        )
                        .is_some_and(|tag| p.str(tag) == "time") =>
                {
                    LayoutKind::Container
                }
                LayoutKind::Text if text.is_none() => LayoutKind::AbsentText,
                _ if crate::sites::button(p, &n) => LayoutKind::Button,
                _ if crate::sites::button_box(p, &n) => LayoutKind::ButtonBox,
                _ => kind,
            }
        };
        program
            .push(kind, parent, text.map_or("", |id| p.str(id)), &rules)
            .map_err(|e| format!("style: {e:?}"))?;
    }
    program
        .compile()
        .map_err(|e| format!("core descriptor: {e:?}"))
}

fn resolve_theme_literal(
    plan: &Plan,
    binding: &BindingsRow,
    theme: Option<crate::ThemeLink>,
    value: exact_plan::Value,
) -> exact_plan::Value {
    match theme {
        Some(t) => (t.themed)(plan, &[], Field::HostStyle(binding.id), value),
        None => value,
    }
}

/// Parents precede children, with siblings in declared order on the validated plan.
pub fn mount_order(p: &Plan, regions: Option<RegionLinks>) -> Vec<NodesId> {
    schedule(p, regions).0
}
/// The marker follows the first `cut` static mounts, before any trailing sibling.
/// Only the region link computes an interval; admission has refused a plan with a
/// region and none.
pub(super) fn schedule(
    p: &Plan,
    regions: Option<RegionLinks>,
) -> (Vec<NodesId>, Option<(NodesId, usize)>) {
    let span = regions.and_then(|r| (r.interval)(p));
    let nodes = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm.is_none())
        .map(|(i, n)| (NodesId(i as u32), n.parent, n.order));
    exact_core::keyed::schedule::schedule(nodes, span)
}
