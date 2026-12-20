//! Layout-free style and property tree for SSR, development inspection, and
//! style tracing (`exact-kernel`-free, LLP 1230).
//!
//! Stores nodes created from `CreateView` / `SetProp` / `SetStyle` /
//! `SetChildren` / `AttachRoot`, resolves CSS relative lengths (`rem`, `em`,
//! viewport units, text styles, hairlines, length ramps), and answers CSS
//! inheritance (`computed`, `source_of`, `starts`, `says`, `color_scheme_dark`),
//! inline-run queries, and `<select>` choices without linking `exact-kernel`.

use crate::control::{control_kind, is_option_node, option_label, Choice, ControlKind};
use crate::generated::{
    Appearance, BorderStyle, ColorScheme, MetricValue, NodeType, PropId, StyleId, StyleMask,
    StyleProps, TextAlign, WhiteSpace, METRICS, TEXT_STYLES,
};
use crate::props::{PropList, PropValue};
use crate::style::metrics::{self, Column};
use crate::style::relative::{column_index, device_pixel, Unit, MEDIUM};
use crate::style::{ColorValue, Env, LineHeight, RowValue, StyleValue};
mod index;

use index::{NodeIndex, SmallStack, ABSENT, DENSE_LIMIT};
use std::sync::{LazyLock, OnceLock};

/// One operation building a [`StyleTree`].
#[derive(Debug, Clone)]
pub enum StyleOp {
    /// Allocate a view node of `node_type`.
    CreateView {
        /// Wire node id.
        id: u32,
        /// Node type.
        node_type: NodeType,
    },
    /// Set one property on `id`.
    SetProp {
        /// Wire node id.
        id: u32,
        /// Property id.
        prop: PropId,
        /// Property value.
        value: PropValue,
    },
    /// Remove an authored property that the committed presentation cleared.
    ClearProp {
        /// Wire node id.
        id: u32,
        /// Property to remove.
        prop: PropId,
    },
    /// Apply a style patch onto `id`.
    SetStyle {
        /// Wire node id.
        id: u32,
        /// Style patch.
        patch: Box<StyleProps>,
    },
    /// Set ordered children for `id`.
    SetChildren {
        /// Wire node id.
        id: u32,
        /// Ordered child wire ids.
        children: Vec<u32>,
    },
    /// Mark `id` as a document root.
    AttachRoot {
        /// Wire node id.
        id: u32,
    },
}

#[derive(Debug, Clone)]
struct StyleNode {
    id: u32,
    node_type: NodeType,
    is_root: bool,
    parent_idx: u32,
    children: Vec<u32>,
    props: PropList,
    style: StyleProps,
}

/// Layout-free CSS style, inheritance, and property tree.
#[derive(Debug, Clone)]
pub struct StyleTree {
    nodes: Vec<StyleNode>,
    by_id: NodeIndex,
    roots: Vec<u32>,
    document_style: StyleProps,
    ios_starts: OnceLock<Vec<StyleProps>>,
    env: Env,
    display_scale: f32,
    relative_nodes: usize,
}

impl Default for StyleTree {
    fn default() -> Self {
        Self::new()
    }
}

static HEADER_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| {
        let metric = metrics::named(name).expect("schema header metric");
        let MetricValue::Text(name) = metric.neutral else {
            panic!("schema header role");
        };
        ColorValue::Role(crate::style::roles::role(name).expect("schema header role"))
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-header-ground"));
        rows.text_color = role("-exact-header-color");
    });
    style.border_color_bottom = Some(role("-exact-header-edge-color"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::TextColor,
        StyleId::BorderColorBottom,
    ] {
        style.mask.set(id);
    }
    for (id, name) in [
        (StyleId::BorderWidthBottom, "-exact-header-edge-width"),
        (StyleId::BorderStyleBottom, "-exact-header-edge-style"),
        (StyleId::MinHeight, "-exact-header-min-height"),
        (StyleId::PaddingTop, "-exact-header-padding-block"),
        (StyleId::PaddingBottom, "-exact-header-padding-block"),
        (StyleId::PaddingLeft, "-exact-header-padding-inline"),
        (StyleId::PaddingRight, "-exact-header-padding-inline"),
        (StyleId::PositionType, "-exact-header-position"),
        (StyleId::Top, "-exact-header-top"),
    ] {
        let metric = metrics::named(name).expect("schema header metric");
        let value = metrics::as_written(id, metric.neutral).expect("neutral header row");
        style.set_dynamic(id, &value).expect("schema header value");
    }
    style
});

static TAB_BAR_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-background"));
        rows.border_width_top = metrics::length_in(
            crate::generated::metric::CONTROL_LINE,
            Column::Neutral,
            1.0,
            1.0,
        )
        .expect("neutral separator width");
        rows.border_style_top = BorderStyle::Solid;
    });
    style.border_color_top = Some(role("-exact-separator"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::BorderWidthTop,
        StyleId::BorderStyleTop,
        StyleId::BorderColorTop,
    ] {
        style.mask.set(id);
    }
    style
});

static SEGMENTED_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let role = |name| ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let length = |index| {
        let px = metrics::length_in(index, Column::Neutral, 1.0, 1.0).expect("neutral row");
        StyleValue::Number(px as f64)
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-tertiary-fill"));
    });
    style.mask.set(StyleId::BackgroundColor);
    let padding = length(crate::generated::metric::SEGMENTED_PADDING);
    let radius = length(crate::generated::metric::CONTROL_RADIUS);
    for (id, value) in [
        (StyleId::PaddingTop, &padding),
        (StyleId::PaddingRight, &padding),
        (StyleId::PaddingBottom, &padding),
        (StyleId::PaddingLeft, &padding),
        (StyleId::BorderRadiusTopLeft, &radius),
        (StyleId::BorderRadiusTopRight, &radius),
        (StyleId::BorderRadiusBottomRight, &radius),
        (StyleId::BorderRadiusBottomLeft, &radius),
    ] {
        style
            .set_dynamic(id, value)
            .expect("schema segmented value");
    }
    style
});

static TEXT_STYLE_STARTS: LazyLock<Vec<[StyleProps; 4]>> = LazyLock::new(|| {
    TEXT_STYLES
        .iter()
        .map(|style| {
            std::array::from_fn(|column| {
                let mut rows = StyleProps::default().with_rows(|rows| {
                    rows.font_weight = style.weights[column];
                    rows.line_height =
                        style.leadings[column].map_or(LineHeight::Normal, LineHeight::Number);
                });
                rows.mask = START_MASKS.text_style;
                rows
            })
        })
        .collect()
});

static WEB_CONTROL_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = StyleProps::default();
    for row in [
        StyleId::TextAlign,
        StyleId::TextIndent,
        StyleId::TextShadow,
        StyleId::TextTransform,
    ] {
        start.mask.set(row);
    }
    start
});

static WEB_BUTTON_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = WEB_CONTROL_START.clone();
    start.text_align = TextAlign::Center;
    start.white_space = WhiteSpace::Normal;
    start.mask.set(StyleId::WhiteSpace);
    start
});

static WEB_PROJECTED_BUTTON_START: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut start = WEB_BUTTON_START.clone();
    start.mask = start.mask.minus(StyleMask::of(StyleId::TextTransform));
    start
});

static NEUTRAL_CONTROL_STARTS: LazyLock<[StyleProps; 3]> = LazyLock::new(|| {
    use crate::generated::metric;
    let number = |index: usize| match METRICS[index].neutral {
        MetricValue::Number(n) => n as f32,
        _ => unreachable!("the neutral look has this row"),
    };
    let mut field = WEB_CONTROL_START.clone();
    field.line_height = LineHeight::Number(number(metric::CONTROL_LINE_HEIGHT));
    field.mask.set(StyleId::LineHeight);
    field.text_color =
        ColorValue::Role(crate::style::roles::role("FieldText").expect("schema role"));
    field.mask.set(StyleId::TextColor);
    let titled = |start: &StyleProps| {
        let mut start = start.clone();
        start.line_height = LineHeight::Normal;
        start.mask.set(StyleId::LineHeight);
        start.mask.set(StyleId::FontVariantLigatures);
        start.mask.set(StyleId::FontVariantNumeric);
        start.font_weight = number(metric::CONTROL_WEIGHT) as u16;
        start.mask.set(StyleId::FontWeight);
        start
    };
    [
        field,
        titled(&WEB_BUTTON_START),
        titled(&WEB_PROJECTED_BUTTON_START),
    ]
});

struct StartMasks {
    header: StyleMask,
    tab_bar: StyleMask,
    segmented: StyleMask,
    text_style: StyleMask,
    control: StyleMask,
    all: StyleMask,
}

static START_MASKS: LazyLock<StartMasks> = LazyLock::new(|| {
    let header = HEADER_START.mask;
    let tab_bar = TAB_BAR_START.mask;
    let segmented = SEGMENTED_START.mask;
    let text_style = StyleMask::of(StyleId::FontWeight).union(StyleMask::of(StyleId::LineHeight));
    let control = WEB_CONTROL_START
        .mask
        .union(WEB_BUTTON_START.mask)
        .union(WEB_PROJECTED_BUTTON_START.mask)
        .union(NEUTRAL_CONTROL_STARTS[0].mask)
        .union(NEUTRAL_CONTROL_STARTS[1].mask)
        .union(NEUTRAL_CONTROL_STARTS[2].mask);
    let all = header
        .union(tab_bar)
        .union(segmented)
        .union(text_style)
        .union(control);
    StartMasks {
        header,
        tab_bar,
        segmented,
        text_style,
        control,
        all,
    }
});

// The declaration is held aside during resolution. A refused value (for
// example an overflow) leaves the previous pixels in place.
fn resolve_pixels(style: &mut StyleProps, id: StyleId, px: f32) {
    if id == StyleId::LineHeight {
        // A number on this row is a multiplier. Use the length codec.
        style.set_resolved(id, px);
    } else {
        let _ = style.set_dynamic(id, &StyleValue::Number(f64::from(px)));
    }
}

impl StyleTree {
    /// Create an empty style tree at CSS's default 16 px root font size and 1× display scale.
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            by_id: NodeIndex::default(),
            roots: Vec::new(),
            document_style: StyleProps::default(),
            ios_starts: OnceLock::new(),
            env: Env::default(),
            display_scale: 1.0,
            relative_nodes: 0,
        }
    }

    /// Apply a batch of [`StyleOp`]s and resolve all relative lengths in parent-before-child order.
    pub fn apply(&mut self, ops: &[StyleOp]) -> Result<(), String> {
        if ops.len() >= 8 {
            let mut new_views = 0usize;
            let mut max_dense_id = 0usize;
            for op in ops {
                if let StyleOp::CreateView { id, .. } = op {
                    if self.by_id.get(*id).is_none() {
                        new_views += 1;
                        let slot = *id as usize;
                        if slot < DENSE_LIMIT && slot > max_dense_id {
                            max_dense_id = slot;
                        }
                    }
                }
            }
            if new_views > 0 {
                self.nodes.reserve(new_views);
                self.by_id
                    .reserve_dense(max_dense_id, self.nodes.len() + new_views);
            }
        }
        let mut needs_resolve = false;
        for op in ops {
            match op {
                StyleOp::CreateView { id, node_type } => {
                    if let Some(idx) = self.by_id.get(*id) {
                        let node = &mut self.nodes[idx];
                        if !node.style.relative.is_empty() {
                            self.relative_nodes -= 1;
                        }
                        if self.relative_nodes > 0 {
                            needs_resolve = true;
                        }
                        node.node_type = *node_type;
                        node.parent_idx = ABSENT;
                        node.children.clear();
                        node.children.shrink_to_fit();
                        node.props.clear();
                        node.style = StyleProps::default();
                    } else {
                        let idx = self.nodes.len();
                        self.nodes.push(StyleNode {
                            id: *id,
                            node_type: *node_type,
                            is_root: false,
                            parent_idx: ABSENT,
                            children: Vec::new(),
                            props: PropList::new(),
                            style: StyleProps::default(),
                        });
                        let total = self.nodes.len();
                        self.by_id.insert(*id, idx, total);
                    }
                }
                StyleOp::SetProp { id, prop, .. } | StyleOp::ClearProp { id, prop } => {
                    let idx = self
                        .by_id
                        .get(*id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    if let StyleOp::SetProp { value, .. } = op {
                        self.nodes[idx].props.set(*prop, value.clone());
                    } else {
                        self.nodes[idx].props.remove(*prop);
                    }
                }
                StyleOp::SetStyle { id, patch } => {
                    let idx = self
                        .by_id
                        .get(*id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    let was_rel = !self.nodes[idx].style.relative.is_empty();
                    self.nodes[idx].style.apply_patch(patch);
                    let is_rel = !self.nodes[idx].style.relative.is_empty();
                    match (was_rel, is_rel) {
                        (false, true) => self.relative_nodes += 1,
                        (true, false) => self.relative_nodes -= 1,
                        _ => {}
                    }
                    // A font change can affect em lengths throughout the subtree.
                    // Other unchanged relative rows already hold their pixels.
                    needs_resolve |= !patch.relative.is_empty()
                        || patch.mask.has(StyleId::FontSize)
                        || patch.written.has(StyleId::FontSize);
                }
                StyleOp::SetChildren { id, children } => {
                    let idx = self
                        .by_id
                        .get(*id)
                        .ok_or_else(|| format!("unknown style node {id}"))?;
                    let parent = idx as u32;
                    let mut buf = std::mem::take(&mut self.nodes[idx].children);
                    for &child in &buf {
                        if let Some(cidx) = self.by_id.get(child) {
                            if self.nodes[cidx].parent_idx == parent {
                                self.nodes[cidx].parent_idx = ABSENT;
                            }
                        }
                    }
                    for &child in children {
                        if let Some(cidx) = self.by_id.get(child) {
                            self.nodes[cidx].parent_idx = parent;
                        }
                    }
                    buf.clear();
                    buf.extend_from_slice(children);
                    if buf.is_empty() {
                        buf.shrink_to_fit();
                    } else {
                        let len = buf.len();
                        if buf.capacity() > len.saturating_mul(2).max(8) {
                            buf.shrink_to(len);
                        }
                    }
                    self.nodes[idx].children = buf;
                    if self.relative_nodes > 0 {
                        needs_resolve = true;
                    }
                }
                StyleOp::AttachRoot { id } => {
                    let idx = self
                        .by_id
                        .get(*id)
                        .ok_or_else(|| format!("unknown root style node {id}"))?;
                    if !self.nodes[idx].is_root {
                        self.nodes[idx].is_root = true;
                        self.roots.push(*id);
                        if self.relative_nodes > 0 {
                            needs_resolve = true;
                        }
                    }
                }
            }
        }
        if needs_resolve {
            self.resolve_relative();
        }
        Ok(())
    }

    /// Set the root font size (`rem` basis, default 16 px) and re-resolve relative rows.
    pub fn set_root_font_size(&mut self, px: f32) -> Result<(), String> {
        if !px.is_finite() || px <= 0.0 {
            return Err("invalid root font size".into());
        }
        if px == self.document_style.font_size && px == self.env.root_font_size {
            return Ok(());
        }
        self.document_style.font_size = px;
        self.ios_starts.take();
        if px == MEDIUM {
            self.document_style.mask = self
                .document_style
                .mask
                .minus(StyleMask::of(StyleId::FontSize));
        } else {
            self.document_style.mask.set(StyleId::FontSize);
        }
        self.env.root_font_size = px;
        self.resolve_relative();
        Ok(())
    }

    /// Set the display scale (hairline pixel density, default 1.0) and re-resolve relative rows.
    pub fn set_display_scale(&mut self, scale: f32) -> Result<(), String> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err("invalid display scale".into());
        }
        if scale == self.display_scale {
            return Ok(());
        }
        self.display_scale = scale;
        self.resolve_relative();
        Ok(())
    }

    /// Update viewport segment grid dimensions and rectangles.
    pub fn set_segments(
        &mut self,
        cols: u8,
        rows: u8,
        segments: Vec<crate::Rect>,
    ) -> Result<bool, String> {
        let changed =
            self.env.cols != cols || self.env.rows != rows || self.env.segments != segments;
        self.env.cols = cols;
        self.env.rows = rows;
        self.env.segments = segments;
        if changed {
            self.resolve_relative();
        }
        Ok(changed)
    }

    #[inline]
    fn node_at(&self, idx: usize) -> StyleNodeRef<'_> {
        let node = &self.nodes[idx];
        StyleNodeRef {
            tree: self,
            idx,
            id: node.id,
            node_type: node.node_type,
            parent: self.parent_idx(idx).map(|p| self.nodes[p].id),
            is_root: node.is_root,
            props: &node.props,
            style: &node.style,
        }
    }

    /// Preorder walk of all mounted node handles.
    pub fn preorder_nodes(&self) -> Vec<StyleNodeRef<'_>> {
        let mut out = Vec::with_capacity(self.nodes.len());
        out.extend(self.preorder_indices().map(|idx| self.node_at(idx)));
        out
    }

    /// Root view ids in document order.
    pub fn roots(&self) -> Vec<u32> {
        self.roots.clone()
    }

    /// Borrow a node by wire id.
    pub fn node(&self, id: u32) -> Option<StyleNodeRef<'_>> {
        let idx = self.by_id.get(id)?;
        Some(self.node_at(idx))
    }

    /// Alias for [`Self::node`] matching the `node_by_key` inspection signature.
    pub fn node_by_key(&self, id: u32) -> Option<StyleNodeRef<'_>> {
        self.node(id)
    }

    /// Current environment used for resolving relative units and insets.
    pub fn env(&self) -> Env {
        self.env.clone()
    }

    /// Environment populated with root local insets for resolving box lengths.
    pub fn env_with_root_insets(&self) -> Env {
        let base = self.env.clone();
        if base.local.is_some() {
            return base;
        }
        let insets = crate::Edge::ALL.map(|edge| base.root_inset(edge));
        Env {
            local: Some(insets),
            ..base
        }
    }

    /// Update the environment used for resolving relative units and insets.
    pub fn set_env(&mut self, env: Env) {
        if self.env == env {
            return;
        }
        self.env = env;
        self.resolve_relative();
    }

    fn preorder_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let mut stack = SmallStack::<usize, 64>::new(0);
        for &id in self.roots.iter().rev() {
            if let Some(idx) = self.by_id.get(id) {
                stack.push(idx);
            }
        }
        std::iter::from_fn(move || {
            let idx = stack.pop()?;
            for &child in self.nodes[idx].children.iter().rev() {
                if let Some(cidx) = self.by_id.get(child) {
                    stack.push(cidx);
                }
            }
            Some(idx)
        })
    }

    /// Find all node ids with `id == elem_id` in preorder.
    pub fn find_by_id(&self, elem_id: &str) -> Vec<u32> {
        self.preorder_indices()
            .filter_map(|idx| {
                let n = &self.nodes[idx];
                (n.props.str(PropId::Id) == Some(elem_id)).then_some(n.id)
            })
            .collect()
    }

    /// Find all node ids with `testId == test_id` in preorder.
    pub fn find_by_test_id(&self, test_id: &str) -> Vec<u32> {
        self.preorder_indices()
            .filter_map(|idx| {
                let n = &self.nodes[idx];
                (n.props.str(PropId::TestId) == Some(test_id)).then_some(n.id)
            })
            .collect()
    }

    /// First node id with `testId == test_id` in preorder.
    pub fn find_first_by_test_id(&self, test_id: &str) -> Option<u32> {
        self.preorder_indices().find_map(|idx| {
            let n = &self.nodes[idx];
            (n.props.str(PropId::TestId) == Some(test_id)).then_some(n.id)
        })
    }

    fn select(&self, view: u32) -> Option<&StyleNode> {
        let node = &self.nodes[self.by_id.get(view)?];
        (node.node_type == NodeType::Control
            && control_kind(node.node_type, &node.props) == Some(ControlKind::Select))
        .then_some(node)
    }

    fn options<'a>(&'a self, select: &'a StyleNode) -> impl Iterator<Item = &'a StyleNode> {
        select
            .children
            .iter()
            .filter_map(|&id| self.by_id.get(id))
            .map(|idx| &self.nodes[idx])
            .filter(|n| is_option_node(n.node_type, &n.props))
    }

    fn option_choice(node: &StyleNode) -> Choice {
        let label = option_label(node.props.str(PropId::Text).unwrap_or(""));
        Choice {
            view: node.id,
            value: node
                .props
                .str(PropId::Value)
                .map(str::to_owned)
                .unwrap_or_else(|| label.clone()),
            label,
            disabled: node.props.bool(PropId::Disabled).unwrap_or(false),
        }
    }

    /// All `<option>` choices of a `<select>` node in tree order.
    pub fn select_choices(&self, view: u32) -> Vec<Choice> {
        let Some(select) = self.select(view) else {
            return Vec::new();
        };
        self.options(select).map(Self::option_choice).collect()
    }

    /// Choose the first enabled option by default. An unmatched explicit value stays blank.
    pub fn select_chosen(&self, view: u32) -> Option<Choice> {
        let select = self.select(view)?;
        let mut options = self.options(select);
        let chosen = if let Some(target) = select.props.str(PropId::Value) {
            options.find(|n| {
                if let Some(value) = n.props.str(PropId::Value) {
                    return value == target;
                }
                let text = n.props.str(PropId::Text).unwrap_or("");
                if target.is_empty() {
                    text.trim_ascii().is_empty()
                } else {
                    text.split_ascii_whitespace().eq(target.split(' '))
                }
            })?
        } else {
            let first = options.next()?;
            std::iter::once(first)
                .chain(options)
                .find(|n| !n.props.bool(PropId::Disabled).unwrap_or(false))
                .unwrap_or(first)
        };
        Some(Self::option_choice(chosen))
    }

    fn parent_font(&self, idx: usize) -> f32 {
        self.parent_idx(idx)
            .map_or(self.document_style.font_size, |parent| {
                self.computed_source(parent, StyleId::FontSize).font_size
            })
    }

    fn resolve_relative(&mut self) {
        if self.relative_nodes == 0 {
            return;
        }
        let device = device_pixel(self.display_scale);
        let root_font = self.document_style.font_size;
        let mut stack = SmallStack::<(usize, f32), 64>::new((0, 0.0));
        for &id in self.roots.iter().rev() {
            if let Some(idx) = self.by_id.get(id) {
                stack.push((idx, self.parent_font(idx)));
            }
        }
        while let Some((idx, parent_font)) = stack.pop() {
            let font = {
                let style = &mut self.nodes[idx].style;
                if !style.relative.is_empty() {
                    let relative = std::mem::take(&mut style.relative);
                    if let Some((unit, n)) = relative.get(StyleId::FontSize) {
                        let px = unit.px(n, root_font, parent_font, device, &self.env);
                        resolve_pixels(style, StyleId::FontSize, px);
                    }
                    let font = if style.mask.has(StyleId::FontSize) {
                        style.font_size
                    } else {
                        parent_font
                    };
                    for (id, unit, n) in relative.iter() {
                        if id != StyleId::FontSize {
                            resolve_pixels(
                                style,
                                id,
                                unit.px(n, root_font, font, device, &self.env),
                            );
                        }
                    }
                    style.relative = relative;
                    font
                } else if style.mask.has(StyleId::FontSize) {
                    style.font_size
                } else {
                    parent_font
                }
            };
            let parent = idx as u32;
            for &child in self.nodes[idx].children.iter().rev() {
                if let Some(cidx) = self.by_id.get(child) {
                    // SetChildren can move a child before its old list is replaced.
                    let inherited = if self.nodes[cidx].parent_idx == parent {
                        font
                    } else {
                        self.parent_font(cidx)
                    };
                    stack.push((cidx, inherited));
                }
            }
        }
    }

    #[inline]
    fn parent_idx(&self, idx: usize) -> Option<usize> {
        let p = self.nodes[idx].parent_idx;
        (p != ABSENT).then_some(p as usize)
    }

    fn is_neutral_header(&self, idx: usize) -> bool {
        metrics::column() == Column::Neutral
            && self.nodes[idx].props.str(PropId::SemanticTag) == Some("header")
            && self
                .parent_idx(idx)
                .is_some_and(|p| self.nodes[p].props.get(PropId::NavigationKey).is_some())
    }

    fn is_neutral_tab_bar(&self, idx: usize) -> bool {
        metrics::column() == Column::Neutral
            && self.nodes[idx].props.str(PropId::AccessibilityRole) == Some("tablist")
            && self.nodes[idx].children.iter().any(|&child| {
                self.by_id.get(child).is_some_and(|cidx| {
                    let props = &self.nodes[cidx].props;
                    props.str(PropId::AccessibilityRole) == Some("tab")
                        && props.get(PropId::AccessibilityControls).is_some()
                })
            })
    }

    fn is_neutral_segmented(&self, idx: usize) -> bool {
        if metrics::column() != Column::Neutral {
            return false;
        }
        let n = &self.nodes[idx];
        n.props.str(PropId::AccessibilityRole) == Some("radiogroup")
            && !n.children.is_empty()
            && n.children.iter().all(|&child| {
                self.by_id.get(child).is_some_and(|cidx| {
                    let cn = &self.nodes[cidx];
                    cn.node_type == NodeType::Control
                        && control_kind(cn.node_type, &cn.props) == Some(ControlKind::Radio)
                })
            })
    }

    fn named_text_style(&self, idx: usize) -> Option<(u8, bool)> {
        let own = &self.nodes[idx].style;
        if !own.mask.has(StyleId::FontSize) {
            return None;
        }
        match own.relative.get(StyleId::FontSize) {
            Some((Unit::TextStyle(id), _)) => Some((
                id,
                self.nodes[idx].props.bool(PropId::FontShorthand) == Some(true),
            )),
            _ => None,
        }
    }

    fn text_style_start(&self, idx: usize, shorthand: bool) -> Option<&StyleProps> {
        let (id, own) = self.named_text_style(idx)?;
        if own != shorthand {
            return None;
        }
        self.text_style_rows(id, metrics::column())
    }

    fn text_style_rows(&self, id: u8, column: Column) -> Option<&StyleProps> {
        let k = column_index(column);
        if column != Column::Ios {
            return Some(&TEXT_STYLE_STARTS.get(usize::from(id))?[k]);
        }
        let starts = self.ios_starts.get_or_init(|| {
            TEXT_STYLE_STARTS
                .iter()
                .enumerate()
                .map(|(index, styles)| {
                    let mut style = styles[k].clone();
                    style.line_height = crate::style::relative::text_style_leading(
                        index as u8,
                        column,
                        self.document_style.font_size,
                    );
                    style
                })
                .collect()
        });
        starts.get(usize::from(id))
    }

    fn bare_text_style(&self, idx: usize, id: StyleId) -> Option<(usize, &StyleProps)> {
        if self.relative_nodes == 0 {
            return None;
        }
        let mut cur = Some(idx);
        while let Some(s) = cur {
            if let Some(rows) = self.text_style_start(s, false) {
                if rows.mask.has(id) && !self.nodes[s].style.written.has(id) {
                    return Some((s, rows));
                }
            }
            cur = self.parent_idx(s);
        }
        None
    }

    fn control_text_start(&self, idx: usize) -> Option<&'static StyleProps> {
        let n = &self.nodes[idx];
        let kind = match n.node_type {
            NodeType::TextInput if n.style.appearance != Appearance::None => 0,
            NodeType::Control
                if control_kind(n.node_type, &n.props) == Some(ControlKind::Button) =>
            {
                if matches!(
                    n.props.str(PropId::AccessibilityRole),
                    Some("tab" | "menuitem" | "menuitemcheckbox" | "menuitemradio")
                ) {
                    2
                } else {
                    1
                }
            }
            _ => return None,
        };
        Some(if metrics::column() == Column::Neutral {
            &NEUTRAL_CONTROL_STARTS[kind]
        } else {
            [
                &*WEB_CONTROL_START,
                &*WEB_BUTTON_START,
                &*WEB_PROJECTED_BUTTON_START,
            ][kind]
        })
    }

    fn style_start_for(&self, idx: usize, id: StyleId) -> Option<&StyleProps> {
        let masks = &*START_MASKS;
        if !masks.all.has(id) {
            return None;
        }
        if metrics::column() == Column::Neutral {
            if masks.header.has(id) && self.is_neutral_header(idx) {
                return Some(&*HEADER_START);
            }
            if masks.tab_bar.has(id) && self.is_neutral_tab_bar(idx) {
                return Some(&*TAB_BAR_START);
            }
            if masks.segmented.has(id) && self.is_neutral_segmented(idx) {
                return Some(&*SEGMENTED_START);
            }
        }
        if masks.text_style.has(id) && self.relative_nodes > 0 {
            if let Some(start) = self.text_style_start(idx, true) {
                return Some(start);
            }
        }
        if masks.control.has(id) {
            let ty = self.nodes[idx].node_type;
            if matches!(ty, NodeType::TextInput | NodeType::Control) {
                return self.control_text_start(idx).filter(|s| s.mask.has(id));
            }
        }
        None
    }

    fn inherited_source(&self, idx: usize, id: StyleId) -> Option<usize> {
        let check_start = START_MASKS.all.has(id);
        let inherited = id.inherited();
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.mask.has(id) {
                return Some(s);
            }
            if check_start && !own.written.has(id) && self.style_start_for(s, id).is_some() {
                return None;
            }
            if !inherited {
                return None;
            }
            cur = self.parent_idx(s);
        }
        None
    }

    fn computed_source(&self, idx: usize, id: StyleId) -> &StyleProps {
        let check_start = START_MASKS.all.has(id);
        let inherited = id.inherited();
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.mask.has(id) {
                return own;
            }
            if check_start && !own.written.has(id) {
                if let Some(start) = self.style_start_for(s, id) {
                    return start;
                }
            }
            if !inherited {
                return own;
            }
            cur = self.parent_idx(s);
        }
        if START_MASKS.text_style.has(id) {
            if let Some((_, style)) = self.bare_text_style(idx, id) {
                return style;
            }
        }
        if self.document_style.mask.has(id) {
            return &self.document_style;
        }
        &self.nodes[idx].style
    }

    fn says(&self, idx: usize, id: StyleId) -> bool {
        let check_start = START_MASKS.all.has(id);
        let inherited = id.inherited();
        let mut cur = Some(idx);
        while let Some(s) = cur {
            let own = &self.nodes[s].style;
            if own.written.has(id) {
                return true;
            }
            if own.mask.has(id)
                || !inherited
                || (check_start && self.style_start_for(s, id).is_some())
            {
                return false;
            }
            cur = self.parent_idx(s);
        }
        false
    }
}

/// Borrowed read-only handle to a node inside a [`StyleTree`].
#[derive(Debug, Clone, Copy)]
pub struct StyleNodeRef<'a> {
    tree: &'a StyleTree,
    idx: usize,
    /// Wire node id.
    pub id: u32,
    /// Node type.
    pub node_type: NodeType,
    /// Parent wire node id, if attached under a parent.
    pub parent: Option<u32>,
    /// Whether this node is attached as a document root.
    pub is_root: bool,
    /// Authored properties.
    pub props: &'a PropList,
    /// Authored and resolved own style rows.
    pub style: &'a StyleProps,
}

impl<'a> StyleNodeRef<'a> {
    /// Ordered child wire ids.
    pub fn children(&self) -> Vec<u32> {
        self.tree.nodes[self.idx].children.clone()
    }

    /// Borrowed child node handles in document order.
    pub fn child_nodes(
        &self,
    ) -> impl ExactSizeIterator<Item = StyleNodeRef<'a>> + DoubleEndedIterator + 'a {
        let tree = self.tree;
        self.tree.nodes[self.idx]
            .children
            .iter()
            .map(move |&cid| tree.node(cid).expect("child node exists"))
    }

    /// The node id supplying computed style row `id`, or `None` for initial/platform defaults.
    pub fn source_of(&self, id: StyleId) -> Option<u32> {
        self.tree
            .inherited_source(self.idx, id)
            .map(|s| self.tree.nodes[s].id)
    }

    /// Whether a platform start stops inherited row `id` at this node.
    pub fn starts(&self, id: StyleId) -> bool {
        !self.style.written.has(id) && self.tree.style_start_for(self.idx, id).is_some()
    }

    /// Whether an author declaration chooses row `id` at or above this node.
    pub fn says(&self, id: StyleId) -> bool {
        self.tree.says(self.idx, id)
    }

    /// Computed value of style row `id` under CSS inheritance and platform starts.
    pub fn computed(&self, id: StyleId) -> RowValue<'a> {
        self.tree.computed_source(self.idx, id).get(id)
    }

    /// Read computed row `id` directly from its supplying [`StyleProps`].
    pub fn computed_row<T>(&self, id: StyleId, read: impl FnOnce(&StyleProps) -> T) -> T {
        read(self.tree.computed_source(self.idx, id))
    }

    /// Computed `color-scheme`: `None` for `normal`, `Some(false)` for `light`, `Some(true)` for `dark`.
    pub fn color_scheme_dark(&self) -> Option<bool> {
        match self.computed_row(StyleId::ColorScheme, |s| s.color_scheme) {
            ColorScheme::Normal => None,
            ColorScheme::Light => Some(false),
            ColorScheme::Dark => Some(true),
        }
    }

    /// Compute a full `StyleProps` for the rows requested in `rows` under CSS inheritance.
    pub fn computed_style(&self, rows: StyleMask) -> StyleProps {
        let mut out = self.style.clone();
        let mut remaining = rows.intersect(StyleMask::INHERITED).minus(out.mask);
        if remaining.is_empty() {
            return out;
        }
        let start_all = START_MASKS.all;
        let mut cur = Some(self.idx);
        while let Some(s) = cur {
            if remaining.is_empty() {
                break;
            }
            let own = &self.tree.nodes[s].style;
            let from_own = remaining.intersect(own.mask);
            if !from_own.is_empty() {
                out.copy_rows(own, from_own);
                remaining = remaining.minus(from_own);
            }
            if !remaining.is_empty() {
                let candidates = remaining.minus(own.written).intersect(start_all);
                if !candidates.is_empty() {
                    for id in candidates.iter() {
                        if let Some(start) = self.tree.style_start_for(s, id) {
                            let bit = StyleMask::of(id);
                            if start.mask.has(id) {
                                out.copy_rows(start, bit);
                            }
                            remaining = remaining.minus(bit);
                        }
                    }
                }
            }
            cur = self.tree.parent_idx(s);
        }
        if !remaining.is_empty() {
            let text_candidates = remaining.intersect(START_MASKS.text_style);
            if !text_candidates.is_empty() {
                for id in text_candidates.iter() {
                    if let Some((_, style)) = self.tree.bare_text_style(self.idx, id) {
                        let bit = StyleMask::of(id);
                        if style.mask.has(id) {
                            out.copy_rows(style, bit);
                        }
                        remaining = remaining.minus(bit);
                    }
                }
            }
            let from_doc = remaining.intersect(self.tree.document_style.mask);
            if !from_doc.is_empty() {
                out.copy_rows(&self.tree.document_style, from_doc);
            }
        }
        out
    }

    /// Computed `color` (`StyleId::TextColor`).
    pub fn text_color(&self) -> ColorValue {
        match self.computed(StyleId::TextColor) {
            RowValue::ColorValue(c) => c,
            _ => unreachable!("text_color is a colour row"),
        }
    }

    /// Whether this `Text` node is an inline run owned by a `Text` parent.
    pub fn is_inline_run(&self) -> bool {
        self.node_type == NodeType::Text
            && self
                .tree
                .parent_idx(self.idx)
                .is_some_and(|p| self.tree.nodes[p].node_type == NodeType::Text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uikit_text_style_rows_belong_to_the_tree_and_track_root_size() {
        let id = crate::style::relative::text_style("-exact-body").unwrap();
        let leading =
            |tree: &StyleTree, column| tree.text_style_rows(id, column).unwrap().line_height;
        let mut a = StyleTree::new();
        let mut b = StyleTree::new();
        a.set_root_font_size(17.).unwrap();
        b.set_root_font_size(23.).unwrap();
        assert_eq!(leading(&a, Column::Ios), LineHeight::Number(22. / 17.));
        assert_eq!(leading(&b, Column::Ios), LineHeight::Number(29. / 23.));
        a.set_root_font_size(28.).unwrap();
        assert_eq!(leading(&a, Column::Ios), LineHeight::Number(34. / 28.));
        assert_eq!(leading(&b, Column::Ios), LineHeight::Number(29. / 23.));
        assert_eq!(leading(&a, Column::Web), LineHeight::Normal);
        assert_eq!(leading(&a, Column::Mac), leading(&b, Column::Mac));
    }

    #[test]
    fn calculated_font_sizes_follow_the_viewport_root_and_parent() {
        let mut parent = StyleProps::default();
        parent
            .set_dynamic(
                StyleId::FontSize,
                &StyleValue::Text("min(1rem, clamp(12px, 3vw, 22px))".into()),
            )
            .unwrap();
        let mut child = StyleProps::default();
        child
            .set_dynamic(
                StyleId::FontSize,
                &StyleValue::Text("calc(50% - 7px)".into()),
            )
            .unwrap();
        let mut tree = StyleTree::new();
        tree.apply(&[
            StyleOp::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            StyleOp::CreateView {
                id: 2,
                node_type: NodeType::Text,
            },
            StyleOp::SetStyle {
                id: 1,
                patch: Box::new(parent),
            },
            StyleOp::SetStyle {
                id: 2,
                patch: Box::new(child),
            },
            StyleOp::SetChildren {
                id: 1,
                children: vec![2],
            },
            StyleOp::AttachRoot { id: 1 },
        ])
        .unwrap();
        for (root, width, parent, child) in [
            (16., 320., 12., 0.),
            (16., 500., 15., 0.5),
            (16., 1000., 16., 1.),
            (32., 1000., 22., 4.),
        ] {
            tree.set_root_font_size(root).unwrap();
            tree.set_env(Env {
                viewport_width: width,
                ..Default::default()
            });
            assert_eq!(tree.node(1).unwrap().style.font_size, parent);
            assert_eq!(tree.node(2).unwrap().style.font_size, child);
        }
    }

    #[test]
    fn style_tree_resolves_inheritance_rem_em_and_select_choices() {
        let mut root_style = StyleProps::default();
        root_style
            .set_dynamic(StyleId::FontSize, &StyleValue::Text("1.5rem".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::TextColor, &StyleValue::Text("#112233".into()))
            .unwrap();
        let mut child_style = StyleProps::default();
        child_style
            .set_dynamic(StyleId::PaddingTop, &StyleValue::Text("2em".into()))
            .unwrap();

        let mut tree = StyleTree::new();
        tree.apply(&[
            StyleOp::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            StyleOp::SetStyle {
                id: 1,
                patch: Box::new(root_style),
            },
            StyleOp::CreateView {
                id: 2,
                node_type: NodeType::Text,
            },
            StyleOp::SetStyle {
                id: 2,
                patch: Box::new(child_style),
            },
            StyleOp::SetProp {
                id: 2,
                prop: PropId::TestId,
                value: "child".into(),
            },
            StyleOp::CreateView {
                id: 3,
                node_type: NodeType::Text,
            },
            StyleOp::SetChildren {
                id: 2,
                children: vec![3],
            },
            StyleOp::SetChildren {
                id: 1,
                children: vec![2],
            },
            StyleOp::AttachRoot { id: 1 },
        ])
        .unwrap();

        let root = tree.node(1).unwrap();
        assert_eq!(root.style.font_size, 24.0);
        let child = tree.node(2).unwrap();
        assert_eq!(child.source_of(StyleId::TextColor), Some(1));
        assert_eq!(child.style.padding_top, crate::Dimension::Points(48.0));
        assert!(!child.is_inline_run());
        assert!(tree.node(3).unwrap().is_inline_run());
        assert_eq!(tree.find_first_by_test_id("child"), Some(2));
    }
}
