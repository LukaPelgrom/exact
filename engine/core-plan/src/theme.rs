//! Read theme entries for admission and mounting. A product without a theme omits the link.
use crate::{
    code::Scan,
    vocab::{PropId, StyleId},
    Links, ThemeLink, IMAGES, PAINT_ORDER,
};
use alloc::vec::Vec;
use exact_core::{
    keyed::tree::Node,
    layout_seam::LayoutKind,
    scene_delta::Field,
    style_ir::{literal::Literal, StylePropId},
};
use exact_plan::{BindingsRow, Plan, StackMemberKind, ThemeRow, Value};

pub(crate) fn entry<'p>(p: &'p Plan, name: &str) -> Option<&'p ThemeRow> {
    p.theme.iter().find(|r| row_name(p, r) == name)
}

/// The [`entry`] of a kind that `kind` accepts. The compiler gives a name to one row, so a row
/// of another kind is passed without reading its name.
fn entry_of<'p>(p: &'p Plan, name: &str, kind: impl Fn(u8) -> bool) -> Option<&'p ThemeRow> {
    let mut rows = p.theme.iter().filter(|r| kind(r.kind));
    rows.find(|r| row_name(p, r) == name)
}

fn row_name<'p>(p: &'p Plan, row: &ThemeRow) -> &'p str {
    #[cfg(test)]
    tests::READ.set(tests::READ.get() + 1);
    p.str(row.name)
}

/// A scan of fewer rows than this costs no more than a search.
const SEARCHED: usize = 16;

/// The theme readers a product links, and its plan's rows in name order when the theme
/// is long enough to search. The plan itself keeps the declared order, which generated
/// types and pages follow.
pub struct SessionTheme {
    rows: fn(&Plan, &[u32], &mut [Node<Value>]),
    themed: fn(&Plan, &[u32], Field, Value) -> Value,
    order: Vec<u32>,
}

impl SessionTheme {
    /// A plan without a theme has nothing to read, whatever its product links.
    pub(crate) fn of(link: Option<ThemeLink>, p: &Plan) -> Option<Self> {
        link.filter(|_| !p.theme.is_empty())
            .map(|link| (link.open)(p))
    }

    /// Rows of one name keep their order, so the first still answers for it.
    pub(crate) fn open<const FULL: bool>(p: &Plan) -> Self {
        let name = |i: u32| p.str(p.theme[i as usize].name);
        let mut order = Vec::new();
        if p.theme.len() >= SEARCHED {
            order.reserve_exact(p.theme.len());
            for i in 0..p.theme.len() as u32 {
                let after = order.partition_point(|&j| name(j) <= name(i));
                order.insert(after, i);
            }
        }
        Self {
            rows: rows::<FULL>,
            themed: themed::<FULL>,
            order,
        }
    }

    pub(crate) fn rows(&self, p: &Plan, rows: &mut [Node<Value>]) {
        (self.rows)(p, &self.order, rows);
    }

    pub(crate) fn themed(&self, p: &Plan, field: Field, v: Value) -> Value {
        (self.themed)(p, &self.order, field, v)
    }
}

/// [`entry`] by a search of `order`, or by a scan where there is no order.
#[inline]
fn find<'p>(p: &'p Plan, order: &[u32], name: &str) -> Option<&'p ThemeRow> {
    if order.is_empty() {
        return entry(p, name);
    }
    search(p, order, name)
}

/// Out of line, so that reading a short theme costs what its scan costs.
#[inline(never)]
fn search<'p>(p: &'p Plan, order: &[u32], name: &str) -> Option<&'p ThemeRow> {
    let row = |i: u32| &p.theme[i as usize];
    let at = order.partition_point(|&i| row_name(p, row(i)) < name);
    let found = row(*order.get(at)?);
    (row_name(p, found) == name).then_some(found)
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;

fn is_hex(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A colour entry's fixed value: the theme row of that name, when its value is a hex
/// literal or a `light-dark(#hex, #hex)` pair, as the current engine's row setter reads
/// the name with the plan's theme bound.
pub fn colour<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    // A row is named by an identifier, or by a function over tokens such as `light-dark(ink, #fff)`.
    if p.theme.is_empty() || name.starts_with('#') {
        return None;
    }
    fixed_colour(p, entry_of(p, name, |k| k == 0)?)
}

fn fixed_colour<'p>(p: &'p Plan, row: &ThemeRow) -> Option<&'p str> {
    let value = p.str(row.value);
    let literal = is_hex(value)
        || value
            .strip_prefix("light-dark(")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once(','))
            .is_some_and(|(light, dark)| is_hex(light.trim()) && is_hex(dark.trim()));
    (row.kind == 0 && literal).then_some(value)
}

/// The declared stack of a fixed family token.
pub(crate) fn family(p: &Plan, name: &str) -> Option<u16> {
    fixed_family(p, entry_of(p, name, |k| k == 6)?)
}

fn fixed_family(p: &Plan, row: &ThemeRow) -> Option<u16> {
    if row.kind != 6 || row.slices.len != 0 || !p.str(row.role).is_empty() {
        return None;
    }
    font_family_stack(p, p.str(row.value))
}

/// A number or length literal, including a single base name for the column reader.
pub fn fixed_scalar<'p>(p: &'p Plan, name: &str) -> Option<(u8, &'p str)> {
    let row = entry_of(p, name, |k| matches!(k, 1 | 2))?;
    Some((row.kind, fixed_style(p, row, true)?))
}

/// Non-colour values shared by product admission and the baked choice table.
pub(crate) fn fixed_style<'p>(p: &'p Plan, row: &ThemeRow, allow_scale: bool) -> Option<&'p str> {
    if row.slices.len != 0 || !p.str(row.role).is_empty() {
        return None;
    }
    let value = p.str(row.value).trim();
    let number = match row.kind {
        1 => value
            .strip_suffix("px")
            .or_else(|| value.strip_suffix("rem"))
            .or_else(|| value.strip_suffix("em"))
            .or_else(|| value.strip_suffix('%'))
            .unwrap_or(value),
        2 => value,
        // The style link parses the layers and light/dark inks at build time.
        // The product needs the same choice key as the inline declaration.
        3 if !value.is_empty() => return Some(value),
        _ => return None,
    };
    let literal = number.parse::<f32>().is_ok_and(f32::is_finite);
    (literal || row.kind == 1 && allow_scale && crate::catalog::BASE_LENGTHS.contains(&value))
        .then_some(value)
}

pub(crate) fn token<'p>(p: &'p Plan, name: &str, contextual: bool) -> Option<(u8, &'p str)> {
    read_token(p, entry(p, name)?, contextual)
}

fn read_token<'p>(p: &'p Plan, row: &ThemeRow, contextual: bool) -> Option<(u8, &'p str)> {
    let text = if contextual {
        p.str(row.value)
    } else if row.kind == 0 {
        fixed_colour(p, row)?
    } else {
        fixed_style(p, row, true)?
    };
    Some((row.kind, text))
}

/// A fixed colour, length, number or box shadow.
pub fn fixed_literal<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    token(p, name, false).map(|(_, text)| text)
}

// Font weight accepts text and line height has its own reader. A length row
// would read a bare number as pixels, so it must still receive the text.
pub fn takes_number(id: u16) -> bool {
    use StyleId::{FlexGrow, Opacity, PressOpacity, PressOpacityTo, PressScale};
    [FlexGrow, Opacity, PressOpacity, PressOpacityTo, PressScale]
        .iter()
        .any(|&row| row as u16 == id)
}

pub(crate) fn literal((kind, text): (u8, &str), number: bool) -> Literal<'_> {
    if kind == 2 && number {
        if let Ok(n) = exact_num::parse_f64(text.trim()) {
            return Literal::Number(n);
        }
    }
    Literal::Str(text)
}

fn value(token: (u8, &str), number: bool) -> Value {
    match literal(token, number) {
        Literal::Number(n) => Value::Number(n),
        _ => Value::str(token.1),
    }
}

/// Read only number entries when a binding has no generated guard.
pub fn fixed_number(p: &Plan, name: &str) -> Option<f64> {
    let row = entry_of(p, name, |kind| kind == 2)?;
    exact_num::parse_f64(fixed_style(p, row, false)?).ok()
}

/// The fixed token as style row `id` reads it.
pub fn fixed_value(p: &Plan, id: StyleId, name: &str) -> Option<Value> {
    token(p, name, false).map(|t| value(t, takes_number(id as u16)))
}

// Product admission excludes sliced tokens. Development mounts their default
// number, so the paint parser and the choice index need that same value.
pub(crate) fn paint_token<'p>(p: &'p Plan, id: u16, name: &str) -> Option<(u8, &'p str)> {
    let row = entry(p, name)?;
    read_token(p, row, row.kind == 2 && takes_number(id))
}

pub fn paint_value(p: &Plan, id: StyleId, name: &str) -> Option<Value> {
    paint_token(p, id as u16, name).map(|t| value(t, takes_number(id as u16)))
}

// A number token supplies a factor, while a string such as "1.5" is invalid CSS here.
pub(crate) fn line_height(p: &Plan, value: &Value) -> Option<Value> {
    match fixed_scalar(p, value.as_str()?.trim())? {
        (1, raw) => Some(Value::str(raw)),
        (2, raw) => Some(Value::Number(exact_num::parse_f64(raw).ok()?)),
        _ => None,
    }
}

/// Resolve a mounted field using the product's fixed tokens or the contextual theme.
pub fn themed<const FULL: bool>(p: &Plan, order: &[u32], field: Field, v: Value) -> Value {
    let number = match field {
        // Field sizing takes a keyword. Line height matches the authored spelling
        // before its reader can distinguish a number token from numeric text.
        Field::Style(StylePropId::FIELD_SIZING | StylePropId::LINE_HEIGHT, _) => return v,
        Field::Style(id, _) => matches!(id, StylePropId::OPACITY | StylePropId::FLEX_GROW),
        Field::HostStyle(id) => takes_number(id),
        _ => return v,
    };
    let Some(row) = v.as_str().and_then(|s| find(p, order, s)) else {
        return v;
    };
    match field {
        Field::Style(StylePropId::COLOR, _) if !FULL => fixed_colour(p, row).map(Value::str),
        Field::Style(StylePropId::FONT_FAMILY, _) if !FULL => {
            fixed_family(p, row).map(|idx| Value::Number(f64::from(idx)))
        }
        _ => read_token(p, row, FULL).map(|t| value(t, number)),
    }
    .unwrap_or(v)
}

fn rows<const FULL: bool>(p: &Plan, order: &[u32], rows: &mut [Node<Value>]) {
    for row in rows {
        for (field, value) in &mut row.fields {
            *value = value.take().map(|v| themed::<FULL>(p, order, *field, v));
        }
        self::rows::<FULL>(p, order, &mut row.children);
    }
}

/// Any theme entry's default value by name (colours, lengths, numbers, font families).
pub fn any_token<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    entry(p, name).map(|r| p.str(r.value))
}

/// Full theme link admitting all token kinds and axes for development/origin hosts.
pub const FULL_THEME: ThemeLink = ThemeLink {
    batch: None,
    colour: any_token,
    open: SessionTheme::open::<true>,
    themed: themed::<true>,
    contextual: true,
};

/// Generated products already have the parser's answers and skip this hook.
pub(crate) fn in_batch<R>(links: &Links, plan: &Plan, parse: impl FnOnce() -> R) -> R {
    let Some(batch) = links
        .theme
        .and_then(|theme| theme.batch)
        .filter(|_| !plan.theme.is_empty())
    else {
        return parse();
    };
    let mut parse = Some(parse);
    let mut result = None;
    batch(plan, &mut || result = parse.take().map(|f| f()));
    result.expect("a theme batch must run its parser exactly once")
}

/// Whether `links` carries the full contextual theme (origin / development hosts).
#[inline(always)]
pub(crate) fn contextual(links: Links) -> bool {
    links.theme.is_some_and(|t| t.contextual)
}

/// Origin/image node and property entries selected when `IMAGES` or contextual theme is active.
pub(crate) fn image_lookup(
    key: &str,
    paint_order: bool,
    contextual: bool,
) -> Option<crate::support::Lower> {
    use crate::support::{Field, Lower};
    match key {
        "node.Image" => Some(Lower::Node(LayoutKind::Image)),
        "node.Head" if contextual => Some(Lower::Node(LayoutKind::Metadata)),
        "prop.imageSource" => Some(Lower::Property(Field::String(
            exact_core::scene_delta::StringProperty::ImageSource,
        ))),
        "layout.image-paint-order" if paint_order => Some(Lower::Metadata),
        "style.mode" | "style.widows" | "style.orphans" if contextual => Some(Lower::Metadata),
        _ => None,
    }
}

/// Combined image and contextual-host lookup helper.
pub(crate) fn lookup_extra<const SELECT: u32>(
    links: Links,
    key: &str,
) -> Option<crate::support::Lower> {
    let images =
        crate::catalog::IMAGE_NODES || (SELECT & IMAGES != 0 && links.property_mask & IMAGES != 0);
    let contextual = contextual(links);
    (images || contextual).then(|| {
        image_lookup(
            key,
            images && SELECT & PAINT_ORDER != 0 && links.property_mask & PAINT_ORDER != 0,
            contextual,
        )
    })?
}

/// The plan reserves one stack per generic, in wire order after the Family tag.
#[inline]
pub fn generic_font_stack(name: &str) -> Option<(StackMemberKind, u16)> {
    let lower;
    let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
        lower = name.to_ascii_lowercase();
        lower.as_str()
    } else {
        name
    };
    if name == "-apple-system" {
        return Some((StackMemberKind::SystemUi, 0));
    }
    StackMemberKind::ALL[1..]
        .iter()
        .enumerate()
        .find(|(_, kind)| name == kind.name())
        .map(|(index, &kind)| (kind, index as u16))
}

struct FontMember<'a> {
    name: &'a str,
    generic: Option<(StackMemberKind, u16)>,
}

/// Prefer an exact stack such as `"Display", sans-serif` over any of its members.
pub(crate) fn font_family_stack(plan: &Plan, text: &str) -> Option<u16> {
    let trimmed = text.trim();
    if let Ok(index) = trimmed.strip_prefix('#').unwrap_or(trimmed).parse::<u16>() {
        return (usize::from(index) < plan.stacks.len()).then_some(index);
    }
    let mut parsed = Vec::new();
    let mut start = 0;
    let mut push_member = |end| {
        let raw = trimmed[start..end].trim();
        start = end + 1;
        let (name, generic) = match raw.as_bytes() {
            [b'"', .., b'"'] | [b'\'', .., b'\''] => (raw[1..raw.len() - 1].trim(), None),
            _ => (raw, generic_font_stack(raw)),
        };
        if !name.is_empty() {
            parsed.push(FontMember { name, generic });
        }
    };
    let mut quote = None;
    for (i, byte) in trimmed.bytes().enumerate() {
        match (quote, byte) {
            (Some(q), _) if byte == q => quote = None,
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b',') => push_member(i),
            _ => {}
        }
    }
    push_member(trimmed.len());
    if parsed.is_empty() {
        return None;
    }
    let exact = plan.stacks.iter().position(|stack| {
        stack.members.len as usize == parsed.len()
            && stack.members.iter().zip(&parsed).all(|(id, part)| {
                let member = plan.stack_member(id);
                if let Some((kind, _)) = part.generic {
                    return member.kind == kind && member.family.is_none();
                }
                member.kind == StackMemberKind::Family
                    && member.family.is_some_and(|fid| {
                        plan.str(plan.familie(fid).name)
                            .eq_ignore_ascii_case(part.name)
                    })
            })
    });
    if let Some(index) = exact {
        return Some(index as u16);
    }
    // Fall back in authored order, preferring a stack led by the named family.
    for FontMember { name, generic } in parsed {
        if let Some((_, index)) = generic {
            return (usize::from(index) < plan.stacks.len()).then_some(index);
        }
        let Some(family) = plan
            .families
            .iter()
            .position(|f| plan.str(f.name).eq_ignore_ascii_case(name))
        else {
            continue;
        };
        let matches =
            |id| plan.stack_member(id).family == Some(exact_plan::FamiliesId(family as u32));
        let mut stacks = plan.stacks.iter();
        let index = stacks
            .position(|s| s.members.iter().next().is_some_and(matches))
            .or_else(|| {
                plan.stacks
                    .iter()
                    .position(|s| s.members.iter().any(matches))
            });
        if let Some(index) = index {
            return Some(index as u16);
        }
    }
    None
}

/// Carried string column for dynamic `prop.type` on text inputs.
pub(crate) fn dynamic_control_field(
    p: &Plan,
    b: &BindingsRow,
) -> Option<exact_core::scene_delta::Field> {
    Scan::default()
        .literal(&p.code_at(b.expr))
        .is_err()
        .then_some(exact_core::scene_delta::Field::Column(
            PropId::Type as u16,
            exact_core::scene_delta::columns::Kind::Str,
        ))
}

/// Whether `b` is a non-literal `prop.type` binding attached to a `NodeType::TextInput`
/// (excluding `textarea`) whose values stay inside text-field keyboard/password kinds (`LLP 1246.000` D1).
pub(crate) fn dynamic_text_input_type(p: &Plan, b: &BindingsRow) -> bool {
    b.kind == exact_plan::BindingKind::Prop
        && b.id == PropId::Type as u16
        && Scan::default().literal(&p.code_at(b.expr)).is_err()
        && p.nodes.iter().any(|n| {
            n.node_type == crate::vocab::NodeType::TextInput as u8
                && n.bindings.iter().any(|id| {
                    let row = p.binding(id);
                    row.kind == b.kind && row.id == b.id && row.expr == b.expr
                })
        })
}

pub(crate) fn skips_table(links: Links, key: &str) -> bool {
    contextual(links)
        && matches!(
            key,
            "table.faces"
                | "table.families"
                | "table.axes"
                | "table.theme_slices"
                | "table.sequences"
                | "table.surfaces"
                | "table.surface_args"
        )
}
