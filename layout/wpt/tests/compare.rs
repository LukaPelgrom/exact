mod margins;
mod positioned;

use crate::{
    document::{js_space, AhemLoad, Document, DomNode},
    model::{display_name, grid_area_parent, Case, LaidOut},
    model_names::flex,
    mutations::{ElementRef, ScriptAction},
};
use exact_layout::*;
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
    sync::LazyLock,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    OffsetSize(usize),
    Offset(usize),
    Client(usize),
    Scroll(usize),
    Bounds(usize),
    Total(usize),
    Display,
    Padding(usize),
    Margin(usize),
}

const ATTRIBUTES: [(&str, Metric); 21] = {
    use Metric::*;
    [
        ("data-expected-width", OffsetSize(0)),
        ("data-expected-height", OffsetSize(1)),
        ("data-offset-x", Offset(0)),
        ("data-offset-y", Offset(1)),
        ("data-expected-client-width", Client(0)),
        ("data-expected-client-height", Client(1)),
        ("data-expected-scroll-width", Scroll(0)),
        ("data-expected-scroll-height", Scroll(1)),
        ("data-expected-bounding-client-rect-width", Bounds(0)),
        ("data-expected-bounding-client-rect-height", Bounds(1)),
        ("data-total-x", Total(0)),
        ("data-total-y", Total(1)),
        ("data-expected-display", Display),
        ("data-expected-padding-top", Padding(0)),
        ("data-expected-padding-bottom", Padding(2)),
        ("data-expected-padding-left", Padding(3)),
        ("data-expected-padding-right", Padding(1)),
        ("data-expected-margin-top", Margin(0)),
        ("data-expected-margin-bottom", Margin(2)),
        ("data-expected-margin-left", Margin(3)),
        ("data-expected-margin-right", Margin(1)),
    ]
};

enum Expected {
    Number(f64),
    Text(String),
}
struct Assertion {
    attribute: &'static str,
    metric: Metric,
    value: Expected,
}

fn offset_parent(
    doc: &Document<'_>,
    tree: &SimpleTree,
    nodes: &[NodeKey],
    index: usize,
) -> Option<usize> {
    let position = tree.style(nodes[index]).position;
    if position == Position::Fixed {
        return None;
    }
    doc.ancestors(index).find(|&parent| {
        doc.elements[parent].name == "body"
            || tree.style(nodes[parent]).position != Position::Static
            || (position == Position::Static
                && matches!(doc.elements[parent].name.as_str(), "table" | "td"))
    })
}

pub type AttributeWrites = BTreeMap<usize, BTreeMap<String, String>>;

pub struct Checks {
    by_element: Vec<(usize, Vec<Assertion>)>,
    progress_body: Option<NodeKey>,
}

#[derive(Clone, Copy)]
pub enum Progress<'a> {
    Static(Option<usize>),
    Script {
        pending: Option<&'a BTreeSet<usize>>,
        after_first: bool,
    },
}

pub fn may_check_offset(doc: &Document<'_>, include: impl Fn(usize) -> bool) -> bool {
    // Scripts can change both the visited elements and their expectations.
    if !doc.actions.is_empty() {
        return (0..doc.elements.len()).any(include);
    }
    doc.checked.iter().flatten().any(|&i| {
        include(i)
            && ATTRIBUTES.iter().any(|&(name, metric)| {
                matches!(metric, Metric::Offset(_) | Metric::Total(_))
                    && doc.elements[i]
                        .attrs
                        .get(name)
                        .is_some_and(|v| !v.is_empty())
            })
    })
}

fn only_metrics(doc: &Document<'_>, allow: impl Fn(usize, Metric) -> bool) -> bool {
    doc.actions.is_empty()
        && doc.checked.iter().flatten().all(|&i| {
            let node = &doc.elements[i];
            ATTRIBUTES
                .iter()
                .all(|&(name, metric)| !node.attrs.contains_key(name) || allow(i, metric))
        })
}

fn only_item_metrics(doc: &Document<'_>, allow: impl Fn(usize, Metric) -> bool) -> bool {
    only_metrics(doc, |i, metric| {
        doc.elements[i].parent.is_some_and(|p| allow(p, metric))
    })
}

pub fn only_scroll_heights(doc: &Document<'_>, local: impl Fn(usize) -> bool) -> bool {
    only_metrics(doc, |i, metric| metric == Metric::Scroll(1) && local(i))
}

pub fn only_item_offsets(doc: &Document<'_>, accepts: impl Fn(usize, usize) -> bool) -> bool {
    only_item_metrics(
        doc,
        |parent, metric| matches!(metric, Metric::Offset(axis) if accepts(parent, axis)),
    )
}

pub fn only_item_client_sizes(doc: &Document<'_>, accepts: impl Fn(usize) -> bool) -> bool {
    only_client_sizes(doc, |i| doc.elements[i].parent.is_some_and(&accepts))
}

pub fn only_client_sizes(doc: &Document<'_>, accepts: impl Fn(usize) -> bool) -> bool {
    only_metrics(doc, |i, metric| {
        matches!(metric, Metric::Client(_)) && accepts(i)
    })
}

pub fn only_item_widths(doc: &Document<'_>, container: usize) -> bool {
    only_item_metrics(doc, |parent, metric| {
        parent == container
            && matches!(
                metric,
                Metric::Client(0) | Metric::OffsetSize(0) | Metric::Bounds(0)
            )
    })
}

pub fn only_float_sizes(doc: &Document<'_>, body: usize, floated: impl Fn(usize) -> bool) -> bool {
    only_local_geometry(
        doc,
        |index| {
            std::iter::once(index)
                .chain(doc.ancestors(index))
                .any(|i| doc.elements[i].parent == Some(body) && floated(i))
        },
        |_| false,
    )
}

// The size predicate covers only the border box. CSSOM View §6 gives
// client sizes separate rules for inline boxes and scrollbars.
fn local_metric(metric: Metric, size: impl Fn(usize) -> bool, offset: impl Fn() -> bool) -> bool {
    match metric {
        Metric::OffsetSize(axis) | Metric::Bounds(axis) => size(axis),
        Metric::Offset(_) => offset(),
        _ => false,
    }
}

fn local_metrics(node: &DomNode, size: impl Fn(usize) -> bool, offset: impl Fn() -> bool) -> bool {
    ATTRIBUTES.iter().all(|&(name, metric)| {
        !node.attrs.contains_key(name) || local_metric(metric, &size, &offset)
    })
}

pub fn only_border_boxes(doc: &Document<'_>, offset: impl Fn(usize) -> bool) -> bool {
    only_metrics(doc, |i, metric| {
        local_metric(metric, |_| true, || offset(i))
    })
}

pub fn only_local_geometry(
    doc: &Document<'_>,
    local_size: impl Fn(usize) -> bool,
    local_parent: impl Fn(usize) -> bool,
) -> bool {
    let local = |i: usize| {
        let node = &doc.elements[i];
        local_metrics(
            node,
            |_| local_size(i),
            || node.parent.is_some_and(&local_parent),
        )
    };
    if doc.actions.is_empty() {
        doc.checked.iter().flatten().copied().all(local)
    } else {
        // Scripted visits are collected during replay. Check every possible
        // target up front and require the expectations to stay unchanged.
        !doc.actions.iter().any(|action| {
            matches!(
                action,
                ScriptAction::SetDataAttr { .. }
                    | ScriptAction::SetViewportSize { .. }
                    | ScriptAction::SetMeasuredSizes { .. }
                    | ScriptAction::SelectMeasurements { .. }
            )
        }) && (0..doc.elements.len()).all(local)
    }
}

pub fn only_subtree_geometry(
    doc: &Document<'_>,
    local_size: impl Fn(usize, usize) -> bool,
    offset_parent: impl Fn(usize) -> bool,
) -> bool {
    let offset = |i| doc.ancestors(i).any(&offset_parent);
    doc.elements
        .iter()
        .enumerate()
        .all(|(i, node)| local_metrics(node, |axis| local_size(i, axis), || offset(i)))
        && doc.actions.iter().all(|action| match action {
            ScriptAction::SetDataAttr {
                target: ElementRef::Index(i),
                attr,
                ..
            } => ATTRIBUTES.iter().any(|&(name, metric)| {
                name == attr && local_metric(metric, |axis| local_size(*i, axis), || offset(*i))
            }),
            ScriptAction::SetDataAttr { .. }
            | ScriptAction::SetMeasuredSizes { .. }
            | ScriptAction::SelectMeasurements { .. } => false,
            ScriptAction::SetViewportSize { target, axis, .. } => {
                target.resolve(doc).is_some_and(|i| local_size(i, *axis))
            }
            _ => true,
        })
}

pub fn only_item_edges(doc: &Document<'_>, grid: usize) -> bool {
    doc.elements.iter().all(|node| {
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !node.attrs.contains_key(name)
                || (node.parent == Some(grid)
                    && matches!(metric, Metric::Margin(_) | Metric::Padding(_)))
        })
    })
}

pub fn only_box_sizes(doc: &Document<'_>, allow: impl Fn(usize, usize) -> bool) -> bool {
    doc.actions.is_empty() && box_size_attributes(doc, allow)
}

pub fn box_size_attributes(doc: &Document<'_>, allow: impl Fn(usize, usize) -> bool) -> bool {
    doc.elements.iter().enumerate().all(|(i, node)| {
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !node.attrs.contains_key(name)
                || match metric {
                    Metric::OffsetSize(a) | Metric::Bounds(a) | Metric::Client(a) => allow(i, a),
                    _ => false,
                }
        })
    })
}

pub fn checked_size_axis(
    doc: &Document<'_>,
    body: usize,
    local_offset: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut axis = None;
    for (i, node) in doc.elements.iter().enumerate() {
        for &(name, metric) in &ATTRIBUTES {
            if !node.attrs.contains_key(name) {
                continue;
            }
            let current = match metric {
                Metric::OffsetSize(a) | Metric::Bounds(a) => a,
                Metric::Offset(0) if local_offset(i) => 0,
                Metric::Client(1) if node.parent == Some(body) => 1,
                _ => return None,
            };
            if i <= body || axis.is_some_and(|previous| previous != current) {
                return None;
            }
            axis = Some(current);
        }
    }
    axis
}

fn contained_scrollport(style: &BoxStyle) -> bool {
    style.size_containment().is_some()
        && style.display == Display::InlineBlock
        && style.is_scroll_container()
}

// A shifted block contributes its overflow through the grid until a
// clipping ancestor intervenes (CSS Overflow 3 §2.2). A sticky offset
// would instead depend on the scroll position.
fn grid_scroll_height(tree: &SimpleTree, node: NodeKey) -> bool {
    fn in_flow(tree: &SimpleTree, key: NodeKey) -> bool {
        let s = tree.style(key);
        s.writing == Writing::default()
            && matches!(s.display, Display::Grid | Display::Block)
            && matches!(s.position, Position::Static | Position::Relative)
            && s.float == FloatSide::None
            && tree.children(key).iter().all(|&child| in_flow(tree, child))
    }
    let [grid] = tree.children(node) else {
        return false;
    };
    let s = tree.style(node);
    s.display == Display::Block
        && s.writing == Writing::default()
        && s.position == Position::Static
        && s.float == FloatSide::None
        && s.overflow == [Overflow::Auto; 2]
        && s.padding.into_iter().all(LengthValue::is_zero_px)
        && s.size
            .into_iter()
            .all(|v| matches!(v, LengthValue::Px(n) if n > 0.))
        && tree.style(*grid).display == Display::Grid
        && in_flow(tree, *grid)
}

pub fn only_contained_sizes(doc: &Document<'_>, computed: &[crate::parity::Computed]) -> bool {
    doc.checked.iter().flatten().all(|&i| {
        let style = &computed[i].style;
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !doc.elements[i].attrs.contains_key(name)
                || match metric {
                    Metric::Client(_) | Metric::OffsetSize(_) | Metric::Bounds(_) => {
                        style.size_containment().is_some() || style.display == Display::InlineFlex
                    }
                    Metric::Scroll(_) => contained_scrollport(style),
                    _ => false,
                }
        })
    })
}

pub fn only_table_widths(doc: &Document<'_>) -> bool {
    doc.actions.is_empty()
        && doc.checked.iter().flatten().all(|&i| {
            let node = &doc.elements[i];
            ATTRIBUTES.iter().all(|&(name, metric)| {
                !node.attrs.contains_key(name)
                    || (matches!(node.name.as_str(), "table" | "tbody" | "tr" | "td")
                        && matches!(metric, Metric::OffsetSize(0) | Metric::Bounds(0)))
            })
        })
}

pub fn only_replaced_sizes(doc: &Document<'_>, body: usize) -> bool {
    doc.elements.iter().enumerate().all(|(i, node)| {
        ATTRIBUTES.iter().all(|&(name, metric)| {
            !node.attrs.contains_key(name)
                || (i > body && matches!(metric, Metric::Client(0)))
                || (i > body
                    && node.parent != Some(body)
                    && matches!(metric, Metric::Client(1) | Metric::Bounds(_)))
        })
    })
}

#[derive(Clone, Debug)]
pub struct Difference {
    pub element: String,
    pub attribute: &'static str,
    pub expected: String,
    pub got: String,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub harness_tests: usize,
    pub calls: usize,
    pub elements: usize,
    pub expectations: usize,
    pub difference: Option<Difference>,
}

fn raw_sides(sides: LayoutSides) -> [f64; 4] {
    [sides.top, sides.right, sides.bottom, sides.left].map(LayoutUnit::to_f64)
}

fn js_number(value: &str) -> f64 {
    static DECIMAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:Infinity|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)$").unwrap()
    });
    let value = value.trim_matches(js_space);
    if value.is_empty() {
        return 0.;
    }
    let radix = match value.as_bytes().get(..2) {
        Some(b"0x" | b"0X") => Some(16),
        Some(b"0o" | b"0O") => Some(8),
        Some(b"0b" | b"0B") => Some(2),
        _ => None,
    };
    if let Some(radix) = radix {
        let digits = &value[2..];
        if !digits.is_empty() {
            // Above the exact integer range every representable layout value fails.
            return digits
                .chars()
                .try_fold(0., |n, c| {
                    Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
                })
                .unwrap_or(f64::NAN);
        }
        return f64::NAN;
    }
    if DECIMAL.is_match(value) {
        value.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn px_string(value: f32) -> String {
    if value == 0. {
        "0".into()
    } else {
        value.to_string()
    }
}

pub(crate) fn integer_px(value: LengthValue) -> bool {
    matches!(value, LengthValue::Px(value) if value.fract() == 0.)
}

fn relative_inline_top(
    doc: &Document<'_>,
    tree: &SimpleTree,
    nodes: &[NodeKey],
    index: usize,
) -> bool {
    let Some(parent) = doc.elements[index].parent else {
        return false;
    };
    let Some(container) = doc.elements[parent].parent else {
        return false;
    };
    let key = nodes[index];
    let item = tree.style(nodes[parent]);
    doc.single_static_check()
        // A full line can break before the opening edge of an inline
        // whose first character is a collapsible space.
        && tree.children(nodes[parent]) == [key]
        && tree.style(key).position == Position::Relative
        && tree.text_style(key).font.font.0 == crate::ahem::AHEM_FACE.0
        && tree.children(key).is_empty()
        && !tree.text(key).trim().is_empty()
        && item.display == Display::Block
        && matches!(item.position, Position::Static | Position::Relative)
        && flex(tree.style(nodes[container]).display)
        && [index, parent, container]
            .iter()
            .all(|&i| tree.style(nodes[i]).writing.mode == WritingMode::HorizontalTb)
}

// check-layout-th.js accumulates checkedLayout across the call. A flex
// item can take part in sizing its siblings without a size assertion of
// its own. Require the selector to cover the entire in-flow item list.
fn complete_flex_group(
    doc: &Document<'_>,
    tree: &SimpleTree,
    nodes: &[NodeKey],
    hidden: &[bool],
) -> bool {
    let Some(&[parent, _]) = doc.checked.first().map(Vec::as_slice) else {
        return false;
    };
    if doc.calls != 1
        || !doc.checks_during_parse()
        || !doc.stable_when_logging()
        || hidden[parent]
        || !flex(tree.style(nodes[parent]).display)
    {
        return false;
    }
    let children = tree.children(nodes[parent]);
    children.len() == doc.checked.len()
        && children.iter().zip(&doc.checked).all(|(&child, visits)| {
            let &[p, target] = visits.as_slice() else {
                return false;
            };
            let style = tree.style(child);
            p == parent
                && nodes[target] == child
                && !hidden[target]
                && style.display != Display::Contents
                && matches!(style.position, Position::Static | Position::Relative)
        })
        && only_item_metrics(doc, |p, metric| {
            p == parent && matches!(metric, Metric::OffsetSize(_) | Metric::Bounds(_))
        })
}

impl Checks {
    pub fn new(doc: &Document<'_>, case: &Case, writes: &AttributeWrites) -> Result<Self, String> {
        let checks = Self::from_visits_with_overrides(
            doc,
            case.tree(),
            &case.nodes,
            &case.hidden,
            &doc.checked,
            writes,
            Progress::Static(case.flex_progress),
        )?;
        checks.check_inline_white_space(doc, case)?;
        Ok(checks)
    }

    fn check_inline_white_space(&self, doc: &Document<'_>, case: &Case) -> Result<(), String> {
        let tree = case.tree();
        let inline = |i: usize| {
            let style = tree.style(case.nodes[i]);
            !case.hidden[i] && style.display == Display::Inline && !style.leaf_sizing.is_replaced()
        };
        let flex_text = doc.ahem == AhemLoad::FlexAtLoad
            || doc.elements.iter().any(|node| node.name == "label")
            || self.by_element.iter().any(|(i, checks)| {
                inline(*i) && checks.iter().any(|c| c.metric == Metric::Offset(1))
            });
        // Changing white-space within a run can make a trial break
        // consume a hanging tab again at the next forced break.
        let space = |i: usize| tree.text_style(case.nodes[i]).white_space;
        if flex_text
            && doc
                .elements
                .iter()
                .enumerate()
                .any(|(i, node)| inline(i) && node.parent.is_some_and(|p| space(p) != space(i)))
        {
            return Err("inline white space".into());
        }
        Ok(())
    }

    pub fn from_visits_with_overrides(
        doc: &Document<'_>,
        tree: &SimpleTree,
        nodes: &[NodeKey],
        hidden: &[bool],
        visit_lists: &[Vec<usize>],
        attr_overrides: &AttributeWrites,
        progress: Progress<'_>,
    ) -> Result<Self, String> {
        let mut by_element = Vec::new();
        let group = complete_flex_group(doc, tree, nodes, hidden);
        for visits in visit_lists {
            let before = by_element.len();
            Self::visit(
                doc,
                tree,
                nodes,
                hidden,
                visits,
                attr_overrides,
                &mut by_element,
            )?;
            if by_element.len() != before {
                continue;
            }
            let allowed = match (progress, visits.as_slice()) {
                (
                    Progress::Script {
                        pending: Some(grids),
                        ..
                    },
                    [_, grid, ..],
                ) => grids.contains(grid),
                (Progress::Static(Some(log)), [_, target]) => *target == log,
                (Progress::Static(None), _) => group,
                _ => false,
            };
            if !allowed {
                return Err("unchecked target".into());
            }
        }
        if by_element.is_empty() {
            return Err("no checked expectations".into());
        }
        // The browser samples the viewport on entry to each call. Static
        // calls share one layout, while a script can resize between calls.
        let log = doc.harness_log();
        let visible = log.is_some_and(|i| !hidden[i]);
        let reserve = match progress {
            Progress::Static(_) => visible && doc.calls > 1,
            Progress::Script {
                pending,
                after_first,
            } => after_first && (visible || pending.is_some()),
        };
        let checks = Self {
            by_element,
            progress_body: if reserve {
                Some(nodes[ElementRef::Body.resolve(doc).ok_or("harness log")?])
            } else {
                None
            },
        };
        if let Some(log) = log {
            let flex_widths = matches!(progress, Progress::Static(Some(i)) if i == log);
            checks.check_log(doc, tree, nodes, log, hidden[log], flex_widths)?;
        }
        Ok(checks)
    }

    fn check_log(
        &self,
        doc: &Document<'_>,
        tree: &SimpleTree,
        nodes: &[NodeKey],
        log: usize,
        hidden: bool,
        flex_widths: bool,
    ) -> Result<(), String> {
        // Clearing even a hidden log can detach an active stylesheet.
        let replaced = |i| i == log || doc.ancestors(i).any(|p| p == log);
        if self.by_element.iter().any(|&(i, _)| replaced(i))
            || doc
                .elements
                .iter()
                .enumerate()
                .skip(log)
                .any(|(i, node)| matches!(node.name.as_str(), "style" | "link") && replaced(i))
        {
            return Err("harness log".into());
        }
        if hidden || flex_widths {
            return Ok(());
        }
        // Progress text can change the containing block or the sizes and
        // positions of siblings on either side of a flex or grid item.
        let block = |i: usize| {
            let s = tree.style(nodes[i]);
            s.display == Display::Block
                && s.writing == Writing::default()
                && s.position == Position::Static
                && s.aspect_ratio.is_none()
                && s.align_content == AlignContent::Normal
                && !s.establishes_columns()
                && !s.uses_intrinsic_keyword(0)
        };
        let Some(body) = doc.elements[log]
            .parent
            .filter(|&p| doc.elements[p].name == "body")
        else {
            return Err("harness log".into());
        };
        if !tree.contains(nodes[log]) || !block(0) || !block(body) {
            return Err("harness log".into());
        }
        // A later block can gain width when the log pushes it past a
        // float or the harness removes a float from the log itself.
        let mut stable_x = true;
        let mut adjoining = false;
        for (i, &node) in nodes.iter().enumerate() {
            if !tree.contains(node) {
                continue;
            }
            let style = tree.style(node);
            if style.float != FloatSide::None {
                if i <= log || replaced(i) {
                    return Err("harness log".into());
                }
                stable_x = false;
            }
            // The new line breaks margin collapse through an empty log.
            if i >= log && (!style.margin[0].is_zero_px() || !style.margin[2].is_zero_px()) {
                adjoining = true;
            }
        }
        if !block(log) {
            // Moving a sibling to the next line preserves the body's width
            // offer, including the offer for a shrink-to-fit inline block.
            let direct = stable_x
                && tree.style(nodes[log]).display == Display::InlineBlock
                && only_item_widths(doc, body)
                && self.by_element.iter().all(|&(i, _)| {
                    let s = tree.style(nodes[i]);
                    matches!(s.display, Display::Flex | Display::InlineBlock)
                        && s.position == Position::Static
                });
            if !direct {
                return Err("harness log".into());
            }
        }
        for &(i, ref checks) in &self.by_element {
            if i == 0 || i == body {
                return Err("harness log".into());
            }
            let moved = checks.iter().any(|check| match check.metric {
                Metric::Offset(a) | Metric::Total(a) => a != 0 || !stable_x,
                _ => false,
            });
            if !moved {
                continue;
            }
            // Progress can change a sticky box's clamp at either end of
            // its containing block. A later offset parent alone is no proof.
            let stable = if i < log {
                !adjoining
            } else {
                offset_parent(doc, tree, nodes, i).is_some_and(|p| p > log)
            };
            if !stable || tree.style(nodes[i]).position == Position::Sticky {
                return Err("harness log".into());
            }
        }
        Ok(())
    }

    fn visit(
        doc: &Document<'_>,
        tree: &SimpleTree,
        nodes: &[NodeKey],
        hidden: &[bool],
        visits: &[usize],
        attr_overrides: &AttributeWrites,
        by_element: &mut Vec<(usize, Vec<Assertion>)>,
    ) -> Result<(), String> {
        for &index in visits {
            let node = &doc.elements[index];
            let overrides = attr_overrides.get(&index);
            for name in node
                .attrs
                .keys()
                .chain(overrides.into_iter().flat_map(|m| m.keys()))
                .filter(|name| name.starts_with("data-"))
            {
                if !name.starts_with("data-test")
                    && name != "data-anchor-polyfill"
                    && !ATTRIBUTES.iter().any(|(key, _)| key == name)
                {
                    return Err(format!("expectation {name}"));
                }
            }
            let style = tree.style(nodes[index]);
            let mut assertions = Vec::new();
            let serializable_edge = |value: LengthValue, metric| {
                if !value.is_percentage() || hidden[index] {
                    return integer_px(value);
                }
                let eligible = matches!(style.position, Position::Static | Position::Relative)
                    || (style.position == Position::Absolute
                        && matches!(metric, Metric::Padding(_)));
                eligible
                    && grid_area_parent(doc, index, style.position, |p| tree.style(nodes[p]))
                        .is_some()
            };
            for (attribute, metric) in ATTRIBUTES {
                let raw = overrides
                    .and_then(|m| m.get(attribute))
                    .or_else(|| node.attrs.get(attribute))
                    .filter(|value| !value.is_empty());
                let Some(value) = raw else {
                    continue;
                };
                let value = match metric {
                    Metric::Display | Metric::Padding(_) | Metric::Margin(_) => {
                        Expected::Text(value.clone())
                    }
                    _ => Expected::Number(js_number(value)),
                };
                if style.display == Display::Inline
                    && !style.leaf_sizing.is_replaced()
                    && !hidden[index]
                    && !matches!(metric, Metric::Display | Metric::Client(_))
                {
                    if metric != Metric::Offset(1) || !relative_inline_top(doc, tree, nodes, index)
                    {
                        return Err("inline CSSOM geometry".into());
                    }
                } else if doc.ahem == AhemLoad::FlexAtLoad
                    && style.size_containment().is_none()
                    && (!matches!(style.position, Position::Static | Position::Relative)
                        || !(flex(style.display)
                            || node
                                .parent
                                .is_some_and(|p| flex(tree.style(nodes[p]).display))))
                {
                    return Err("font".into());
                }
                if let Metric::Margin(side) = metric {
                    let margin = style.margin[side];
                    let automatic = margin == LengthValue::Auto && !hidden[index];
                    if !automatic && !serializable_edge(margin, metric) {
                        return Err("margin serialization".into());
                    }
                }
                if matches!(metric, Metric::Padding(side) if !serializable_edge(style.padding[side], metric))
                {
                    return Err("padding serialization".into());
                }
                if let Metric::Scroll(axis) = metric {
                    let grid_height = axis == 1
                        && doc.actions.is_empty()
                        && node.parent.is_some_and(|p| doc.elements[p].name == "body")
                        && grid_scroll_height(tree, nodes[index]);
                    if index == 0
                        || (!hidden[index] && !contained_scrollport(style) && !grid_height)
                    {
                        return Err("scrolling area".into());
                    }
                }
                if matches!(metric, Metric::Offset(_) | Metric::Total(_))
                    && doc.ancestors(index).any(|parent| {
                        let s = tree.style(nodes[parent]);
                        s.display == Display::Inline && s.position != Position::Static
                    })
                {
                    return Err("inline offset parent".into());
                }
                assertions.push(Assertion {
                    attribute,
                    metric,
                    value,
                });
            }
            if !assertions.is_empty() {
                by_element.push((index, assertions));
            }
        }
        Ok(())
    }

    pub fn compare(
        &self,
        doc: &Document<'_>,
        nodes: &[NodeKey],
        hidden: &[bool],
        rtl: bool,
        laid: &LaidOut,
        select: impl Fn(&str) -> bool,
    ) -> Result<Reading, String> {
        positioned::check_flex(doc, laid, nodes, hidden)?;
        let mut frames = frames(laid);
        // A baseline at least one em below the top clears the default
        // serif ascent. Its descent can still change the row's height
        // and the position of every later line.
        for &i in &laid.lines.unverified_rows {
            let key = nodes[i];
            let em = crate::parity::unit(laid.job.tree().text_style(key).font.size);
            let lines = frames
                .get(&key)
                .and_then(|f| f.fragment.lines)
                .ok_or("font")?;
            if !local_metrics(&doc.elements[i], |axis| axis == 0, || true)
                || !laid
                    .job
                    .arena()
                    .with_lines(lines, |rows| matches!(rows, [row] if row.baseline >= em))
            {
                return Err("font".into());
            }
        }
        // The inline edge can wrap independently of its neighbor in
        // the original DOM. Require both anonymous runs to fit (CSS 2 §9.2.1.1).
        for &i in &laid.lines.split_runs {
            let f = &frames.get(&nodes[i]).ok_or("block in inline")?.fragment;
            let width =
                f.size.width - f.border.left - f.border.right - f.padding.left - f.padding.right;
            if f.lines.is_some_and(|lines| {
                laid.job.arena().with_lines(lines, |rows| {
                    rows.len() > 2 || rows.iter().any(|row| row.used > width)
                })
            }) {
                return Err("block in inline".into());
            }
        }
        if self.progress_body.is_some() && !laid.lines.plain_progress {
            return Err("harness log".into());
        }
        if unsupported_overflow(laid, &frames, rtl, self.progress_body) {
            return Err("scrollbar geometry".into());
        }
        project_sticky(laid, &mut frames)?;
        let mut reading = Reading {
            harness_tests: doc.harness_tests,
            calls: doc.calls,
            ..Reading::default()
        };
        for (index, checks) in &self.by_element {
            let index = *index;
            let mut count_element = false;
            for check in checks.iter().filter(|check| select(check.attribute)) {
                let actual = observe(doc, nodes, hidden, laid, &frames, index, check.metric)?;
                count_element = true;
                reading.expectations += 1;
                let (equal, expected) = match &check.value {
                    Expected::Number(expected) => (
                        matches!(actual, Actual::Number(number) if number == *expected || (number - *expected).abs() < 1.),
                        expected.to_string(),
                    ),
                    Expected::Text(expected) => (
                        matches!(&actual, Actual::Text(text) if text == expected),
                        expected.clone(),
                    ),
                };
                if !equal && reading.difference.is_none() {
                    let node = &doc.elements[index];
                    let element = node
                        .attrs
                        .get("id")
                        .filter(|id| !id.is_empty())
                        .map_or_else(
                            || format!("{}[{index}]", node.name),
                            |id| format!("{}#{id}[{index}]", node.name),
                        );
                    reading.difference = Some(Difference {
                        element,
                        attribute: check.attribute,
                        expected,
                        got: actual.string(),
                    });
                }
            }
            reading.elements += usize::from(count_element);
        }
        Ok(reading)
    }
}

struct BoxGeometry {
    fragment: Rc<Fragment>,
    origin: [f64; 2],
    parent: Option<NodeKey>,
    offset_in_parent: [LayoutUnit; 2],
    inside_scrollport: bool,
    sticky: LayoutPoint,
}

fn frames(laid: &LaidOut) -> HashMap<NodeKey, BoxGeometry> {
    let mut frames = HashMap::new();
    let mut stack = vec![(laid.root, [0., 0.], None, [LayoutUnit::ZERO; 2], false)];
    while let Some((id, origin, parent, offset_in_parent, inside_scrollport)) = stack.pop() {
        let fragment = laid.job.arena().get(id);
        stack.extend(fragment.children.iter().map(|child| {
            (
                laid.job.published_child(child.fragment),
                [
                    origin[0] + child.offset.x.to_f64(),
                    origin[1] + child.offset.y.to_f64(),
                ],
                Some(fragment.node),
                [child.offset.x, child.offset.y],
                inside_scrollport || fragment.scroll.is_some(),
            )
        }));
        // CSSOM View §7 takes offsetTop from the first box in line order.
        if fragment.index != 0 && laid.job.tree().style(fragment.node).display == Display::Inline {
            continue;
        }
        frames.insert(
            fragment.node,
            BoxGeometry {
                fragment,
                origin,
                parent,
                offset_in_parent,
                inside_scrollport,
                sticky: LayoutPoint::default(),
            },
        );
    }
    frames
}

fn project_sticky(
    laid: &LaidOut,
    frames: &mut HashMap<NodeKey, BoxGeometry>,
) -> Result<(), String> {
    let job = &laid.job;
    if !frames
        .keys()
        .any(|&key| job.tree().style(key).position == Position::Sticky)
    {
        return Ok(());
    }
    let [width, height] = crate::VIEWPORT.map(crate::parity::unit);
    let constraints = job
        .sticky_constraints(LayoutSize { width, height }, LayoutPoint::default())
        .map_err(|reason| match reason {
            LayoutRefusal::UnlinkedSolver(name) => name.to_owned(),
            other => format!("sticky projection {other:?}"),
        })?;
    for (key, constraint) in constraints {
        // Percentage margins use the containing block's inline size.
        // The projection reads the item's inline basis instead.
        let style = job.tree().style(key);
        if style.writing.mode.is_vertical() != constraint.writing.mode.is_vertical()
            && style
                .margin
                .iter()
                .any(|m| m.reads_basis(job.tree().calc_table()))
        {
            return Err("sticky orthogonal margin".into());
        }
        // The solver currently insets the sticky view rectangle by the
        // scroller's padding (LLP 1186.000 S8.3).
        if let Some(scroller) = constraint.scroller {
            let port = frames.get(&scroller).ok_or("sticky projection")?;
            if port.fragment.padding != LayoutSides::default() {
                return Err("sticky scroller padding".into());
            }
        }
        let frame = frames.get_mut(&key).ok_or("sticky projection")?;
        frame.sticky = constraint.offset(LayoutPoint::default());
    }
    Ok(())
}

enum Actual {
    Number(f64),
    Text(String),
    Missing,
}
impl Actual {
    fn string(self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(text) => text,
            Self::Missing => "no published box".into(),
        }
    }
}

// In the pinned browser, offset and client sizes round the length itself.
// Rounding the two edges separately can add a pixel to a scrollbar measurement.
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The largest a margin can be: a percentage or `calc()` resolves against a
/// containing block no wider than the widest box or the viewport.
fn margin_bound(laid: &LaidOut, value: LengthValue, widest: f64) -> f64 {
    let (px, fraction) = match value {
        LengthValue::Px(px) => (f64::from(px), 0.),
        LengthValue::Percent(percent) => (0., f64::from(percent) / 100.),
        LengthValue::AuthoredPercent(percent) => (0., percent.fraction()),
        LengthValue::Calc(id) => {
            return laid.job.tree().calc.upper_bound(id, widest).max(0.);
        }
        LengthValue::Auto => (0., 0.),
        LengthValue::Keyword(k) => panic!("{} is not a margin length", k.name()),
    };
    (px + fraction.max(0.) * widest).max(0.)
}

// With both minima zero the flex item can shrink below its fixed child.
// The overlay scrollbar takes no space from the item's cross size.
fn flex_scrollport(tree: &SimpleTree, frame: &BoxGeometry) -> bool {
    let key = frame.fragment.node;
    let [child] = tree.children(key) else {
        return false;
    };
    let item = tree.style(key);
    let content = tree.style(*child);
    frame
        .parent
        .is_some_and(|p| matches!(tree.style(p).display, Display::Flex | Display::InlineFlex))
        && [item, content].into_iter().all(|s| {
            s.display == Display::Block
                && s.writing == Writing::default()
                && s.position == Position::Static
                && s.float == FloatSide::None
        })
        && item.overflow == [Overflow::Auto; 2]
        && item.min_size.into_iter().all(LengthValue::is_zero_px)
        && content
            .size
            .into_iter()
            .all(|v| matches!(v, LengthValue::Px(n) if n > 0.))
        && tree.children(*child).is_empty()
}

fn unsupported_scrollbar(tree: &SimpleTree, frame: &BoxGeometry, scroll: &ScrollGeometry) -> bool {
    let style = tree.style(frame.fragment.node);
    let x = usize::from(style.writing.mode.is_vertical());
    (style.overflow[x] == Overflow::Auto
        && (scroll.overflow.x < LayoutUnit::ZERO
            || (scroll.overflow.width > scroll.port.width
                && !contained_scrollport(style)
                && !flex_scrollport(tree, frame))))
        || (style.overflow[1 - x] == Overflow::Auto && scroll.overflow.y < LayoutUnit::ZERO)
}

fn unsupported_overflow(
    laid: &LaidOut,
    frames: &HashMap<NodeKey, BoxGeometry>,
    rtl: bool,
    progress_body: Option<NodeKey>,
) -> bool {
    let widest = frames
        .values()
        .map(|frame| frame.fragment.size.width.to_f64())
        .fold(f64::from(crate::VIEWPORT[0]), f64::max);
    frames.values().any(|frame| {
        let f = &frame.fragment;
        let style = laid.job.tree().style(f.node);
        if f.scroll
            .as_deref()
            .is_some_and(|s| unsupported_scrollbar(laid.job.tree(), frame, s))
        {
            return true;
        }
        // A scroll container clips its descendants. Its own border box and
        // trailing margins still contribute to the viewport (CSS Overflow §2.2).
        if frame.inside_scrollport {
            return false;
        }
        let o = f.overflow_for_parent(style);
        // The margin extends the border box. Descendant overflow can reach
        // past that edge without moving it (CSS Overflow §2.2).
        let margin = style.margin;
        let mut end = [
            (f.size.width.to_f64() + margin_bound(laid, margin[1], widest))
                .max(o.x.to_f64() + o.width.to_f64()),
            (f.size.height.to_f64() + margin_bound(laid, margin[2], widest))
                .max(o.y.to_f64() + o.height.to_f64()),
        ];
        if progress_body == Some(f.node) {
            // One em bounds each status character in the default serif face.
            let extra_digits = crate::document::MAX_VISITS.ilog10() as usize;
            let chars = "Running, 0 complete, 0 remain".len() + 2 * extra_digits;
            if f.size.width.to_f64() < chars as f64 * 16. {
                return true;
            }
            let m = crate::ahem::line_metrics(crate::ahem::DEFAULT_SERIF);
            let line = f64::from(m.ascent + m.descent + m.line_gap);
            // A line can split one collapsed margin. The largest positive
            // margin bounds the extra space, including through empty blocks.
            let mut separated = 0_f64;
            for &node in frames.keys().filter(|&&node| node != f.node) {
                let margin = laid.job.tree().style(node).margin;
                for edge in [margin[0], margin[2]] {
                    separated = separated.max(margin_bound(laid, edge, widest));
                }
            }
            end[1] += line + separated;
        }
        let past_end = [0, 1]
            .into_iter()
            .any(|axis| frame.origin[axis] + end[axis] > f64::from(crate::VIEWPORT[axis]));
        let start = o.x.to_f64().min(0.) - margin_bound(laid, margin[3], widest);
        past_end || (rtl && frame.origin[0] + start < 0.)
    })
}

pub fn client_size(
    doc: &Document<'_>,
    nodes: &[NodeKey],
    hidden: &[bool],
    laid: &LaidOut,
    index: usize,
) -> Result<[f64; 2], String> {
    let frames = frames(laid);
    let read = |axis| {
        observe(
            doc,
            nodes,
            hidden,
            laid,
            &frames,
            index,
            Metric::Client(axis),
        )
    };
    match (read(0)?, read(1)?) {
        (Actual::Number(width), Actual::Number(height)) => Ok([width, height]),
        _ => Err("script".into()),
    }
}

pub fn width_difference(
    doc: &Document<'_>,
    nodes: &[NodeKey],
    hidden: &[bool],
    laid: &LaidOut,
    index: usize,
    display: Display,
    overflow: Overflow,
) -> Result<f64, String> {
    let style = laid.job.tree().style(nodes[index]);
    if matches!(doc.elements[index].name.as_str(), "html" | "body")
        || hidden[index]
        || style.display != display
        || style.overflow != [overflow; 2]
    {
        return Err("script".into());
    }
    let frames = frames(laid);
    let read = |metric| observe(doc, nodes, hidden, laid, &frames, index, metric);
    match (read(Metric::OffsetSize(0))?, read(Metric::Client(0))?) {
        (Actual::Number(offset), Actual::Number(client)) => Ok(offset - client),
        _ => Err("script".into()),
    }
}

fn whole_pixels(value: f64, reason: &'static str) -> Result<Actual, &'static str> {
    if value.fract() != 0. {
        return Err(reason);
    }
    Ok(Actual::Text(value.to_string()))
}

fn observe(
    doc: &Document<'_>,
    nodes: &[NodeKey],
    hidden: &[bool],
    laid: &LaidOut,
    frames: &HashMap<NodeKey, BoxGeometry>,
    index: usize,
    metric: Metric,
) -> Result<Actual, &'static str> {
    let tree = laid.job.tree();
    let style = tree.style(nodes[index]);
    if metric == Metric::Display {
        return Ok(Actual::Text(
            display_name(&doc.elements[index].name, style.display).into(),
        ));
    }
    let frame = frames.get(&nodes[index]);
    if let Metric::Margin(side) = metric {
        if let LengthValue::Px(value) = style.margin[side] {
            return Ok(Actual::Text(px_string(value)));
        }
        if style.margin[side] == LengthValue::Auto {
            let parent = doc.elements[index].parent.ok_or("margin serialization")?;
            return margins::automatic(laid, frames, nodes[index], nodes[parent], side)
                .map(Actual::Text)
                .ok_or("margin serialization");
        }
        // A grid area is the item's containing block. Its inline size
        // survives in the published fragment's space, even for a zero-width item.
        let fragment = &frame.ok_or("margin serialization")?.fragment;
        let basis = laid.job.arena().space(fragment.key.0).padding_basis();
        let value = resolve_length(style.margin[side], basis, tree.calc_table())
            .ok()
            .flatten()
            .ok_or("margin serialization")?;
        return whole_pixels(value.to_f64(), "margin serialization");
    }
    if hidden[index] {
        if let Metric::Padding(side) = metric {
            let LengthValue::Px(value) = style.padding[side] else {
                return Err("padding serialization");
            };
            return Ok(Actual::Text(px_string(value)));
        }
        return Ok(Actual::Number(0.));
    }
    if let Metric::Client(axis) = metric {
        if index == 0 {
            return Ok(Actual::Number(f64::from(crate::VIEWPORT[axis])));
        }
    }
    if matches!(metric, Metric::Client(_))
        && style.display == Display::Inline
        && !style.leaf_sizing.is_replaced()
    {
        return Ok(Actual::Number(0.));
    }
    let Some(frame) = frame else {
        if style.display == Display::Inline && !style.leaf_sizing.is_replaced() {
            return Err("inline CSSOM geometry");
        }
        return Ok(Actual::Missing);
    };
    let f = &frame.fragment;
    let size = [f.size.width.to_f64(), f.size.height.to_f64()];
    let border = raw_sides(f.border);
    let edge = [border[3], border[0]];
    let client = |axis: usize| (size[axis] - edge[axis] - border[1 + axis]).max(0.);
    let offset = |axis: usize| {
        if doc.elements[index].name == "body" {
            return Some(0.);
        }
        let parent = offset_parent(doc, tree, nodes, index);
        let origin = match parent {
            Some(parent)
                if doc.elements[parent].name == "body"
                    && tree.style(nodes[parent]).position == Position::Static =>
            {
                0.
            }
            Some(parent) => {
                let geometry = frames.get(&nodes[parent])?;
                let edge = if doc.elements[parent].name == "body" {
                    0.
                } else {
                    raw_sides(geometry.fragment.border)[if axis == 0 { 3 } else { 0 }]
                };
                geometry.origin[axis] + edge
            }
            None => 0.,
        };
        // A sticky ancestor moves the offset parent and this box together.
        // Only the box's own shift survives the subtraction.
        let shift = [frame.sticky.x, frame.sticky.y][axis];
        Some(round(frame.origin[axis] - origin + shift.to_f64()))
    };
    let value = match metric {
        Metric::OffsetSize(axis) => round(size[axis]),
        Metric::Offset(axis) | Metric::Total(axis) => {
            let Some(offset) = offset(axis) else {
                return Ok(Actual::Missing);
            };
            offset
                + if matches!(metric, Metric::Total(_)) {
                    round(edge[axis])
                } else {
                    0.
                }
        }
        Metric::Client(axis) => round(client(axis)),
        Metric::Bounds(axis) => size[axis],
        Metric::Padding(side) => {
            return whole_pixels(raw_sides(f.padding)[side], "padding serialization")
        }
        Metric::Scroll(axis) => {
            let area = f.scroll.as_deref().ok_or("scrolling area")?.overflow;
            round([area.width, area.height][axis].to_f64())
        }
        Metric::Display | Metric::Margin(_) => unreachable!(),
    };
    Ok(Actual::Number(value))
}
