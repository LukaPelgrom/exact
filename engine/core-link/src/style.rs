//! The current engine's style parser, answering for one declaration. A generated
//! product never links it: the generator bakes its answers into the product's style
//! link, and only the dynamic loader calls it at run time.
//!
//! The kernel's row setter reads what a metric column decides from the process's one
//! switch (`exact_kernel_style::style::metrics::column`): a metric the compiler names
//! (`metrics::of`, `metrics::text`) and a base length (`scale::text`, under the theme
//! reader). No answer here comes from that read. [`parse`] refuses a value a column
//! decides; [`metric`], and the parser of a session's links, first write it as a named
//! column has it ([`in_column`]), and the setter then reads a value no column decides.
use super::{Declaration, Direction, StyleValue};
use exact_core_plan::{presentation::UIKIT_GROUPED_ROW_INSET, supports_colour_roles, BindingKey};
use exact_kernel_style::style::{metrics::Column, roles, theme::typeface};
use exact_kernel_style::{ColorValue, StyleId, StyleProps};
use exact_plan::{BindingsRow, Plan, Value};
use std::collections::BTreeSet;

#[path = "box_values.rs"]
mod box_values;
#[path = "math.rs"]
pub mod math;
#[path = "paint_values.rs"]
pub(crate) mod paint_values;
#[path = "theme_batch.rs"]
pub(crate) mod theme_batch;

pub(crate) fn line_height_reader(p: &Plan) -> &'static str {
    if exact_core_plan::LineHeights::needs_theme(p) {
        "Some(exact_core_plan::LineHeights::with_theme(exact_core_plan::themed_line_height))"
    } else {
        "Some(exact_core_plan::LineHeights::PLAIN)"
    }
}

/// Parse represented fields with the same row setter as the current engine.
/// A valid row with additional context or precision stays outside the admission domain,
/// and so does a value a metric column decides: no column is given here.
pub fn parse(plan: &Plan, binding: &BindingsRow, value: &Value) -> Option<Declaration> {
    parse_with_roles(plan, binding, value, supports_colour_roles(None))
}

fn safe_area(value: &Value, column: Column) -> Option<Declaration> {
    use exact_kernel_style::safe_area::Policy;
    let auto = exact_core_plan::vocab::safe_area_padding(column);
    Some(Declaration::Set(
        match Policy::from_plan(value.as_str()?, auto)? {
            Policy::Ignore(p) => StyleValue::Keyword(p.bits()),
            Policy::Padding(edges) => StyleValue::SafePadding(edges),
            Policy::Additional(waiver, edges) => StyleValue::SafeAdjustment(waiver.bits(), edges),
            Policy::Controller(waiver, edges) => {
                StyleValue::ControllerAdjustment(waiver.bits(), edges)
            }
        },
    ))
}

// A class choice can omit the list padding on one arm. The product
// evaluates that arm through the parser instead of the literal metric link.
pub(super) fn product_literal(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
    literal_colours: bool,
) -> Option<Declaration> {
    if b.is_style(StyleId::SafeArea) {
        return safe_area(value, column);
    }
    let allow_roles = !literal_colours && supports_colour_roles(None);
    if !b.written && value.as_str() == Some("-exact-grouped-list-bottom") {
        return metric_with_roles(plan, b, value, column, allow_roles);
    }
    parse_with_roles(plan, b, value, allow_roles)
}

// A bound disabled state can select a grouped colour metric as well as a role.
pub(super) fn ios_literal(plan: &Plan, b: &BindingsRow, value: &Value) -> Option<Declaration> {
    product_literal(plan, b, value, Column::Ios, true).or_else(|| {
        match StyleId::from_bit(b.id.into())? {
            StyleId::TextColor | StyleId::TintColor if !b.written => {
                metric_literal_colours(plan, b, value, Column::Ios)
            }
            _ => None,
        }
    })
}

pub(crate) fn parse_with_roles_and_themes(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<(Declaration, Vec<Box<str>>)> {
    use exact_kernel_style::style::{metrics, scale, theme};
    // The setter reads a metric's name in the process's column, whoever wrote the row.
    if value.as_str().and_then(metrics::sheet).is_some() {
        return None;
    }
    // Reject any fallback to the process scale. The column reader substitutes
    // lengths before the setter runs.
    let (declaration, read) = theme::recorded(|| set(plan, binding, value, allow_roles));
    if read.iter().any(|name| scale::is_base(name)) {
        return None;
    }
    declaration.map(|decl| (decl, read))
}

pub(crate) fn parse_with_roles(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<Declaration> {
    parse_with_roles_and_themes(plan, binding, value, allow_roles).map(|(decl, _)| decl)
}

/// `value` as `column` has it, where a column decides it: a metric the compiler names on
/// a row it implied, or the base lengths a row that takes a length names, whole or inside
/// a math function. `None` where no column decides the value or `column` gives it none.
pub(super) fn in_column(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Value> {
    use exact_kernel_style::style::{metrics, scale, theme, StyleValue as K};
    let id = StyleId::from_bit(u32::from(b.id))?;
    let text = value.as_str()?;
    if let Some(metric) = metrics::sheet(text) {
        if b.written {
            return None;
        }
        let val = match (column, metric.row.name) {
            (Column::Ios, "grouped-row-inset" | "grouped-row-padding-end") => {
                metrics::MetricValue::Number(f64::from(UIKIT_GROUPED_ROW_INSET) + metric.inset)
            }
            _ => metric.value(column),
        };
        if column == Column::Mac && id == StyleId::BackgroundColor {
            // The named Mac surface is a tint over the window or sheet. Its
            // opaque fallback is for hosts that cannot resolve the name.
            let surface = match metric.row.name {
                "grouped-card-fill" => Some((
                    "-exact-secondary-grouped-background",
                    "light-dark(#00000008, #ffffff08)",
                )),
                "grouped-ground" | "grouped-page-ground" => {
                    Some(("-exact-grouped-background", "transparent"))
                }
                _ => None,
            };
            if let Some((role, default)) = surface {
                let themed = plan
                    .theme
                    .iter()
                    .any(|r| plan.str(r.role).eq_ignore_ascii_case(role));
                return Some(Value::str(if themed { role } else { default }));
            }
        }
        if matches!(val, metrics::MetricValue::Text("unset")) {
            return Some(Value::Option(None));
        }
        return Some(match metrics::as_written(id, val)? {
            K::Number(n) => Value::Number(n),
            K::Text(s) => Value::str(&s),
            K::Auto => Value::str("auto"),
            K::Percent(n) => Value::str(&format!("{n}%")),
            _ => return None,
        });
    }
    if !theme::admits(theme::Kind::Length, id) {
        return None;
    }
    // A name the design defines is the design's in every column.
    let base = |word: &str| {
        let value = scale::of(word, column)?;
        let own = plan.theme.iter().any(|row| plan.str(row.name) == word);
        (!own).then(|| scale::css(value))
    };
    let text = text.trim();
    base(text)
        .or_else(|| match exact_core_plan::theme_fixed_scalar(plan, text) {
            Some((1, name)) => base(name),
            _ => None,
        })
        .or_else(|| theme::math_with(text, base))
        .map(|text| Value::str(&text))
}

/// Resolve `ColorValue::Role(id)` under literal-colour Apple links (`!allow_roles`),
/// checking fixed literal `plan.theme` role overrides first (e.g. `AccentColor` in `app.forma`,
/// `LLP 1258.003` D3) before falling back to `roles::role_pair(id, Column::Apple)`.
pub(super) fn resolve_role_pair(plan: &Plan, role_id: u8) -> Option<[u32; 2]> {
    let info = roles::role_of(role_id)?;
    fixed_role_pair(plan, info.name).or_else(|| apple_pair(role_id))
}

/// Leave the window's system tint intact unless the app overrides the role.
pub fn app_accent(plan: &Plan) -> Option<[u32; 2]> {
    fixed_role_pair(plan, "AccentColor")
}

fn fixed_role_pair(plan: &Plan, role: &str) -> Option<[u32; 2]> {
    plan.theme
        .iter()
        .find(|r| r.slices.len == 0 && plan.str(r.role).eq_ignore_ascii_case(role))
        .and_then(|r| literal_role(plan, plan.str(r.name)))
}

fn literal_role(plan: &Plan, name: &str) -> Option<[u32; 2]> {
    let lit = (super::THEME.colour)(plan, name)?;
    let mut patch = StyleProps::default();
    let b = BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: StyleId::TextColor as u16,
        expr: exact_plan::Code { offset: 0, len: 0 },
        written: true,
    };
    set_binding_style(&mut patch, &b, &Value::str(lit), plan).ok()?;
    literal_pair(patch.text_color)
}

fn literal_pair(colour: ColorValue) -> Option<[u32; 2]> {
    fixed_or_pair(colour, |c| [c; 2], core::convert::identity)
}

fn fixed_or_pair<T>(colour: ColorValue, fixed: fn(u32) -> T, pair: fn([u32; 2]) -> T) -> Option<T> {
    match colour {
        ColorValue::Fixed(c) => Some(fixed(c.0)),
        ColorValue::LightDark(l, d) => Some(pair([l.0, d.0])),
        _ => None,
    }
}

fn apple_pair(role_id: u8) -> Option<[u32; 2]> {
    literal_pair(roles::role_pair(role_id, roles::Column::Apple))
}

fn palette_role(plan: &Plan, role: u8) -> Option<[u32; 3]> {
    let name = roles::role_of(role)?.name;
    let mut matches = plan
        .theme
        .iter()
        .filter(|r| plan.str(r.role).eq_ignore_ascii_case(name));
    if let Some(row) = matches.next() {
        if row.slices.len != 0 || matches.next().is_some() {
            return None;
        }
        let [light, dark] = literal_role(plan, plan.str(row.name))?;
        return Some([light, dark, 0]);
    }
    let [light, dark] = apple_pair(role)?;
    Some([light, dark, u32::from(role) + 1])
}

/// Pack a CSS `grid-column` / `grid-row` placement (`GridPlacement`) into two `u32` words
/// (`0 = Auto`, `(1<<30) | (line as u16)`, `(2<<30) | span`), refusing named lines (`LLP 1258.003` D3).
fn pack_grid_placement(text: &str) -> Option<[u32; 2]> {
    use exact_kernel_style::style::grid::{GridLine, GridPlacement};
    let parsed = GridPlacement::parse(text)?;
    let pack_line = |line: &GridLine| -> Option<u32> {
        match *line {
            GridLine::Auto => Some(0),
            GridLine::Line(n) if n != 0 => Some((1u32 << 30) | u32::from(n as u16)),
            GridLine::Span(n) if n != 0 => Some((2u32 << 30) | u32::from(n)),
            _ => None,
        }
    };
    Some([pack_line(&parsed.start)?, pack_line(&parsed.end)?])
}

/// The row setter's answer for one declaration, read in whatever column the process
/// shows: only [`parse`] calls it, for a value no column decides.
fn set(
    plan: &Plan,
    binding: &BindingsRow,
    value: &Value,
    allow_roles: bool,
) -> Option<Declaration> {
    use exact_core::style_ir::{
        literal::{value_in, Literal},
        StylePropId,
    };
    use exact_kernel_style::{style::relative::Unit, RowValue, StyleId as K};
    let id = K::from_bit(u32::from(binding.id))?;
    if id == K::RotateAxis {
        return None;
    }
    if id == K::Rotate {
        let (axis, degrees) = super::paint::rotation(value)?;
        if unsets(binding.id, value) {
            return Some(Declaration::Paint(super::paint::PaintOp::clear_rotation()));
        }
        return Some(Declaration::Paint(super::paint::PaintOp::rotation(
            axis.map(f32::to_bits),
            degrees.to_bits(),
        )));
    }
    if matches!(id, K::Transition | K::LayoutTransition) {
        use super::paint::PaintOp;
        use exact_core_plan::presentation::{css_declaration, layout_duration, transition_text};
        let text = transition_text(value)?;
        return if text == "none" {
            Some(Declaration::Paint(PaintOp::skip_transition(
                id == K::LayoutTransition,
            )))
        } else if id == K::Transition {
            css_declaration(plan, binding, value)
        } else {
            Some(layout_duration(text).map_or(Declaration::Clear, |s| {
                Declaration::Paint(PaintOp::layout_duration(s.to_bits()))
            }))
        };
    }
    if id == K::ControlSize || id == K::ControlCornerStyle {
        let prop = if id == K::ControlSize {
            StylePropId::CONTROL_SIZE
        } else {
            StylePropId::CONTROL_CORNER_STYLE
        };
        return value_in(prop, Literal::Str(value.as_str()?), None).map(Declaration::Set);
    }
    if id == K::SafeArea {
        return safe_area(value, Column::Web);
    }
    if matches!(id, K::GridColumn | K::GridRow) {
        if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
            return Some(Declaration::Clear);
        }
        let pair = match value {
            Value::Number(n) => pack_grid_placement(&exact_num::Shortest(*n).to_string()),
            _ => pack_grid_placement(value.as_str()?),
        }?;
        return Some(Declaration::Set(StyleValue::GridPlacement(pair)));
    }
    if matches!(id, K::Width | K::Height) {
        if let Some(word) = value.as_str().map(str::trim) {
            let intrinsic = ["min-content", "max-content", "fit-content"];
            if let Some(index) = intrinsic
                .iter()
                .position(|name| word.eq_ignore_ascii_case(name))
            {
                return Some(Declaration::Set(StyleValue::Keyword(index as u16)));
            }
        }
    }
    if id == K::GridTemplateColumns {
        let word = value.as_str()?;
        let offset = super::grid_template_id::<true>(plan, binding, word)?;
        super::grid::tracks(word)?;
        return Some(Declaration::Set(StyleValue::GridColumns(offset)));
    }
    if id == K::SymbolPalette {
        let mut patch = StyleProps::default();
        set_binding_style(&mut patch, binding, value, plan).ok()?;
        let RowValue::SymbolPalette(palette) = patch.get(id) else {
            return None;
        };
        let mut colors = Vec::new();
        for color in &palette.0 {
            colors.push(match *color {
                ColorValue::Fixed(c) => [c.0, c.0, 0],
                ColorValue::LightDark(l, d) => [l.0, d.0, 0],
                ColorValue::Role(role) => palette_role(plan, role)?,
                _ => return None,
            });
        }
        return Some(Declaration::Palette(colors.into()));
    }
    let platform_fallback = |colour| match colour {
        ColorValue::Platform(id) if !allow_roles => Some(roles::platform(id)?.fallback),
        c => Some(c),
    };
    if matches!(id, K::BackgroundImage | K::BoxShadow) {
        use super::paint::{ShadowColour, ShadowLayer, ShadowList};
        if matches!(value, Value::Option(None)) {
            return Some(Declaration::Clear);
        }
        let mut patch = StyleProps::default();
        set_binding_style(&mut patch, binding, value, plan).ok()?;
        if id == K::BackgroundImage {
            return paint_values::gradient(&patch.background_image).map(Declaration::Gradient);
        }
        if !patch.mask.has(id) {
            return None;
        }
        let layers = patch.box_shadow.shadows();
        if layers.is_empty() {
            return Some(Declaration::EmptyShadow);
        }
        let layers = layers
            .iter()
            .map(|s| {
                Some(ShadowLayer {
                    colour: match s.color {
                        ColorValue::Role(id) if !allow_roles => {
                            ShadowColour::Pair(resolve_role_pair(plan, id)?)
                        }
                        c => fixed_or_pair(
                            platform_fallback(c)?,
                            ShadowColour::Fixed,
                            ShadowColour::Pair,
                        )?,
                    },
                    geometry: [s.offset.x, s.offset.y, s.blur, s.spread].map(f32::to_bits),
                    inset: s.inset,
                })
            })
            .collect::<Option<Box<[_]>>>()?;
        return Some(Declaration::Shadows(ShadowList::new(layers)));
    }
    if matches!(id, K::Animation | K::ExitAnimation) {
        return paint_values::parse_keyframe_anim(plan, id, value);
    }
    if let Some(field) = super::paint::field(id.name()) {
        if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
            return Some(Declaration::Clear);
        }
        return paint_values::parse(plan, binding, id, field, value, allow_roles)
            .map(Declaration::Paint);
    }
    let box_property = super::style_operand(id).filter(|&p| box_values::supports(p));
    // Read a computed percentage from its original text before the row setter
    // narrows it to f32. Authored dimensions still go through box_values.
    if box_property.is_some()
        && id.codec() == exact_kernel_style::StyleCodec::Dimension
        && value.as_str().is_some_and(|s| s.trim_end().ends_with('%'))
        && super::binding_closed_values(plan, binding, |_| Some(())).is_none()
    {
        return super::parse_scalar_open(plan, binding, value);
    }
    let keyword: Option<fn(&StyleProps) -> u16> = match id {
        K::WhiteSpace => Some(|p| p.white_space as u16),
        K::TextOverflow => Some(|p| p.text_overflow as u16),
        K::TextDecorationLine => Some(|p| p.text_decoration_line as u16),
        K::OverflowWrap => Some(|p| p.overflow_wrap as u16),
        K::Hyphens => Some(|p| p.hyphens as u16),
        K::TextWrapStyle => Some(|p| p.text_wrap_style as u16),
        K::FieldSizing => Some(|p| p.field_sizing as u16),
        K::TextBoxTrim => Some(|p| p.text_box_trim as u16),
        K::TextBoxEdge => Some(|p| p.text_box_edge as u16),
        K::FontStyle => Some(|p| p.font_style as u16),
        K::FontFamily => Some(|p| p.font_family),
        K::FontVariantNumeric => Some(|p| p.font_variant_numeric.into()),
        K::TextAlign => Some(|p| p.text_align as u16 + 1),
        K::TextColor
        | K::FontSize
        | K::LineHeight
        | K::FontWeight
        | K::Direction
        | K::PlaceholderColor
        | K::PointerEvents
        | K::ScrollbarWidth
        | K::ScrollSnapType
        | K::ScrollSnapStop
        | K::ScrollSnapAlign
        | K::AspectRatio
        | K::LetterSpacing
        | K::LineClamp => None,
        _ if box_property.is_some() => None,
        _ => return None,
    };
    // A bound grid loses a text's first-line baseline. An unset or invalid
    // keyword could change which solver the product needs.
    if id == K::Display && !matches!(value.as_str(), Some("block" | "flex" | "none")) {
        return None;
    }
    if id == K::OverflowX && !matches!(value.as_str(), Some("auto" | "scroll")) {
        return None;
    }
    let ink = value
        .as_str()
        .filter(|_| id == K::TextColor)
        .and_then(|name| (super::THEME.colour)(plan, name))
        .map(Value::str);
    let value = ink.as_ref().unwrap_or(value);
    if let Some(text) = value.as_str() {
        // Contextual lookups require a selected theme or a host colour receipt, except fixed
        // `family` theme tokens (`kind == 6`) resolved directly onto `plan.stacks`.
        let lower = text.to_ascii_lowercase();
        let fixed_family_token = id == K::FontFamily
            && plan.theme.iter().any(|r| {
                r.kind == 6
                    && r.slices.len == 0
                    && plan.str(r.role).is_empty()
                    && plan.str(r.name) == text.trim()
            });
        if lower.contains("color(--")
            || text.contains("-exact-platform-color(")
            || (box_property.is_some_and(|p| {
                p.border_width_side().is_none() || lower.trim() != "-exact-hairline"
            }) && lower.contains("-exact-")
                && !lower.contains("env(-exact-")
                && !lower.contains("var(--exact-safe-area-inset-")
                && !exact_kernel_style::style::env::reads_bar_inset(&lower)
                && !exact_kernel_style::style::env::reads_local_region(&lower)
                && !exact_kernel_style::style::env::reads_window_insets(&lower)
                && !lower.contains(exact_kernel_style::style::env::KEYBOARD_BOTTOM))
            || (!fixed_family_token
                && exact_kernel_style::style::theme::names(text.trim())
                && roles::role(text).is_none())
        {
            return None;
        }
    }
    if id == K::FontFamily
        && value
            .as_str()
            .is_some_and(|s| exact_core_plan::inherits_family(binding, s))
    {
        return Some(Declaration::Set(StyleValue::Auto));
    }
    // A branch that leaves no value removes the declaration, as an authored clear does.
    if matches!(value, Value::Option(None)) || unsets(binding.id, value) {
        return Some(Declaration::Clear);
    }
    math::link_segments();
    let mut patch = StyleProps::default();
    if set_binding_style(&mut patch, binding, value, plan).is_err() {
        if id == K::PlaceholderColor {
            return None;
        }
        let mut shown = String::new();
        exact_plan::value::untyped_json(value, &mut shown);
        return Some(Declaration::Invalid(format!(
            "invalid {} value {shown}; unset",
            id.name().replace('_', "-")
        )));
    }
    if !patch.mask.has(id) {
        return None;
    }
    if id == K::PlaceholderColor {
        let RowValue::ColorValue(colour) = patch.get(id) else {
            return None;
        };
        return literal_pair(colour).map(Declaration::PlaceholderColour);
    }
    if let Some(p) = box_property {
        return box_values::lower(p, id, &patch, value)
            .filter(|v| !p.scroll_spacing() || !matches!(v, StyleValue::Math(_)))
            .map(Declaration::Set);
    }
    let typed = match id {
        K::TextColor => match patch.text_color {
            ColorValue::Role(id) if allow_roles => StyleValue::ColorRole(id + 1),
            ColorValue::Role(id) => StyleValue::ColorPair(resolve_role_pair(plan, id)?),
            c => {
                let literal = match c {
                    ColorValue::Wide(_) => c.fallback(),
                    _ => platform_fallback(c)?,
                };
                fixed_or_pair(literal, StyleValue::Color, StyleValue::ColorPair)?
            }
        },
        K::PointerEvents => match patch.get(id) {
            RowValue::Enum(word @ ("auto" | "none")) => {
                StyleValue::Keyword(u16::from(word == "auto"))
            }
            _ => return None,
        },
        K::ScrollbarWidth | K::ScrollSnapType | K::ScrollSnapStop | K::ScrollSnapAlign => {
            let RowValue::Enum(word) = patch.get(id) else {
                return None;
            };
            value_in(super::style_operand(id)?, Literal::Str(word), None)?
        }
        K::AspectRatio => {
            let raw = match value {
                Value::Number(n) => Some(Literal::Number(*n)),
                _ => value.as_str().map(Literal::Str),
            };
            if let Some(ratio) = raw.and_then(|v| value_in(StylePropId::ASPECT_RATIO, v, None)) {
                return Some(Declaration::Set(ratio));
            }
            match patch.get(id) {
                RowValue::AspectRatio(r) => match (r.auto, r.ratio) {
                    (true, None) => StyleValue::Auto,
                    (false, Some([w, h])) => StyleValue::Ratio([w.to_bits(), h.to_bits()]),
                    (true, Some([w, h])) => StyleValue::AutoRatio([w.to_bits(), h.to_bits()]),
                    (false, None) => return None,
                },
                _ => return None,
            }
        }
        K::LetterSpacing => match patch.relative.get(id) {
            Some((Unit::Rem, n)) if n.is_finite() => StyleValue::Rem(n.to_bits()),
            Some((Unit::Em, n)) => StyleValue::Em(n.to_bits()),
            Some(_) => return None,
            None => StyleValue::Factor(patch.letter_spacing.to_bits()),
        },
        K::LineClamp => StyleValue::Integer(patch.line_clamp),
        // A relative row holds a provisional length until the host supplies its body size.
        K::LineHeight | K::FontSize => match patch.relative.get(id) {
            Some((Unit::FontMath(expr), _)) => {
                StyleValue::Math(math::intern(exact_kernel_style::Dimension::Compare(expr)))
            }
            Some((Unit::Viewport(axis), amount)) => StyleValue::Math(math::intern(
                exact_kernel_style::Dimension::Viewport(axis, amount),
            )),
            Some((Unit::Rem, n)) if n >= 0. && n.is_finite() => StyleValue::Rem(n.to_bits()),
            Some((Unit::Em, n)) if n >= 0. && n.is_finite() => StyleValue::Factor(n.to_bits()),
            _ if id == K::LineHeight => match patch.line_height {
                exact_kernel_style::LineHeight::Normal => StyleValue::Auto,
                exact_kernel_style::LineHeight::Number(n) if n.is_finite() && n >= 0. => {
                    StyleValue::Factor(n.to_bits())
                }
                exact_kernel_style::LineHeight::Length(n) => {
                    exact_core::style_ir::literal::pixel_line_height(n)?
                }
                _ => return None,
            },
            Some((Unit::TextStyle(i), 1.)) => StyleValue::NamedFont(u16::from(i)),
            Some((Unit::TextStyleAtMost(i), cap)) => {
                StyleValue::CappedFont(u16::from(i), cap.to_bits())
            }
            Some(_) => return None,
            None => value_in(
                StylePropId::FONT_SIZE,
                Literal::Number(f64::from(patch.font_size)),
                None,
            )?,
        },
        K::FontWeight if (1..=1000).contains(&patch.font_weight) => {
            StyleValue::Keyword(patch.font_weight)
        }
        K::Direction => StyleValue::Direction(match patch.direction {
            exact_kernel_style::Direction::Ltr => Direction::Ltr,
            exact_kernel_style::Direction::Rtl => Direction::Rtl,
        }),
        _ => StyleValue::Keyword(keyword?(&patch)),
    };
    Some(Declaration::Set(typed))
}

/// What a column decides, for a session in `column`: a metric the compiler names or a
/// base length an author names, as that column has it. A product embeds only the
/// representable answers for its own literals, one for each column that has one.
pub fn metric(plan: &Plan, b: &BindingsRow, value: &Value, column: Column) -> Option<Declaration> {
    metric_with_roles(plan, b, value, column, supports_colour_roles(Some(column)))
}

pub(super) fn appkit_metric(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    // A grouped card uses the Mac surface and the gap between rows.
    // Its list still shares the other Apple layout metrics.
    let column = match (column, b.written, value.as_str()) {
        (Column::Web, false, Some(text)) if text.starts_with("-exact-grouped-row-inset") => {
            Column::Mac
        }
        (
            Column::Web,
            false,
            Some(
                "-exact-grouped-card-fill"
                | "-exact-grouped-symbol-tint"
                | "-exact-grouped-checkmark-tint"
                | "-exact-grouped-card-radius"
                | "-exact-grouped-separator-gap"
                | "-exact-grouped-card-inset"
                | "-exact-grouped-row-padding-end"
                | "-exact-grouped-row-padding-block"
                | "-exact-grouped-row-min-height"
                | "-exact-grouped-page-ground"
                | "-exact-grouped-ground",
            ),
        ) => Column::Mac,
        _ => column,
    };
    metric_literal_colours(plan, b, value, column)
}

pub(super) fn metric_literal_colours(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    metric_with_roles(plan, b, value, column, false)
}

pub(super) fn parse_in_column(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
) -> Option<Declaration> {
    if b.is_style(StyleId::SafeArea) {
        return safe_area(value, column);
    }
    let allow_roles = supports_colour_roles(Some(column));
    match in_column(plan, b, value, column) {
        Some(written) => parse_metric(plan, b, value, &written, column, allow_roles),
        None => parse_with_roles(plan, b, value, allow_roles),
    }
}

fn parse_metric(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    written: &Value,
    column: Column,
    allow_roles: bool,
) -> Option<Declaration> {
    if b.id == StyleId::TextAlign as u16 && matches!(written, Value::Option(None)) {
        return Some(Declaration::Set(StyleValue::UNSET_ALIGNMENT));
    }
    // A template symbol can inherit its view's live tint even when text uses
    // literal colours. Keep explicit theme colours on the usual path.
    let symbol_tint = !b.written
        && matches!(
            value.as_str(),
            Some("-exact-grouped-symbol-tint" | "-exact-grouped-checkmark-tint")
        )
        && b.id == StyleId::TextColor as u16
        && written.as_str() == Some("AccentColor")
        && !plan
            .theme
            .iter()
            .any(|r| plan.str(r.role).eq_ignore_ascii_case("AccentColor"));
    let parsed = parse_with_roles(plan, b, written, allow_roles || symbol_tint)?;
    use exact_core::style_ir::StylePropId as P;
    use exact_kernel_style::style::metrics;
    let Declaration::Set(length @ (StyleValue::Length(_) | StyleValue::Points(_))) = &parsed else {
        return Some(parsed);
    };
    let id = StyleId::from_bit(u32::from(b.id))?;
    let resolved = match (value.as_str()?, super::style_operand(id)) {
        ("-exact-grouped-card-inset", Some(P::MARGIN_LEFT | P::MARGIN_RIGHT))
        | (
            "-exact-grouped-section-top-first" | "-exact-grouped-section-top",
            Some(P::MARGIN_TOP),
        ) => StyleValue::ControllerMargin(length.length(0).ok()??),
        ("-exact-grouped-label-inset", Some(P::PAD_LEFT | P::PAD_RIGHT))
            if column == Column::Ios =>
        {
            let metrics::MetricValue::Number(card) =
                metrics::named("-exact-grouped-card-inset")?.ios
            else {
                return None;
            };
            StyleValue::ControllerPadding(
                exact_core::layout_seam::point_units(card as f32).ok()?,
                UIKIT_GROUPED_ROW_INSET * 64,
            )
        }
        _ => return Some(parsed),
    };
    Some(Declaration::Set(resolved))
}

pub(super) fn metric_with_roles(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    column: Column,
    allow_roles: bool,
) -> Option<Declaration> {
    let id = StyleId::from_bit(u32::from(b.id))?;
    let is_paint = super::paint::field(id.name()).is_some();
    let length = !is_paint && super::style_operand(id)?.font_relative_length();
    let written = in_column(plan, b, value, column);
    // A ramp can be written directly or supplied by the selected column.
    if length {
        use exact_kernel_style::style::relative::{named_length, Unit};
        let text = written.as_ref().unwrap_or(value).as_str();
        if let Some(Unit::Ramp(index)) = text.and_then(named_length) {
            return Some(Declaration::Set(StyleValue::LengthRamp(index)));
        }
    }
    let written = written?;
    let row_length = length
        && !b.written
        && value
            .as_str()
            .and_then(exact_kernel_style::style::metrics::sheet)
            .is_some();
    match parse_metric(plan, b, value, &written, column, allow_roles)? {
        d @ Declaration::Clear => Some(d),
        d @ Declaration::Paint(_) if is_paint => Some(d),
        d @ Declaration::Set(StyleValue::Em(_)) if row_length => Some(d),
        d @ Declaration::Set(StyleValue::Rem(_)) if id == StyleId::FontSize => Some(d),
        Declaration::Set(
            v @ (StyleValue::Length(_)
            | StyleValue::ControllerMargin(_)
            | StyleValue::ControllerPadding(..)
            | StyleValue::Points(_)
            | StyleValue::Calc(_)
            | StyleValue::Percent(_)
            | StyleValue::Auto
            | StyleValue::Keyword(_)
            | StyleValue::Factor(_)
            | StyleValue::Hairline
            | StyleValue::NamedFont(_)
            | StyleValue::CappedFont(..)
            | StyleValue::Color(_)
            | StyleValue::ColorPair(_)
            | StyleValue::ColorRole(_)),
        ) => Some(Declaration::Set(v)),
        _ => None,
    }
}

/// Whether `value` is a CSS-wide keyword that leaves row `id` unset.
pub(super) fn unsets(id: u16, value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        StyleId::from_bit(u32::from(id)).is_some_and(|style| {
            exact_kernel_style::StyleValue::text_unsets(text, style)
                || (style == StyleId::FontFamily
                    && ["revert", "revert-layer"]
                        .iter()
                        .any(|kw| text.trim().eq_ignore_ascii_case(kw)))
        })
    })
}

/// Parse one style binding of `plan` into `patch` without depending on `exact-runner`.
pub(super) fn set_binding_style(
    patch: &mut exact_kernel_style::StyleProps,
    binding: &BindingsRow,
    value: &Value,
    plan: &Plan,
) -> Result<exact_kernel_style::StyleId, ()> {
    use exact_kernel_style::{style, StyleCodec, StyleValue};
    if binding.written
        && value
            .as_str()
            .is_some_and(|t| style::metrics::sheet(t).is_some())
    {
        return Err(());
    }
    if let Some(text) = value.as_str() {
        if text.contains("-exact-platform-color(") && !plan.strings.iter().any(|s| s == text) {
            return Err(());
        }
    }
    let has_profile_fn = value.as_str().is_some_and(|t| {
        t.as_bytes()
            .windows(8)
            .any(|w| w.eq_ignore_ascii_case(b"color(--"))
    });
    let _profiles =
        (has_profile_fn || (!plan.theme.is_empty() && !plan.profiles.is_empty())).then(|| {
            style::profiled::declarations(
                plan.profiles
                    .iter()
                    .map(|r| (plan.str(r.name), plan.str(r.src), plan.str(r.intent))),
            )
        });
    let _theme = (!plan.theme.is_empty() && value.is_str()).then(|| theme_batch::bind(plan));
    let style = StyleId::from_bit(u32::from(binding.id)).ok_or(())?;
    let input = match value {
        Value::Number(n) => {
            if style == StyleId::FontFamily
                && (!n.is_finite()
                    || n.fract() != 0.0
                    || *n < 0.0
                    || (*n as usize) >= plan.stacks.len())
            {
                return Err(());
            }
            StyleValue::Number(*n)
        }
        v @ exact_plan::str_value!() => match v.text() {
            t if style == StyleId::FontFamily => {
                let family = t.trim();
                if family.eq_ignore_ascii_case("initial") {
                    StyleValue::Number(f64::from(StyleProps::default().font_family))
                } else if style::theme::names(family) {
                    StyleValue::Text(family.into())
                } else {
                    StyleValue::Number(f64::from(font_stack(plan, family).ok_or(())?))
                }
            }
            t if style.codec() == StyleCodec::Dimension
                && t.trim_matches(['\t', '\n', '\u{c}', '\r', ' '])
                    .eq_ignore_ascii_case("auto") =>
            {
                StyleValue::Auto
            }
            t => match t
                .strip_suffix('%')
                .and_then(|p| exact_num::parse_f64(p).ok())
            {
                Some(p) => StyleValue::Percent(p),
                None => StyleValue::Text(t.into()),
            },
        },
        _ => return Err(()),
    };
    patch.set_dynamic(style, &input).map_err(|_| ())?;
    if binding.written {
        patch.written.set(style);
    } else {
        patch.written.clear(style);
    }
    Ok(style)
}

fn stack_keys(plan: &Plan) -> impl Iterator<Item = (String, u16)> + '_ {
    plan.stacks.iter().enumerate().map(|(id, stack)| {
        let names = stack.members.iter().map(|m| {
            let member = plan.stack_member(m);
            match member.family {
                Some(f) => (true, plan.str(plan.familie(f).name)),
                None => (false, member.kind.name()),
            }
        });
        (typeface::family_key(names), id as u16)
    })
}

fn font_stack(plan: &Plan, family: &str) -> Option<u16> {
    let key = typeface::family_key_of(family);
    if let Some((_, id)) = stack_keys(plan).find(|(k, _)| *k == key) {
        return Some(id);
    }
    exact_core_plan::generic_font_stack(family).map(|(_, index)| index)
}

#[cfg(test)]
thread_local! {
    pub(super) static THEME_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn plan_theme_table(plan: &Plan) -> exact_kernel_style::style::theme::Table {
    #[cfg(test)]
    THEME_BUILDS.set(THEME_BUILDS.get() + 1);
    use exact_kernel_style::style::theme::{self, Kind};
    use std::borrow::Cow;
    let stacks: Vec<_> = stack_keys(plan).collect();
    let stack = |family: &str| {
        let key = typeface::family_key_of(family);
        stacks.iter().find(|(k, _)| *k == key).map(|(_, id)| *id)
    };
    let mut entries = Vec::new();
    for row in &plan.theme {
        let Some(kind) = Kind::of(row.kind) else {
            continue;
        };
        let role = plan.str(row.role);
        if roles::role(role).is_some_and(roles::tint) {
            continue;
        }
        let varies = row.slices.len > 0;
        let raw = if varies {
            plan.str(plan.theme_slices[row.slices.start as usize].value)
        } else {
            plan.str(row.value)
        };
        let value = match kind {
            Kind::Type | Kind::Family => {
                typeface::entry(kind, raw, stack).map_or(Cow::Borrowed(raw), Cow::Owned)
            }
            _ => Cow::Borrowed(raw),
        };
        entries.push((plan.str(row.name), value, false, kind, varies));
        if kind == Kind::Color && !role.is_empty() {
            entries.push((role, Cow::Borrowed(raw), true, kind, varies));
        }
    }
    theme::kinded(
        entries
            .iter()
            .map(|(n, v, r, k, va)| (*n, v.as_ref(), *r, *k, *va)),
    )
}

// A calculation can keep its spelling when one of its theme inputs changes.
fn height_inputs(p: &Plan, b: &BindingsRow, v: &Value) -> Option<String> {
    use exact_kernel_style::style::theme;
    // Record the names before the host column substitutes its own base lengths.
    let (_, mut names) = theme::recorded(|| set(p, b, v, true));
    let word = v.as_str()?.trim();
    if names.is_empty() && word.bytes().all(|c| c.is_ascii_alphabetic()) && !word.is_empty() {
        names.push(word.into());
    }
    let mut guard = String::new();
    for name in names {
        // A later theme may give a keyword or a base length a new meaning.
        let scalar = exact_core_plan::theme_fixed_scalar(p, &name);
        guard.push_str(&format!(
            " && exact_core_plan::theme_fixed_scalar(p, {name:?}) == {scalar:?}"
        ));
    }
    Some(guard)
}

// A token can resolve to another binding's literal. Sort aliases after all
// authored values so the literal keeps its own declaration.
pub(super) fn guards(
    p: &Plan,
    b: &BindingsRow,
    v: &Value,
    reads_plan: &mut bool,
) -> Option<impl Iterator<Item = (bool, String)>> {
    let id = StyleId::from_bit(u32::from(b.id))?;
    let mut alias = None;
    let number = |n: f64| {
        format!(
            "matches!(v, exact_plan::Value::Number(n) if n.to_bits() == {})",
            n.to_bits()
        )
    };
    let guard = match v {
        Value::Option(None) => "matches!(v, exact_plan::Value::Option(None))".into(),
        Value::Number(n) => number(*n),
        s if id == StyleId::LineHeight => {
            let word = s.as_str()?.trim_ascii();
            let inputs = height_inputs(p, b, v)?;
            *reads_plan |= !inputs.is_empty();
            format!("v.as_str().map(str::trim_ascii) == Some({word:?}){inputs}")
        }
        s => {
            let raw = s.as_str()?;
            // Display consumes the keyword itself. A token's colour is never a display value.
            let resolved =
                exact_core_plan::theme_fixed_value(p, id, raw).filter(|_| id != StyleId::Display);
            // Both layout and paint pass the base name to the column reader.
            // Share its arm with direct uses instead of emitting one per alias.
            let mut word = raw;
            alias = match &resolved {
                // A number always selects the same declaration as its literal.
                // Give both the same key in the set of generated arms.
                Some(Value::Number(n)) => Some((false, number(*n))),
                Some(value) => {
                    let text = value.as_str()?;
                    if exact_kernel_style::style::scale::is_base(text) {
                        word = text;
                    }
                    (text != word).then(|| (true, format!("v.as_str() == Some({text:?})")))
                }
                None => None,
            };
            format!("v.as_str() == Some({word:?})")
        }
    };
    Some(std::iter::once((false, guard)).chain(alias))
}

/// A product needs the host reading even if a conditional overlay is absent
/// at boot. Keep the numeric expression in Contract and link its surrounding
/// CSS once. Match both delimiters again when the actual value arrives.
pub(super) struct LengthTemplate<'a> {
    pub prefix: &'a str,
    pub suffix: &'a str,
    pub subtract: bool,
    pub source: math::Source,
}

pub(super) fn open_lengths<'a>(
    plan: &'a Plan,
    binding: &BindingsRow,
    parse: fn(&Plan, &BindingsRow, &Value) -> Option<Declaration>,
) -> Option<Vec<LengthTemplate<'a>>> {
    use exact_plan::{Opcode, StrId};
    let mut out = Vec::new();
    let id = StyleId::from_bit(u32::from(binding.id))?;
    if !super::style_operand(id)?.accepts_math_input() {
        return Some(out);
    }
    let font = id == StyleId::FontSize;
    // A size clamps its negative values. Read the fixed part as an offset and clamp only the sum.
    let signed = BindingsRow {
        id: StyleId::Left as u16,
        ..*binding
    };
    let code = plan.code_at(binding.expr);
    let mut reader = exact_plan::bytes::Reader::new(&code);
    let mut prefix = None;
    while !reader.is_empty() {
        let (op, args) = exact_core_eval::instruction(&mut reader).ok()?;
        if op == Opcode::Str {
            let text = plan.str(StrId(args[0] as u32));
            if (font && text.contains('('))
                || text.starts_with("calc(")
                || matches!(text, "min(" | "max(")
            {
                prefix = Some(text);
            }
        }
        if op != Opcode::Concat {
            continue;
        }
        let Some(head) = prefix.take() else { continue };
        let mut tail = exact_plan::bytes::Reader::new(&code[reader.position()..]);
        let (Opcode::Str, args) = exact_core_eval::instruction(&mut tail).ok()? else {
            continue;
        };
        if exact_core_eval::instruction(&mut tail).ok()?.0 != Opcode::Concat
            || joins(&code, reader.position() + tail.position(), None) != Some(true)
        {
            continue;
        }
        let suffix = plan.str(StrId(args[0] as u32));
        if font {
            if let Some(tree) = exact_kernel_style::style::calc::font_size_template(head, suffix) {
                out.push(LengthTemplate {
                    prefix: head,
                    suffix,
                    subtract: false,
                    source: math::Source::FontTemplate(tree),
                });
            }
        } else if let Some(term) =
            length_template(head, suffix, |s| parse(plan, &signed, &Value::str(s)))
        {
            out.push(term);
        }
    }
    out.retain(|term| term.source.lower(&mut Vec::new()).is_some());
    Some(out)
}

/// Whether the math table of a product can hold the value.
pub(super) fn lowers(value: &Declaration) -> bool {
    let Declaration::Set(StyleValue::Math(id)) = value else {
        return true;
    };
    let source = math::Source::Dimension(*id, None);
    source.lower(&mut Vec::new()).is_some()
}

fn length_template<'a>(
    prefix: &'a str,
    suffix: &'a str,
    parse: impl FnOnce(&str) -> Option<Declaration>,
) -> Option<LengthTemplate<'a>> {
    use exact_kernel_style::style::{env::Edge, Dimension};
    use math::Combine;
    let subtract = prefix.ends_with(" - ");
    let (combine, fixed) = if prefix.starts_with("calc(") && suffix == "px)" {
        let base = prefix.strip_suffix(if subtract { " - " } else { " + " })?;
        (Combine::Sum, format!("{base})"))
    } else {
        let combine = match prefix {
            "min(" => Combine::Min,
            "max(" => Combine::Max,
            _ => return None,
        };
        let other = suffix.strip_prefix("px,")?.strip_suffix(')')?.trim();
        (combine, other.to_owned())
    };
    // A sum with `0%` does not depend on the containing block, and the evaluator refuses
    // a percentage there. Keep only its length.
    let linear = |share: i32, px: i32| {
        let px = px as f32 / 64.;
        math::intern(match share {
            0 => Dimension::Points(px),
            _ => Dimension::Calc(share as f32 / 100., px),
        })
    };
    let id = match parse(&fixed)? {
        Declaration::Set(StyleValue::Math(id)) => id,
        Declaration::Set(StyleValue::Length(px)) => linear(0, px),
        Declaration::Set(StyleValue::Points(bits)) => {
            math::intern(Dimension::Points(f32::from_bits(bits)))
        }
        Declaration::Set(StyleValue::Percent(share)) => linear(share, 0),
        Declaration::Set(StyleValue::Calc(c)) => linear(c.basis_points, c.length),
        Declaration::Set(StyleValue::Inset(inset)) => math::intern(Dimension::Env(
            *Edge::ALL.get(usize::from(inset.edge))?,
            inset.adjustment as f32 / 64.,
        )),
        _ => return None,
    };
    Some(LengthTemplate {
        prefix,
        suffix,
        subtract,
        source: math::Source::Dimension(id, Some(combine)),
    })
}

/// The calculation a helper returns for constant arguments, when a product links it whole.
pub(super) fn fixed_length(
    plan: &Plan,
    binding: &BindingsRow,
    parse: exact_core_plan::StyleLink,
) -> Option<(Value, Declaration)> {
    let value = exact_core_plan::fixed_template(plan, binding)?;
    let decl = parse(plan, binding, &value).filter(lowers)?;
    let whole = matches!(
        decl,
        Declaration::Set(StyleValue::Math(_) | StyleValue::Inset(_))
    );
    (whole || binding.is_style(StyleId::LineHeight)).then_some((value, decl))
}

/// Whether the first parenthesis in `text` opens a CSS length function.
fn names_function(text: &str) -> bool {
    let name = text
        .split_once('(')
        .and_then(|(before, _)| before.rsplit(|c: char| !c.is_ascii_alphanumeric()).next());
    name.is_some_and(|name| {
        ["calc", "min", "max", "clamp", "env", "var"]
            .iter()
            .any(|function| function.eq_ignore_ascii_case(name))
    })
}

/// Whether a text of a length needs a link: a function call, a theme length or a unit after a
/// live number.
pub(super) fn text_needs_link(
    plan: &Plan,
    binding: &BindingsRow,
    parse: exact_core_plan::StyleLink,
    text: &str,
    whole: bool,
) -> bool {
    let number = if whole { "" } else { "1" };
    let value = Value::str(&format!("{number}{text}"));
    names_function(text)
        || needs_link(plan, binding, &value)
            && if whole {
                in_column(plan, binding, &value, Column::Web).is_some()
            } else {
                matches!(parse(plan, binding, &value), Some(Declaration::Set(_)))
            }
}

/// Each text that joins the length `binding` returns, from its own code, a derive or a value
/// kept in state, whether it is the whole length and whether a guard can keep it out: it comes
/// through state, or conditional code loads a derive that chooses it.
pub(super) fn open_texts(plan: &Plan, binding: &BindingsRow) -> BTreeSet<(String, bool, bool)> {
    use exact_plan::{bytes::Reader, Opcode, SlotsId, StrId};
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut next = vec![(binding.expr, None, true, false)];
    while let Some((expr, slot, whole, kept)) = next.pop() {
        if !seen.insert((expr.offset, expr.len, slot, whole, kept)) {
            continue;
        }
        let code = plan.code_at(expr);
        let mut reader = Reader::new(&code);
        while let Ok((op, args)) = exact_core_eval::instruction(&mut reader) {
            let at = reader.position();
            if !matches!(op, Opcode::Str | Opcode::LoadDerive | Opcode::LoadSlot) {
                continue;
            }
            let Some(alone) = joins(&code, at, slot) else {
                continue;
            };
            let whole = whole && alone;
            let id = args[0] as u32;
            match op {
                Opcode::LoadDerive => {
                    let body = plan.derives[id as usize].body;
                    let kept = kept || branches(&code) && branches(&plan.code_at(body));
                    next.push((body, None, whole, kept));
                }
                Opcode::LoadSlot => {
                    next.push((plan.slot(SlotsId(id)).init, None, whole, true));
                    let bodies = plan.actions.iter().map(|action| action.body);
                    next.extend(bodies.map(|body| (body, Some(id), whole, true)));
                }
                _ => _ = out.insert((plan.str(StrId(id)).into(), whole, kept)),
            }
        }
    }
    out
}

fn branches(code: &[u8]) -> bool {
    use exact_plan::Opcode::{JumpIfFalse, JumpIfNone};
    let mut reader = exact_plan::bytes::Reader::new(code);
    std::iter::from_fn(|| exact_core_eval::instruction(&mut reader).ok())
        .any(|(op, _)| matches!(op, JumpIfFalse | JumpIfNone))
}

/// Whether the value loaded before `at` alone makes the result, or what the code stores in
/// `slot`. `None` if a comparison, a call or a local keeps it out.
fn joins(code: &[u8], mut at: usize, slot: Option<u32>) -> Option<bool> {
    use exact_plan::{Opcode as Op, Stdlib};
    let mut above = 0;
    let mut alone = true;
    while let Some(rest) = code.get(at..) {
        let mut reader = exact_plan::bytes::Reader::new(rest);
        let Ok((op, args)) = exact_core_eval::instruction(&mut reader) else {
            return None;
        };
        at += reader.position();
        let inputs = match op {
            Op::Return => return (slot.is_none() && above == 0).then_some(alone),
            Op::StoreSlot if slot.is_some_and(|slot| args[0] == u64::from(slot)) => {
                return (above == 0).then_some(alone);
            }
            Op::Jump if args[0] >= at as u64 => {
                at = args[0] as usize;
                continue;
            }
            Op::DropLocal | Op::JumpIfNone => continue,
            Op::JumpIfFalse | Op::Pop | Op::BindLocal if above > 0 => {
                above -= 1;
                continue;
            }
            Op::Call => Stdlib::from_wire(args[0] as u8).map(Stdlib::arity),
            Op::List => Some(args[0] as usize),
            op => exact_core_eval::fixed_inputs(op),
        };
        above = match inputs {
            Some(n) if n <= above => above - n + 1,
            Some(_) if op == Op::Concat => {
                alone = false;
                0
            }
            _ => return None,
        };
    }
    None
}

/// A computed colour can return a system role through an optional argument
/// or its fallback. Resolve those names before the product's sRGB reader runs.
pub(super) fn open_roles(
    plan: &Plan,
    binding: &BindingsRow,
    parse: exact_core_plan::StyleLink,
    arm: &mut impl FnMut(&Value, Declaration) -> Option<()>,
) -> Option<()> {
    use exact_plan::{bytecode, Opcode, StrId};
    let mut word = None;
    for step in bytecode::transitive_instructions(plan, &plan.code_at(binding.expr)) {
        let step = step.ok()?;
        if let Some(id) = word.take() {
            if matches!(
                step.op,
                Opcode::Return | Opcode::Jump | Opcode::DropLocal | Opcode::Some
            ) {
                let name = plan.str(id);
                if roles::role(name).is_some() {
                    let value = Value::str(name);
                    arm(&value, parse(plan, binding, &value)?)?;
                }
            }
        }
        if step.op == Opcode::Str {
            word = Some(StrId(step.args[0] as u32));
        }
    }
    Some(())
}

/// Whether a caret can name a colour that the device chooses. A theme can fix it for a literal.
/// The reader of an open value knows no such name.
pub(super) fn caret_follows_host(plan: &Plan, binding: &BindingsRow) -> bool {
    let mut found = false;
    let literal = exact_core_plan::binding_literal_value(plan, binding).is_some();
    let mut read = |value: &Value| {
        found |= !literal
            && value
                .as_str()
                .is_some_and(|word| roles::role(word).is_some());
        let mut patch = StyleProps::default();
        found |= set_binding_style(&mut patch, binding, value, plan).is_ok()
            && match patch.caret_color {
                Some(ColorValue::Role(id)) => {
                    roles::role_of(id).is_none_or(|r| fixed_role_pair(plan, r.name).is_none())
                }
                Some(ColorValue::Platform(_)) => true,
                _ => false,
            };
    };
    let closed = exact_core_plan::binding_closed_values(plan, binding, |value| {
        read(&value);
        Some(())
    });
    if closed.is_none() {
        open_words(plan, binding, |word| read(&Value::str(word)));
    }
    found
}

/// The words an open value can take from its expression, from the state it reads, from the
/// actions that set that state and from the arguments of their handlers. A word that only a
/// predicate reads is not one of them. A word that a local keeps may be.
fn open_words(plan: &Plan, binding: &BindingsRow, mut word: impl FnMut(&str)) {
    use exact_plan::{Opcode, StrId};
    let mut bodies = vec![(binding.expr, None)];
    let mut seen = std::collections::BTreeSet::new();
    while let Some((body, slot)) = bodies.pop() {
        if !seen.insert((body.offset, slot)) {
            continue;
        }
        let code = plan.code_at(body);
        let mut reader = exact_plan::bytes::Reader::new(&code);
        while let Ok((op, args)) = exact_core_eval::instruction(&mut reader) {
            if !becomes(&code, reader.position(), slot) {
                continue;
            }
            let id = args[0] as u32;
            match op {
                Opcode::Str => word(plan.str(StrId(id))),
                Opcode::LoadDerive => {
                    bodies.extend(plan.derives.get(id as usize).map(|row| (row.body, None)));
                }
                Opcode::LoadSlot => {
                    bodies.extend(plan.slots.get(id as usize).map(|row| (row.init, None)));
                    let sets = |i| plan.write(i).slot.0 == id;
                    for (at, action) in plan.actions.iter().enumerate() {
                        if action.writes.iter().any(sets) {
                            bodies.push((action.body, Some(id)));
                            let calls = plan.handlers.iter().filter(|h| h.action.0 as usize == at);
                            let args = calls.flat_map(|h| h.args.iter());
                            bodies.extend(args.map(|arg| (plan.arg(arg).expr, None)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether the value just loaded is what the code returns, or what it stores in `slot`.
fn becomes(code: &[u8], mut at: usize, slot: Option<u32>) -> bool {
    use exact_plan::Opcode;
    while let Some(rest) = code.get(at..) {
        let mut reader = exact_plan::bytes::Reader::new(rest);
        let Ok((op, args)) = exact_core_eval::instruction(&mut reader) else {
            return false;
        };
        match op {
            Opcode::Return => return slot.is_none(),
            Opcode::BindLocal => return true,
            Opcode::StoreSlot => return slot.map(u64::from) == Some(args[0]),
            Opcode::DropLocal | Opcode::Some | Opcode::JumpIfNone => at += reader.position(),
            Opcode::Jump if args[0] > at as u64 => at = args[0] as usize,
            _ => return false,
        }
    }
    false
}

pub(super) fn is_length(id: StyleId) -> bool {
    super::style_operand(id).is_some_and(|p| {
        exact_core_plan::open_style_supported(p)
            && (matches!(id, StyleId::FontSize | StyleId::LineHeight) || p.font_relative_length())
    })
}

/// Whether the product's reader for live values cannot take this value of a length.
fn needs_link(plan: &Plan, binding: &BindingsRow, value: &Value) -> bool {
    let live = match StyleId::from_bit(binding.id.into()) {
        Some(StyleId::LineHeight) => exact_core_plan::themed_line_height,
        Some(id) if is_length(id) => exact_core_plan::parse_scalar_open,
        _ => return false,
    };
    live(plan, binding, value).is_none()
}

/// Link each whole length the source writes that the reader for live values cannot take. The
/// condition that chooses it does not matter.
pub(super) fn open_literals(
    plan: &Plan,
    binding: &BindingsRow,
    parse: exact_core_plan::StyleLink,
    arm: &mut impl FnMut(&Value, Declaration) -> Option<()>,
) -> Option<()> {
    for (text, whole, _) in open_texts(plan, binding) {
        let value = Value::str(&text);
        if !whole || !needs_link(plan, binding, &value) {
            continue;
        }
        if let Some(decl @ Declaration::Set(_)) = parse(plan, binding, &value).filter(lowers) {
            arm(&value, decl)?;
        }
    }
    Some(())
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
