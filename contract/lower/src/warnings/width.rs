//! `lower-width-padding` (LLP 1116.009 D5): a box written `width="100%"` with horizontal
//! padding or a border, under the default `box-sizing: content-box`. The percentage is of
//! the content, so the box is as wide as its parent plus its padding and runs past it, and
//! past the phone's right side when the parent is the screen. For example,
//! `column padding=24 width="100%"` clips a page's right side. The repair is one of two
//! words: drop the width (a block or a stretched flex item fills its parent), or say
//! `box-sizing="border-box"`. Only what is certain is named. The width is exactly `100%` (a
//! smaller percentage may fit); the box is a container; its parent takes the percentage of
//! its own content (the window, a block, or a column: a row's items shrink to fit, a grid's
//! resolve against a cell); a padding or border that is written with a positive size. A
//! computed value, a `class` the compiler would have to look through for an unnamed style,
//! a positioned box, or a `box-sizing` written either way is the benefit of the doubt.

use super::BOXES;
use crate::LowerError;
use contract_syntax::{Attr, Expr, Node, Span, StyleDecl};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

/// Style lookup table built once per view walk when a file declares enough styles
/// that linear scanning would dominate.
pub(super) enum StyleIndex<'a> {
    Slice(&'a [StyleDecl]),
    Map(HashMap<&'a str, &'a [Attr]>),
}

impl<'a> StyleIndex<'a> {
    pub(super) fn new(styles: &'a [StyleDecl]) -> Self {
        if styles.len() < 8 {
            return Self::Slice(styles);
        }
        let mut map = HashMap::with_capacity(styles.len());
        for style in styles {
            map.entry(style.name.as_str())
                .or_insert(style.attrs.as_slice());
        }
        Self::Map(map)
    }

    #[inline]
    fn get(&self, name: &str) -> Option<&'a [Attr]> {
        match self {
            Self::Slice(styles) => styles
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.attrs.as_slice()),
            Self::Map(map) => map.get(name).copied(),
        }
    }
}

/// Borrowed view over an element's effective attributes, avoiding per-element `Vec`
/// allocations when an element writes no `class` attribute.
#[derive(Clone, Copy)]
enum AttrSlice<'a> {
    Direct(&'a [Attr]),
    Refs(&'a [&'a Attr]),
}

impl<'a> AttrSlice<'a> {
    #[inline]
    fn find_last(self, matches: impl Fn(&Attr) -> bool) -> Option<&'a Attr> {
        match self {
            Self::Direct(slice) => slice.iter().rev().find(|a| matches(a)),
            Self::Refs(refs) => refs.iter().rev().copied().find(|a| matches(a)),
        }
    }

    fn last(self, name: &str) -> Option<&'a Attr> {
        self.find_last(|a| a.name == name)
    }

    #[inline]
    fn for_each(self, f: impl FnMut(&'a Attr)) {
        match self {
            Self::Direct(slice) => slice.iter().for_each(f),
            Self::Refs(refs) => refs.iter().copied().for_each(f),
        }
    }
}

/// Resolved effective attributes without allocating when `attrs` has no `class`.
enum ResolvedAttrs<'a> {
    Plain(&'a [Attr]),
    Merged(Vec<&'a Attr>),
}

impl<'a> ResolvedAttrs<'a> {
    #[inline]
    fn as_slice(&self) -> AttrSlice<'_> {
        match self {
            Self::Plain(slice) => AttrSlice::Direct(slice),
            Self::Merged(refs) => AttrSlice::Refs(refs),
        }
    }
}

fn resolve_attrs<'a>(attrs: &'a [Attr], styles: &StyleIndex<'a>) -> Option<ResolvedAttrs<'a>> {
    if !attrs.iter().any(|a| a.name == "class") {
        return Some(ResolvedAttrs::Plain(attrs));
    }
    let mut all: Vec<&Attr> = Vec::with_capacity(attrs.len() + 4);
    for class in attrs.iter().filter(|a| a.name == "class") {
        let Expr::Ident(name, _) = &class.value else {
            return None;
        };
        all.extend(styles.get(name)?);
    }
    all.extend(attrs.iter().filter(|a| a.name != "class"));
    Some(ResolvedAttrs::Merged(all))
}

/// How the containing box lays out the children the walk gives it.
#[derive(Clone, Copy, PartialEq)]
enum Parent {
    /// The window, a block, or a column that stretches its items: a child's
    /// percentage width is of this box's content.
    Fills,
    /// Anything else, or nothing known: a row, a grid, a component's slot.
    Other,
}

/// The tags whose children a percentage width is of; `scroll` is a block
/// with overflow, `form` a block.
fn container(tag: &str) -> bool {
    BOXES.contains(&tag) || matches!(tag, "scroll" | "form")
}

/// The rows a node is drawn with: its `class`'s style rows, then its own,
/// which win by coming last. `None` when the class is a choice or names no
/// style the file declares, which the walk cannot see through.
pub(super) fn rows<'a>(attrs: &'a [Attr], styles: &'a [StyleDecl]) -> Option<Vec<&'a Attr>> {
    match resolve_attrs(attrs, &StyleIndex::Slice(styles))? {
        ResolvedAttrs::Plain(attrs) => Some(attrs.iter().collect()),
        ResolvedAttrs::Merged(rows) => Some(rows),
    }
}

/// The last row named `name` among `rows`.
pub(super) fn last<'a>(rows: &[&'a Attr], name: &str) -> Option<&'a Attr> {
    rows.iter().rev().find(|a| a.name == name).copied()
}

/// How a parent lays out its children: from its tag, and a `display` or
/// `flex-direction` it writes. A `list`'s sections are the grouped list's,
/// whose rows lowering places itself.
fn parent_of(tag: &str, rows: AttrSlice<'_>, in_list: bool) -> Parent {
    if !container(tag) || (tag == "section" && in_list) {
        return Parent::Other;
    }
    let text = |name: &str| match rows.last(name) {
        Some(Attr {
            value: Expr::Str(v, _),
            ..
        }) => Some(Some(v.as_str())),
        Some(_) => None,
        None => Some(None),
    };
    let (Some(display), Some(direction)) = (text("display"), text("flex-direction")) else {
        return Parent::Other;
    };
    let column = match direction {
        Some(d) => d.starts_with("column"),
        None => tag == "column",
    };
    match display {
        None if matches!(tag, "row" | "column") => {
            if column {
                Parent::Fills
            } else {
                Parent::Other
            }
        }
        None | Some("block") | Some("flow-root") => Parent::Fills,
        Some("flex") | Some("inline-flex") if column => Parent::Fills,
        _ => Parent::Other,
    }
}

/// What a side's padding or border is, as far as the walk can tell.
#[derive(Clone, Copy, PartialEq)]
enum Is {
    /// Written as nothing, or not written.
    Nothing,
    /// Written with a size above zero.
    Some,
    /// Written, but not as a length this reads (a computed value, `env()`).
    Unknown,
}

/// A CSS length written plainly: a number, or a number with `px`, `rem`,
/// `em` or `%`.
fn length(token: &str) -> Is {
    let digits = token
        .strip_suffix("px")
        .or_else(|| token.strip_suffix("rem"))
        .or_else(|| token.strip_suffix("em"))
        .or_else(|| token.strip_suffix('%'))
        .unwrap_or(token);
    match digits.parse::<f64>() {
        Ok(n) if n > 0.0 => Is::Some,
        Ok(_) => Is::Nothing,
        Err(_) => Is::Unknown,
    }
}

/// A border's width: a length, drawn only with a line style beside it
/// (`1px solid …`); `none` or no style draws nothing.
fn border(value: &str) -> Is {
    let mut first = None;
    let mut styled = false;
    for t in value.split_whitespace() {
        if first.is_none() {
            first = Some(t);
        }
        if matches!(t, "none" | "hidden") {
            return Is::Nothing;
        }
        if matches!(
            t,
            "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge"
        ) {
            styled = true;
        }
    }
    match first.map(length) {
        Some(Is::Some) if styled => Is::Some,
        Some(Is::Nothing) | None => Is::Nothing,
        _ if styled => Is::Unknown,
        _ => Is::Nothing,
    }
}

/// Whether the written rows have a horizontal padding or border that is certainly
/// more than nothing, in the order they are written: a later `padding-left=0`
/// takes back an earlier `padding=24`. A side written with a value this does
/// not read stays unknown, which is not certain.
fn inset_written(rows: AttrSlice<'_>) -> bool {
    // Left padding, right padding, left border, right border.
    let mut sides = [Is::Nothing; 4];
    rows.for_each(|a| {
        if !a.written {
            return;
        }
        let name = a.name.as_str();
        if !matches!(
            name,
            "padding"
                | "padding-inline"
                | "padding-left"
                | "padding-inline-start"
                | "padding-right"
                | "padding-inline-end"
                | "border"
                | "border-inline"
                | "border-left"
                | "border-right"
        ) {
            return;
        }
        match &a.value {
            Expr::Number(n, _) => {
                let is = if *n > 0.0 { Is::Some } else { Is::Nothing };
                match name {
                    "padding" | "padding-inline" => sides[..2].fill(is),
                    "padding-left" | "padding-inline-start" => sides[0] = is,
                    "padding-right" | "padding-inline-end" => sides[1] = is,
                    _ => {}
                }
            }
            Expr::Str(v, _) => {
                match name {
                    "border" | "border-inline" => {
                        sides[2..].fill(border(v));
                        return;
                    }
                    "border-left" => {
                        sides[2] = border(v);
                        return;
                    }
                    "border-right" => {
                        sides[3] = border(v);
                        return;
                    }
                    _ => {}
                }
                let mut toks = [""; 4];
                let mut count = 0usize;
                for t in v.split_whitespace() {
                    if count < 4 {
                        toks[count] = t;
                    }
                    count += 1;
                }
                match (name, count) {
                    // `padding: all`, `v h`, `t h b`, `t r b l`.
                    ("padding", 1) => sides[..2].fill(length(toks[0])),
                    ("padding", 2 | 3) => sides[..2].fill(length(toks[1])),
                    ("padding", 4) => (sides[1], sides[0]) = (length(toks[1]), length(toks[3])),
                    ("padding", _) => sides[..2].fill(Is::Unknown),
                    ("padding-inline", 1) => sides[..2].fill(length(toks[0])),
                    ("padding-inline", 2) => {
                        (sides[0], sides[1]) = (length(toks[0]), length(toks[1]))
                    }
                    ("padding-left" | "padding-inline-start", 1) => sides[0] = length(toks[0]),
                    ("padding-right" | "padding-inline-end", 1) => sides[1] = length(toks[0]),
                    _ => {}
                }
            }
            _ => {
                // A computed value: unknown for every side the row names.
                match name {
                    "padding" | "padding-inline" => sides[..2].fill(Is::Unknown),
                    "padding-left" | "padding-inline-start" => sides[0] = Is::Unknown,
                    "padding-right" | "padding-inline-end" => sides[1] = Is::Unknown,
                    "border" | "border-inline" => sides[2..].fill(Is::Unknown),
                    "border-left" => sides[2] = Is::Unknown,
                    "border-right" => sides[3] = Is::Unknown,
                    _ => {}
                }
            }
        }
    });
    sides.contains(&Is::Some)
}

/// `lower-width-padding` over the whole view.
pub(super) fn width_padding(view: &[Node], styles: &StyleIndex<'_>, out: &mut Vec<LowerError>) {
    let mut seen = BTreeSet::new();
    walk(view, Parent::Fills, false, styles, &mut seen, out);
}

fn walk(
    nodes: &[Node],
    parent: Parent,
    in_list: bool,
    styles: &StyleIndex<'_>,
    seen: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) {
    for node in nodes {
        match node {
            Node::Element {
                tag,
                attrs,
                children,
                span,
                ..
            } => {
                let Some(resolved) = resolve_attrs(attrs, styles) else {
                    walk(children, Parent::Other, in_list, styles, seen, out);
                    continue;
                };
                let all = resolved.as_slice();
                if parent == Parent::Fills && container(tag) && wide(all) {
                    flag(*span, seen, out);
                }
                walk(
                    children,
                    parent_of(tag, all, in_list),
                    in_list || tag == "list",
                    styles,
                    seen,
                    out,
                );
            }
            Node::Use { children, .. } => walk(children, Parent::Other, in_list, styles, seen, out),
            node => {
                for list in node.child_lists() {
                    walk(list, parent, in_list, styles, seen, out);
                }
            }
        }
    }
}

/// Whether the rows make a content-box container exactly as wide as its
/// parent's content, with padding or a border on top. What the compiler
/// added to an element is not the author's: only the written rows say the
/// width and the insets.
fn wide(rows: AttrSlice<'_>) -> bool {
    let full = matches!(
        rows.find_last(|a| a.written && a.name == "width"),
        Some(Attr { value: Expr::Str(v, _), .. }) if v.trim().strip_suffix('%').and_then(|n| n.trim().parse::<f64>().ok()) == Some(100.0)
    );
    if !full || rows.last("box-sizing").is_some() {
        return false;
    }
    let flowing = match rows.last("position") {
        None => true,
        Some(Attr {
            value: Expr::Str(v, _),
            ..
        }) => matches!(v.as_str(), "static" | "relative"),
        Some(_) => false,
    };
    // A `box-sizing` written either way is the author's own word; a box
    // placed out of the flow is not of its parent's content.
    flowing && shown(rows) && inset_written(rows)
}

/// `display="none"` shows nothing to overflow.
fn shown(rows: AttrSlice<'_>) -> bool {
    !matches!(
        rows.last("display"),
        Some(Attr { value: Expr::Str(v, _), .. }) if v == "none"
    )
}

fn flag(span: Span, seen: &mut BTreeSet<(u32, u32, u32, u32)>, out: &mut Vec<LowerError>) {
    // A component used twice is inlined twice: one line for its source.
    if !seen.insert((span.source_id, span.line, span.col, span.end_col)) {
        return;
    }
    out.push(LowerError {
        id: "lower-width-padding",
        message: "`width=\"100%\"` with padding is wider than its parent by the padding (the width is of the content, as in CSS's `content-box`), so it runs past its parent and, on a phone, past the screen's right side: drop the width (a block or a stretched flex item fills its parent; give a `flex=1` field `min-width=0`) or say `box-sizing=\"border-box\"`".into(),
        span,
    });
}

/// @ref LLP 1116.011 D2.4 — role text grows with accessibility sizes; px widths do not.
pub(super) fn text_px_width(
    view: &[Node],
    styles: &StyleIndex<'_>,
    lowered: &super::TextStyles,
    out: &mut Vec<LowerError>,
) {
    text_widths(
        view,
        Some(true),
        TextContext::default(),
        styles,
        lowered,
        &mut BTreeSet::new(),
        out,
    );
}

/// `inherit` and `unset` use the CSS parent even where `em` uses a native
/// control font. An unknown font is not evidence for a warning.
fn scaling_font(
    attr: Option<&Attr>,
    inherited: Option<bool>,
    em: Option<bool>,
    default: Option<bool>,
) -> Option<bool> {
    let Some(attr) = attr else {
        return default;
    };
    let value = if attr.name == "font" {
        Cow::Owned(crate::shorthands::component(&attr.value, "font", 1).ok()?)
    } else {
        Cow::Borrowed(&attr.value)
    };
    match value.as_ref() {
        Expr::Number(..) => Some(false),
        Expr::Str(s, _) => {
            use exact_kernel_style::style::{
                relative::{parse, Unit},
                StyleValue,
            };
            if StyleValue::text_unsets(s, exact_kernel_style::StyleId::FontSize) {
                return inherited;
            }
            if absolute_length(value.as_ref()).is_some() {
                return Some(false);
            }
            match parse(s) {
                Some((_, 0.0)) => Some(false),
                Some((Unit::Rem | Unit::TextStyle(_) | Unit::Ramp(_), _)) => Some(true),
                Some((Unit::Em, _)) => em,
                _ => None,
            }
        }
        _ => None,
    }
}

/// Use the kernel's simplification: absolute CSS units and absolute math
/// become points; percentages, viewport lengths and environment reads do not.
fn absolute_length(value: &Expr) -> Option<f64> {
    use exact_kernel_style::style::Dimension;
    match value {
        Expr::Number(n, _) if n.is_finite() => Some(*n),
        Expr::Str(s, _) => {
            let token = s.trim_matches([' ', '\t', '\n', '\r', '\x0c']);
            if let Some(n) = token
                .strip_suffix("px")
                .or_else(|| token.strip_suffix("PX"))
                .and_then(exact_num::css_f64)
            {
                return Some(f64::from(exact_kernel_style::style::calc::narrow(n)));
            }
            if token
                .strip_suffix('%')
                .is_some_and(exact_num::is_css_number)
            {
                return None;
            }
            match Dimension::parse_calc(&format!("calc({s})")) {
                Some(Dimension::Points(n)) if n.is_finite() => Some(f64::from(n)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Relative bounds are only fixed when their basis is an authored absolute font.
fn fixed_bound(value: &Expr, font: Option<&Attr>) -> Option<f64> {
    use exact_kernel_style::style::relative::{parse, Unit};
    if let Some(n) = absolute_length(value) {
        return Some(n);
    }
    let Expr::Str(s, _) = value else { return None };
    match parse(s) {
        Some((_, 0.0)) => Some(0.0),
        Some((Unit::Em, n)) => {
            let font = font?;
            let size = if font.name == "font" {
                Cow::Owned(crate::shorthands::component(&font.value, "font", 1).ok()?)
            } else {
                Cow::Borrowed(&font.value)
            };
            Some(f64::from(n) * absolute_length(size.as_ref())?)
        }
        _ => None,
    }
}

#[inline]
fn literal_word(attr: &Attr, words: &[&str]) -> bool {
    matches!(&attr.value, Expr::Str(s, _) if {
        let trimmed = s.trim();
        words.iter().any(|w| trimmed.eq_ignore_ascii_case(w))
    })
}

/// Unknown positioning may hoist text to a different containing block.
fn in_flow(rows: AttrSlice<'_>) -> bool {
    rows.last("position")
        .is_none_or(|a| literal_word(a, &["static", "relative", "sticky", "initial", "unset"]))
}

fn known_display(rows: AttrSlice<'_>) -> bool {
    rows.last("display")
        .is_none_or(|a| literal_word(a, &["block", "flex", "grid", "initial", "unset"]))
}

/// Whether flex sizes the children's widths. Tag defaults precede the
/// effective rows; an unknown display or flex direction proves neither axis.
pub(crate) fn horizontal_flex(
    defaults: &[(exact_kernel_style::StyleId, &str)],
    rows: &[Attr],
) -> Option<bool> {
    use exact_kernel_style::StyleId;
    let word = |name: &str, id: StyleId, initial: &'static str| -> Option<&str> {
        match rows.iter().rev().find(|a| a.name == name) {
            Some(Attr {
                value: Expr::Str(s, _),
                ..
            }) => Some(s.trim()),
            Some(_) => None,
            None => Some(
                defaults
                    .iter()
                    .find(|(row, _)| *row == id)
                    .map_or(initial, |(_, value)| *value),
            ),
        }
    };
    let display = word("display", StyleId::Display, "block")?;
    if display.eq_ignore_ascii_case("block")
        || display.eq_ignore_ascii_case("grid")
        || display.eq_ignore_ascii_case("initial")
        || display.eq_ignore_ascii_case("unset")
    {
        return Some(false);
    }
    if display.eq_ignore_ascii_case("flex") {
        let dir = word("flex-direction", StyleId::FlexDirection, "row")?;
        if dir.eq_ignore_ascii_case("row")
            || dir.eq_ignore_ascii_case("row-reverse")
            || dir.eq_ignore_ascii_case("initial")
            || dir.eq_ignore_ascii_case("unset")
        {
            return Some(true);
        }
        if dir.eq_ignore_ascii_case("column") || dir.eq_ignore_ascii_case("column-reverse") {
            return Some(false);
        }
    }
    None
}

/// A row item can shrink from its width, but cannot grow past it with a
/// zero grow and auto basis. Shorthands replace both earlier longhands.
fn flex_keeps_width(rows: AttrSlice<'_>) -> bool {
    let (mut grow, mut auto_basis) = (Some(0.0), Some(true));
    rows.for_each(|attr| match attr.name.as_str() {
        "flex" => match crate::values::flex_longhands(&attr.value) {
            Some((n, _, basis)) => {
                grow = Some(n);
                auto_basis = Some(basis.trim().eq_ignore_ascii_case("auto"));
            }
            None => (grow, auto_basis) = (None, None),
        },
        "flex-grow" => {
            grow = if literal_word(attr, &["initial", "unset"]) {
                Some(0.0)
            } else {
                crate::values::numeric_literal(&attr.value)
            };
        }
        "flex-basis" => auto_basis = Some(literal_word(attr, &["auto", "initial", "unset"])),
        _ => {}
    });
    grow == Some(0.0) && auto_basis == Some(true)
}

/// Prove a fixed ceiling, not an exact used width. CSS 2.2 §10.4 applies
/// max-width before min-width, so an unknown minimum can lift either cap.
/// https://www.w3.org/TR/CSS22/visudet.html#min-max-widths
fn proven_width<'a>(
    rows: AttrSlice<'a>,
    font: Option<&Attr>,
    horizontal_flex: Option<bool>,
) -> Option<&'a Attr> {
    let absolute = rows
        .last("position")
        .is_some_and(|a| literal_word(a, &["absolute"]));
    if !known_display(rows) || !(in_flow(rows) || absolute) {
        return None;
    }
    let fixed = |name: &str| {
        let attr = rows.last(name)?;
        let n = fixed_bound(&attr.value, font).filter(|n| n.is_finite() && *n >= 0.0)?;
        attr.written.then_some((n, attr))
    };
    let width = if absolute || horizontal_flex == Some(false) || flex_keeps_width(rows) {
        fixed("width")
    } else {
        None
    };
    let mut ceiling = match (width, fixed("max-width")) {
        (Some(w), Some(m)) => Some(if m.0 < w.0 { m } else { w }),
        (w, m) => w.or(m),
    }?;
    // The automatic minimum cannot exceed a definite maximum or preferred width.
    if let Some(minimum) = rows.last("min-width").filter(|a| {
        !literal_word(a, &["auto"])
            && !matches!(&a.value, Expr::Str(s, _) if exact_kernel_style::style::StyleValue::text_unsets(s, exact_kernel_style::StyleId::MinWidth))
    }) {
        let n = fixed_bound(&minimum.value, font)?;
        if n > ceiling.0 {
            ceiling = (n, minimum);
        }
    }
    (ceiling.0.is_finite() && ceiling.0 > 0.0 && ceiling.1.written).then_some(ceiling.1)
}

#[derive(Clone, Copy, Default)]
struct TextContext {
    inline: bool,
    svg: bool,
    web_only: bool,
}

/// Returns whether this subtree contains text whose known font scales.
fn text_widths(
    nodes: &[Node],
    inherited: Option<bool>,
    context: TextContext,
    styles: &StyleIndex<'_>,
    lowered: &super::TextStyles,
    seen: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) -> bool {
    let mut scales = false;
    for node in nodes {
        scales |= match node {
            Node::Element {
                tag,
                attrs,
                positional,
                children,
                span,
                instance,
            } => {
                let svg = context.svg || tag == "svg";
                if svg
                    && matches!(
                        tag.as_str(),
                        "defs" | "symbol" | "clipPath" | "mask" | "pattern" | "marker"
                    )
                {
                    continue;
                }
                let resolved = resolve_attrs(attrs, styles);
                let known_class = resolved.is_some();
                let fallback: Vec<&Attr>;
                let all = match &resolved {
                    Some(r) => r.as_slice(),
                    None => {
                        fallback = attrs.iter().filter(|a| a.name != "class").collect();
                        AttrSlice::Refs(&fallback)
                    }
                };
                let effective = lowered.get(&(*span, *instance, tag.clone()));
                let layout = match effective {
                    Some(Some(style)) => AttrSlice::Direct(&style.layout),
                    _ => all,
                };
                if matches!(effective, Some(None))
                    || layout
                        .last("display")
                        .is_some_and(|a| literal_word(a, &["none"]))
                {
                    continue;
                }
                let heading = tag == "text"
                    && matches!(all.last("role").map(|a| &a.value), Some(Expr::Str(v, _)) if v == "heading");
                let field = matches!(tag.as_str(), "input" | "textarea")
                    && contract_syntax::input_control(tag, attrs).is_none();
                let base = if (tag == "button" || field) && !context.web_only {
                    match effective.and_then(|s| s.as_ref()).and_then(|s| s.native) {
                        Some(true) if known_class => Some(true),
                        Some(false) if known_class => inherited,
                        _ => None,
                    }
                } else {
                    inherited
                };
                let default = if !known_class {
                    None
                } else if heading {
                    Some(true)
                } else {
                    base
                };
                let font_row = match effective {
                    Some(Some(style)) => style.font.as_ref(),
                    _ => all.find_last(|a| matches!(a.name.as_str(), "font" | "font-size")),
                };
                let font = if matches!(effective, Some(None)) {
                    None
                } else {
                    scaling_font(font_row, inherited, base, default)
                };
                let child_context = TextContext {
                    inline: !svg && tag == "text",
                    svg: svg && tag != "foreignObject",
                    web_only: context.web_only || tag == "foreignObject",
                };
                let child_scales =
                    text_widths(children, font, child_context, styles, lowered, seen, out);
                if svg {
                    continue;
                }
                let text = positional
                    .first()
                    .or_else(|| all.last("text").map(|a| &a.value));
                let text_scales = if tag == "text" && text.is_some() {
                    font == Some(true) && !matches!(text, Some(Expr::Str(s, _)) if s.is_empty())
                } else {
                    (field && font == Some(true)) || child_scales
                };
                let parent_axis = effective
                    .and_then(|style| style.as_ref())
                    .and_then(|style| style.parent_horizontal_flex);
                if let Some(bound) = proven_width(layout, font_row, parent_axis) {
                    if text_scales
                        && known_class
                        && !(tag == "text" && context.inline)
                        && seen.insert((span.source_id, span.line, span.col, span.end_col))
                    {
                        out.push(LowerError {
                            id: "lower-text-px-width",
                            message: format!("this box's absolute `{}` keeps its width bounded while its text can grow at accessibility sizes and may overrun it: express the width and its bounds in `rem` (for example, `{}=\"3rem\"`) so they follow the root font, or let the content determine the width. Native Apple controls use the Apple control font, which can scale with Dynamic Type; web controls inherit, and Linux control defaults are fixed", bound.name, bound.name),
                            span: *span,
                        });
                    }
                }
                text_scales
                    && known_class
                    && known_display(layout)
                    && in_flow(layout)
                    && tag != "dialog"
                    && layout.last("popover").is_none()
            }
            Node::Use { children, .. } => text_widths(
                children,
                None,
                TextContext::default(),
                styles,
                lowered,
                seen,
                out,
            ),
            // Every list is walked, so not `any`.
            node => {
                let mut yes = false;
                for list in node.child_lists() {
                    yes |= text_widths(list, inherited, context, styles, lowered, seen, out);
                }
                yes
            }
        };
    }
    scales
}
