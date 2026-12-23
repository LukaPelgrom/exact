//! A compiled plan's `svg` subtrees to [`Record`]s, at build.
//!
//! Path data, points, lengths, colours and transforms are parsed here with
//! the kernel's own readers (one implementation, P11). Only bound paths
//! select the path reader for a static device product.

use std::borrow::Cow;
use std::collections::HashMap;

use exact_plan::{ArmsId, BindingKind, NodesId, NodesRow, Opcode, Plan, RegionKind, RegionsRow};
use exact_svg_parse::{
    self as svg, parse_color_value, transform::parse_length, NodeType, ParsedColor, PropId, Seg as KSeg, StyleId,
    SvgPaint as KPaint, TransformList,
};

use crate::{record::*, Catalogue};

/// One `svg` lowered, with what the trial's checks need beside the record.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Lowered {
    /// The plan node of the `svg`.
    pub site: u32,
    pub test_id: Option<String>,
    /// The layout box the corpus gives it, when constant.
    pub size: Option<(f32, f32)>,
    /// The `testId` of each record node, for the checks only.
    pub node_ids: Vec<Option<String>>,
    pub record: Record,
}

/// What the build refuses, by name, with its fix.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Refusal {
    pub site: u32,
    /// Source operand in the compiled plan, never part of a drawing or fixture.
    #[serde(skip)]
    pub binding: Option<exact_plan::BindingsId>,
    pub what: String,
    pub fix: String,
}

/// A binding's value when its code is one constant.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value<'a> {
    Str(&'a str),
    Num(f64),
    Bool(bool),
    Bound,
}

fn value<'a>(plan: &'a Plan, code: exact_plan::Code) -> Value<'a> {
    let code = plan.read_code_at(code).0;
    let ret = Opcode::Return as u8;
    match &*code {
        [op, rest @ .., r] if *r == ret && *op == Opcode::Number as u8 && rest.len() == 8 => {
            Value::Num(f64::from_le_bytes(rest.try_into().unwrap()))
        }
        [op, b, r] if *r == ret && *op == Opcode::Bool as u8 => Value::Bool(*b != 0),
        [op, a, b, c, d, r] if *r == ret && *op == Opcode::Str as u8 => {
            Value::Str(plan.str(exact_plan::StrId(u32::from_le_bytes([*a, *b, *c, *d]))))
        }
        _ => Value::Bound,
    }
}

/// Name the unresolved read without evaluating the condition beside the compiler.
fn operand(plan: &Plan, code: exact_plan::Code) -> String {
    use exact_plan::{bytecode::instructions_of, Operand};
    for instruction in instructions_of(plan.read_code_at(code).0) {
        let exact_plan::bytecode::Instruction { op, args, .. } = instruction.unwrap();
        if matches!(op, Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound | Opcode::LoadParam) {
            return format!("not a constant: {op:?}");
        }
        for (field, arg) in op.operands().iter().zip(args) {
            let id = arg as u32;
            let name = match field {
                Operand::Idx("slots") => plan.slot(exact_plan::SlotsId(id)).name,
                Operand::Idx("derives") => plan.derive(exact_plan::DerivesId(id)).name,
                Operand::Idx("resources") => plan.resource(exact_plan::ResourcesId(id)).name,
                _ => continue,
            };
            return format!("not a constant: {op:?} `{}`", plan.str(name));
        }
    }
    "selection kept as a region (constancy unknown)".into()
}

const CONSTANT_CHILDREN: &str = "Choose SVG children with literal component arguments and constants.";
pub const SERIES_HINT: &str = r##"Overlay one absolutely positioned SVG per series, keyed by a stable series ID.
    column width=20 height=20 position="relative":
      for s in series key=s.id:
        svg position="absolute" inset=0 width=20 height=20 viewBox="0 0 20 20":
          path d=s.d stroke="#127654" fill="none""##;

fn independent_path(plan: &Plan, root: NodesRow, body: &[NodesRow]) -> bool {
    use StyleId::{Height, OverflowX, OverflowY, Width};
    let [path] = body else { return false };
    path.node_type == NodeType::SvgPath as u8
        && root.bindings.iter().chain(path.bindings.iter()).all(|id| {
            let b = plan.binding(id);
            b.kind != BindingKind::Style
                || StyleId::from_bit(b.id.into())
                    .is_some_and(|s| is_paint(s) || matches!(s, Width | Height | OverflowX | OverflowY))
        })
}

/// Every binding of a node, sorted by id (last declaration wins).
#[derive(Default)]
struct Bindings<'a> {
    props: Vec<(u16, Value<'a>)>,
    styles: Vec<(u16, Value<'a>)>,
}

impl<'a> Bindings<'a> {
    fn fill(&mut self, plan: &'a Plan, site: u32) {
        self.props.clear();
        self.styles.clear();
        for row in plan.node(NodesId(site)).bindings.iter() {
            let row = plan.binding(row);
            let dst = if row.kind == BindingKind::Prop { &mut self.props } else { &mut self.styles };
            let v = value(plan, row.expr);
            match dst.binary_search_by_key(&row.id, |&(k, _)| k) {
                Ok(i) => dst[i].1 = v,
                Err(i) => dst.insert(i, (row.id, v)),
            }
        }
    }
}

fn path_attribute(ty: NodeType, prop: PropId) -> bool {
    match ty {
        NodeType::SvgPath => prop == PropId::D,
        NodeType::SvgPolygon | NodeType::SvgPolyline => prop == PropId::Points,
        NodeType::SvgLine => matches!(prop, PropId::X1 | PropId::Y1 | PropId::X2 | PropId::Y2),
        _ => false,
    }
}

fn live_length(ty: NodeType, id: StyleId) -> bool {
    use StyleId::*;
    match ty {
        NodeType::SvgCircle => matches!(id, Cx | Cy),
        NodeType::SvgEllipse => matches!(id, Cx | Cy | Rx | Ry),
        NodeType::SvgRect => matches!(id, X | Y | Rx | Ry | Width | Height),
        _ => false,
    }
}

/// A literal outline stays only in the shared catalogue.
pub fn has_bound_path(plan: &Plan, site: u32) -> bool {
    let node = plan.node(NodesId(site));
    let Some(ty) = NodeType::from_wire(node.node_type) else { return false };
    node.bindings.iter().any(|id| {
        let b = plan.binding(id);
        let outline = match b.kind {
            BindingKind::Prop => PropId::from_wire(b.id).is_some_and(|p| path_attribute(ty, p)),
            BindingKind::Style => StyleId::from_bit(b.id.into()).is_some_and(|s| live_length(ty, s)),
        };
        outline && matches!(value(plan, b.expr), Value::Bound)
    })
}

/// Parse exactly one path with the catalogue parser. Invalid or over-budget
/// data clears this outline, leaving its siblings and paint bindings intact.
pub fn path_wire(d: &str) -> Option<Vec<u8>> {
    if d.len() > RUNTIME_MAX_WIRE_BYTES || d.contains(';') {
        return None;
    }
    outline_wire(svg::parse_d_whole(d)?)
}

pub fn points_wire(points: &str, closed: bool) -> Option<Vec<u8>> {
    if points.len() > RUNTIME_MAX_WIRE_BYTES {
        return None;
    }
    let points = svg::parse_points(points);
    if points.len() < 2 {
        return None;
    }
    outline_wire(svg::Path::polyline(&points, closed))
}

pub fn line_coordinate(value: &str) -> f32 {
    length(Value::Str(value)).unwrap_or_default()
}

pub fn line_wire([x1, y1, x2, y2]: [f32; 4]) -> Option<Vec<u8>> {
    outline_wire(svg::Path::polyline(&[(x1, y1), (x2, y2)], false))
}

// A unit viewBox and a single shape filled with currentColor.
const OUTLINE_HEADER: [u8; 27] =
    [1, 5, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0x3f, 0, 0, 0x80, 0x3f, 0xff, 0xff, 0, 0, 1];

fn outline_header(kind: u8, extra: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(OUTLINE_HEADER.len() + extra);
    bytes.extend_from_slice(&OUTLINE_HEADER);
    bytes[24] = kind;
    bytes
}

fn outline_wire(path: svg::Path) -> Option<Vec<u8>> {
    let n = path.0.len();
    if n > RUNTIME_MAX_SEGMENTS {
        return None;
    }
    let mut total = 2 + n;
    for segment in &path.0 {
        if !segment.within(RUNTIME_MAX_COORD) {
            return None;
        }
        total += seg_coord_bytes(seg(segment));
    }
    if total + OUTLINE_HEADER.len() > RUNTIME_MAX_WIRE_BYTES {
        return None;
    }
    let mut o = outline_header(1, total);
    write_segs(&mut o, path.0.iter().map(seg));
    Some(o)
}

/// The inherited paint state while walking down (SVG 2 §13 initial values).
#[derive(Clone)]
struct Inherited {
    shape: Shape,
    /// What `currentColor` reads here.
    current: Paint,
}

impl Inherited {
    fn into_shape(mut self, geometry: Geometry) -> Shape {
        self.shape.geometry = geometry;
        if self.shape.width <= 0.0 {
            self.shape.stroke = Paint::None;
        }
        self.shape
    }
}

impl Default for Inherited {
    fn default() -> Self {
        Inherited {
            shape: Shape::blank(Paint::Color { light: 0x0000_00ff, dark: 0x0000_00ff }, 1.0),
            current: Paint::Current,
        }
    }
}

#[derive(Default)]
struct Scratch<'a> {
    refusals: Vec<Refusal>,
    record: Record,
    node_ids: Vec<Option<String>>,
    /// Dedupes rows by (site, what).
    rows: HashMap<(u32, u8), u16>,
    bindings_buf: Bindings<'a>,
    node_limit_refused: bool,
    row_limit_refused: bool,
}

struct Lowering<'a, const META: bool> {
    plan: &'a Plan,
    children: &'a [(u32, u32, u32)],
    regions: &'a [(u32, &'a RegionsRow)],
    svg_loops: &'a HashMap<ArmsId, Vec<NodesRow>>,
    seed: Option<&'a dyn Fn(&str) -> String>,
    catalogue: Catalogue,
    scratch: Scratch<'a>,
}

/// Lower every `svg` in the plan for UIKit. A refused `svg` yields no record.
pub fn lower_plan<'a>(plan: &'a Plan, seed: Option<&'a dyn Fn(&str) -> String>) -> (Vec<Lowered>, Vec<Refusal>) {
    lower_catalogue(plan, seed, Catalogue::Uikit)
}

/// Check the same catalogue as the packager, retaining each refusal’s source operand.
pub fn lower_catalogue<'a>(
    plan: &'a Plan,
    seed: Option<&'a dyn Fn(&str) -> String>,
    catalogue: Catalogue,
) -> (Vec<Lowered>, Vec<Refusal>) {
    lower_catalogue_inner::<true>(plan, seed, catalogue)
}

pub(crate) fn lower_catalogue_inner<'a, const META: bool>(
    plan: &'a Plan,
    seed: Option<&'a dyn Fn(&str) -> String>,
    catalogue: Catalogue,
) -> (Vec<Lowered>, Vec<Refusal>) {
    let is_svg_parent = |p: NodesId| {
        NodeType::from_wire(plan.node(p).node_type).is_some_and(|t| t == NodeType::Svg || t.is_svg_element())
    };
    let (mut svg_roots, mut children, mut svg_loops) =
        (Vec::new(), Vec::new(), HashMap::<ArmsId, Vec<NodesRow>>::new());
    for (i, node) in plan.nodes.iter().enumerate() {
        if node.node_type == NodeType::Svg as u8 {
            svg_roots.push(i as u32);
        }
        if let Some(p) = node.parent {
            if is_svg_parent(p) {
                children.push((p.0, node.order, i as u32));
            }
        } else if let Some(arm) = node.arm.filter(|_| catalogue == Catalogue::Uikit) {
            let r = plan.region(plan.arm(arm).region);
            if r.kind == RegionKind::Each && r.parent.is_some_and(|p| plan.node(p).node_type == NodeType::Svg as u8) {
                svg_loops.entry(arm).or_default().push(node);
            }
        }
    }
    if svg_roots.is_empty() {
        return (Vec::new(), Vec::new());
    }
    children.sort_unstable();
    let mut regions = Vec::new();
    for r in &plan.regions {
        if let Some(p) = r.parent {
            if is_svg_parent(p) {
                regions.push((p.0, r));
            }
        } else if let Some(arm) = r.arm {
            svg_loops.remove(&arm);
        }
    }
    regions.sort_by_key(|&(p, _)| p);
    let (mut out, mut refusals) = (Vec::with_capacity(svg_roots.len()), Vec::new());
    let mut l = Lowering::<META> {
        plan,
        children: &children,
        regions: &regions,
        svg_loops: &svg_loops,
        seed,
        catalogue,
        scratch: Scratch::default(),
    };
    for i in svg_roots {
        l.scratch.refusals.clear();
        l.scratch.record = Record::default();
        l.scratch.node_ids.clear();
        l.scratch.rows.clear();
        (l.scratch.node_limit_refused, l.scratch.row_limit_refused) = (false, false);
        let (test_id, size) = l.root(i);
        if l.scratch.refusals.is_empty() {
            let (node_ids, record) = (std::mem::take(&mut l.scratch.node_ids), std::mem::take(&mut l.scratch.record));
            out.push(Lowered { site: i, test_id, size, node_ids, record });
        } else {
            refusals.append(&mut l.scratch.refusals);
        }
    }
    (out, refusals)
}

/// Styles a node of the subtree may carry, drawn by this record.
fn is_paint(s: StyleId) -> bool {
    use StyleId::*;
    const P: [StyleId; 13] = [
        Fill,
        Stroke,
        StrokeWidth,
        StrokeLinecap,
        StrokeLinejoin,
        StrokeMiterlimit,
        StrokeDasharray,
        StrokeDashoffset,
        FillOpacity,
        StrokeOpacity,
        FillRule,
        ClipRule,
        TextColor,
    ];
    P.contains(&s)
}
const PROPS: [PropId; 6] = [PropId::D, PropId::Points, PropId::X1, PropId::Y1, PropId::X2, PropId::Y2];
const GEOMETRY: [StyleId; 9] = {
    use StyleId::*;
    [Cx, Cy, R, Rx, Ry, X, Y, Width, Height]
};

fn slice_by_site<T>(items: &[T], site: u32, key: impl Fn(&T) -> u32) -> &[T] {
    let start = items.partition_point(|x| key(x) < site);
    let len = items[start..].iter().take_while(|x| key(x) == site).count();
    &items[start..start + len]
}

impl<const META: bool> Lowering<'_, META> {
    fn refuse(&mut self, site: u32, what: impl Into<String>, fix: impl Into<String>) {
        self.scratch.refusals.push(Refusal { site, binding: None, what: what.into(), fix: fix.into() });
    }

    fn refuse_regions(&mut self, site: u32) {
        let regions = slice_by_site(self.regions, site, |&(p, _)| p);
        let plan = self.plan;
        for &(_, r) in regions {
            let what = match (r.kind, value(plan, r.key)) {
                (RegionKind::When, Value::Str(diagnostic)) => diagnostic.to_owned(),
                (RegionKind::Each, _) => "a `for` loop inside an SVG".to_owned(),
                _ => format!("{:?} condition: {}", r.kind, operand(plan, r.subject)),
            };
            let body = self.svg_loops.get(&ArmsId(r.arms.start));
            let series = r.kind == RegionKind::Each
                && regions.len() == 1
                && slice_by_site(self.children, site, |&(p, _, _)| p).is_empty()
                && body.is_some_and(|nodes| independent_path(plan, plan.node(NodesId(site)), nodes));
            self.refuse(site, what, if series { SERIES_HINT } else { CONSTANT_CHILDREN });
        }
    }

    fn dynamic(&mut self, site: u32, kind: BindingKind, id: u16, name: &str, fix: &str) {
        // The last declaration wins, just as in bindings(). Resolve only on refusal.
        let bindings = self.plan.node(NodesId(site)).bindings;
        let matching = bindings.iter().filter(|&idx| {
            let row = self.plan.binding(idx);
            row.kind == kind && row.id == id
        });
        let binding = matching.last();
        self.scratch.refusals.push(Refusal { site, binding, what: format!("a dynamic {name}"), fix: fix.into() });
    }

    fn dynamic_style(&mut self, site: u32, style: StyleId, fix: &str) {
        self.dynamic(site, BindingKind::Style, style as u16, &attribute_name(style), fix);
    }

    fn root(&mut self, site: u32) -> (Option<String>, Option<(f32, f32)>) {
        let mut b = std::mem::take(&mut self.scratch.bindings_buf);
        b.fill(self.plan, site);
        let (mut test_id, mut hidden) = (None, false);
        for &(id, v) in &b.props {
            match PropId::from_wire(id) {
                Some(PropId::ViewBox) => match v {
                    Value::Str(s) => {
                        let vb = view_box(s);
                        match svg::view_box_transform(vb, None, 1.0, 1.0).and(vb) {
                            Some(vb) => self.scratch.record.view_box = Some([vb.x, vb.y, vb.width, vb.height]),
                            None => self.refuse(
                                site,
                                format!("viewBox {s:?} has no area or does not parse"),
                                "Write four numbers with a positive width and height",
                            ),
                        }
                    }
                    _ => self.refuse(site, "a viewBox bound to state", "Write the viewBox as a literal"),
                },
                Some(PropId::PreserveAspectRatio) => match v {
                    Value::Str(s) => match aspect(s) {
                        Some((align, slice)) => (self.scratch.record.align, self.scratch.record.slice) = (align, slice),
                        None => self.refuse(
                            site,
                            format!("preserveAspectRatio {s:?}"),
                            "Write none, or xMin|xMid|xMax with YMin|YMid|YMax, then meet or slice",
                        ),
                    },
                    _ => self.refuse(site, "a preserveAspectRatio bound to state", "Write it as a literal"),
                },
                Some(PropId::AccessibilityLabel) => match v {
                    Value::Str(s) if s.len() > u16::MAX as usize && !s.trim().is_empty() => self.refuse(
                        site,
                        format!("accessible label is {} bytes (limit {})", s.len(), u16::MAX),
                        "Shorten the svg aria-label to at most 65,535 UTF-8 bytes",
                    ),
                    Value::Str(s) => self.scratch.record.label = (!s.trim().is_empty()).then(|| s.to_owned()),
                    // Both hosts read the current name from the scene's Label row.
                    Value::Bound if matches!(self.catalogue, Catalogue::Android | Catalogue::Uikit) => {}
                    _ => {
                        self.refuse(site, "an accessible name bound to state on an svg", "Write the label as a literal")
                    }
                },
                Some(PropId::AccessibilityElementsHidden) => {
                    hidden = matches!(v, Value::Bool(true) | Value::Str("true"));
                }
                Some(PropId::TestId) => {
                    if let (true, Value::Str(s)) = (META, v) {
                        test_id = Some(s.into());
                    }
                }
                Some(p) => self.refuse(
                    site,
                    format!("the {p:?} property on an svg"),
                    "Remove it; the vector catalogue reads viewBox, preserveAspectRatio, aria-label and aria-hidden",
                ),
                None => self.refuse(site, format!("property id {id}"), "Rebuild with this toolchain"),
            }
        }
        if hidden {
            self.scratch.record.label = None;
        }
        let mut size = (None, None);
        for &(id, v) in &b.styles {
            match (StyleId::from_bit(id as u32), v) {
                (Some(StyleId::Width), Value::Num(n)) => size.0 = Some(n as f32),
                (Some(StyleId::Height), Value::Num(n)) => size.1 = Some(n as f32),
                (Some(StyleId::OverflowX | StyleId::OverflowY), v) if !matches!(v, Value::Str("hidden" | "clip")) => {
                    self.refuse(
                        site,
                        "an svg whose overflow is not hidden",
                        "Remove overflow: the record clips to its box",
                    );
                }
                (Some(_), _) => {}
                (None, _) => self.refuse(site, format!("style id {id}"), "Rebuild with this toolchain"),
            }
        }
        self.refuse_regions(site);
        let inherited = self.paint(site, &b, &Inherited::default());
        self.scratch.bindings_buf = b;
        let kids = slice_by_site(self.children, site, |&(p, _, _)| p);
        self.scratch.record.nodes.reserve(kids.len().min(u16::MAX as usize));
        if META {
            self.scratch.node_ids.reserve(kids.len().min(u16::MAX as usize));
        }
        for &(_, _, child) in kids {
            self.node(child, None, &inherited);
        }
        (test_id, size.0.zip(size.1))
    }

    fn node(&mut self, site: u32, parent: Option<u16>, inherited: &Inherited) {
        let plan = self.plan;
        let ty = NodeType::from_wire(plan.node(NodesId(site)).node_type);
        let Some(ty) = ty.filter(|t| t.is_svg_element()) else {
            return self.refuse(
                site,
                format!("{ty:?} inside an svg"),
                "Only g, path, circle, ellipse, rect, line, polyline and polygon draw inside an svg",
            );
        };
        use NodeType::{SvgCircle, SvgEllipse, SvgGroup, SvgLine, SvgPath, SvgPolygon, SvgPolyline, SvgRect};
        if !matches!(ty, SvgGroup | SvgPath | SvgPolyline | SvgPolygon | SvgCircle | SvgLine | SvgRect | SvgEllipse) {
            let tag = ty.svg_tag().unwrap_or("?");
            return self.refuse(
                site,
                format!("<{tag}> is not drawn by the vector catalogue"),
                format!("Remove <{tag}>, or draw the icon as an image (refused: {})", REFUSED.join(", ")),
            );
        }
        self.refuse_regions(site);
        let mut b = std::mem::take(&mut self.scratch.bindings_buf);
        b.fill(plan, site);
        // Scalar updates target a retained shape. Inherited group metrics still
        // require literals because one group can feed many descendants.
        let metrics = self.catalogue == Catalogue::Uikit && ty != NodeType::SvgGroup;
        let mut take_metric = |s: StyleId| {
            metrics
                && b.styles
                    .iter()
                    .position(|&(k, v)| k == s as u16 && v == Value::Bound)
                    .map(|i| b.styles.remove(i))
                    .is_some()
        };
        let radius = ty == NodeType::SvgCircle && take_metric(StyleId::R);
        let width = take_metric(StyleId::StrokeWidth);
        let alpha = take_metric(StyleId::StrokeOpacity);
        let (mut test_id, mut live_path, mut text) = (None, false, [None; 6]);
        for &(id, v) in &b.props {
            match PropId::from_wire(id) {
                Some(PropId::TestId) => {
                    if let (true, Value::Str(s)) = (META, v) {
                        test_id = Some(s.into());
                    }
                }
                Some(p) if PROPS.contains(&p) => match v {
                    Value::Bound if self.catalogue == Catalogue::Uikit && path_attribute(ty, p) => live_path = true,
                    Value::Bound => self.dynamic(
                        site,
                        BindingKind::Prop,
                        id,
                        &attribute_name(p),
                        "Use literal geometry. You can bind fill, stroke or color to state.",
                    ),
                    Value::Num(_) | Value::Str(_) => text[PROPS.iter().position(|&k| k == p).unwrap()] = Some(v),
                    Value::Bool(_) => self.refuse(site, format!("a boolean {}", attribute_name(p)), "Write a number"),
                },
                Some(p) => {
                    self.refuse(site, format!("the {p:?} property on <{}>", ty.svg_tag().unwrap_or("?")), "Remove it")
                }
                None => self.refuse(site, format!("property id {id}"), "Rebuild with this toolchain"),
            }
        }
        let mut lengths = [None; 9];
        let (mut opacity, mut transform) = (1.0f32, None);
        for &(id, v) in &b.styles {
            let Some(s) = StyleId::from_bit(id as u32) else {
                self.refuse(site, format!("style id {id}"), "Rebuild with this toolchain");
                continue;
            };
            if is_paint(s) {
                continue;
            }
            match (s, v) {
                (StyleId::Opacity, Value::Num(n)) => opacity = (n as f32).clamp(0.0, 1.0),
                (StyleId::Transform, Value::Str(t)) => {
                    match TransformList::parse(t).map(|l| l.matrix()).filter(|m| m.iter().all(|v| v.is_finite())) {
                        Some(m) => transform = (m != svg::transform::IDENTITY).then_some(m),
                        None => self.refuse(
                            site,
                            format!("transform {t:?}"),
                            "Write translate, scale, rotate, skewX, skewY or matrix",
                        ),
                    }
                }
                (g, v) if GEOMETRY.contains(&g) => match v {
                    Value::Bound if metrics && live_length(ty, g) => live_path = true,
                    Value::Bound => self.dynamic_style(site, g, "Write the shape's geometry as a literal"),
                    v => match length(v) {
                        Some(n) => lengths[GEOMETRY.iter().position(|&k| k == g).unwrap()] = Some(n),
                        None => self.refuse(
                            site,
                            format!("{} {v:?}", attribute_name(g)),
                            "Write a number of user units (px); percentages are not built",
                        ),
                    },
                },
                (StyleId::Opacity | StyleId::Transform, Value::Bound) => {
                    self.dynamic_style(site, s, "Write it as a literal")
                }
                (s, v) => self.refuse(
                    site,
                    format!("{} {v:?} on <{}>", attribute_name(s), ty.svg_tag().unwrap_or("?")),
                    format!("Remove it: the vector catalogue does not include it (refused: {})", REFUSED.join(", ")),
                ),
            }
        }
        if radius {
            // A unit circle preserves its centre even if the first radius is zero.
            lengths[GEOMETRY.iter().position(|&k| k == StyleId::R).unwrap()] = Some(1.0);
        }
        let mut paint = self.paint(site, &b, inherited);
        self.scratch.bindings_buf = b;
        if width {
            paint.shape.width = 1.;
        }
        if alpha {
            paint.shape.stroke_opacity = 1.;
        }
        if (width || radius) && !paint.shape.dashes.is_empty() {
            return self.refuse(site, "dashes on a bound shape", "Use a solid stroke or literal geometry");
        }
        let geometry = if live_path {
            if !paint.shape.dashes.is_empty() {
                return self.refuse(site, "dashes on a bound path", "Use a solid stroke or a literal path");
            }
            Some(Geometry::Path(Vec::new()))
        } else if ty == NodeType::SvgGroup {
            None
        } else {
            self.geometry(site, ty, &text, &lengths)
        };
        if ty != NodeType::SvgGroup && geometry.is_none() {
            // A shape with no area renders nothing (SVG 2 §10), as in a browser.
            return;
        }
        if let Some(geom) = geometry.as_ref().filter(|_| paint.shape.width > 0.0 && paint.shape.stroke != Paint::None) {
            if let Err(msg) = crate::record::check_dash_budget(geom, &paint.shape.dashes) {
                self.refuse(site, msg, "Use a larger dash period or fewer dashes (at most 1,000 computed dashes)");
                return;
            }
        }
        let Some(index) = u16::try_from(self.scratch.record.nodes.len()).ok().filter(|&i| i < u16::MAX) else {
            if !self.scratch.node_limit_refused {
                self.scratch.node_limit_refused = true;
                self.refuse(
                    site,
                    format!("svg has more than {} nodes", u16::MAX),
                    "Simplify the svg to at most 65,535 groups and shapes",
                );
            }
            return;
        };
        for (on, what) in [
            (live_path, Dynamic::Path(index)),
            (radius && !live_path, Dynamic::Radius(index)),
            (width, Dynamic::StrokeWidth(index)),
            (alpha, Dynamic::StrokeOpacity(index)),
        ] {
            if on {
                self.row(site, what);
            }
        }
        if META {
            self.scratch.node_ids.push(test_id);
        }
        if let Some(g) = geometry {
            self.scratch.record.nodes.push(Node { parent, transform, opacity, shape: Some(paint.into_shape(g)) });
        } else {
            self.scratch.record.nodes.push(Node { parent, transform, opacity, shape: None });
            for &(_, _, child) in slice_by_site(self.children, site, |&(p, _, _)| p) {
                self.node(child, Some(index), &paint);
            }
        }
    }

    fn row(&mut self, site: u32, what: Dynamic) -> Paint {
        if let Some(&i) = self.scratch.rows.get(&(site, what.tag())) {
            return Paint::Row(i);
        }
        let Some(next) = u16::try_from(self.scratch.record.rows.len()).ok().filter(|&i| i < u16::MAX) else {
            if !self.scratch.row_limit_refused {
                self.scratch.row_limit_refused = true;
                self.refuse(
                    site,
                    format!("svg has more than {} dynamic paint rows", u16::MAX),
                    "Reduce state-bound fill, stroke or color bindings to at most 65,535",
                );
            }
            return Paint::None;
        };
        self.scratch.rows.insert((site, what.tag()), next);
        self.scratch.record.rows.push(Row { site, what });
        Paint::Row(next)
    }

    fn color(&mut self, site: u32, what: Dynamic, v: Value, current: Paint) -> Option<Paint> {
        let s = match v {
            Value::Bound => return Some(self.row(site, what)),
            Value::Str(s) => s,
            v => {
                self.refuse(site, format!("{what:?} {v:?}"), "Write a colour");
                return None;
            }
        };
        let paint = KPaint::parse(s).filter(|p| what != Dynamic::Color || *p != KPaint::None);
        let plan = self.plan;
        let token = paint
            .is_none()
            .then(|| plan.theme.iter().find(|t| plan.str(t.name) == s).map(|t| plan.str(t.value)))
            .flatten();
        let paint = paint.or_else(|| token.and_then(parse_color_value).map(KPaint::Color));
        let is_role = |v: &str| svg::COLOR_ROLES.contains(&v.strip_prefix("-exact-").unwrap_or(v));
        match (paint, token) {
            (Some(KPaint::None), _) => return Some(Paint::None),
            (Some(KPaint::CurrentColor), _) => return Some(current),
            (Some(KPaint::Color(ParsedColor::Fixed(c))), _) => return Some(Paint::Color { light: c, dark: c }),
            (Some(KPaint::Color(ParsedColor::LightDark(a, b))), _) => return Some(Paint::Color { light: a, dark: b }),
            (Some(KPaint::Url(..)), _) => self.refuse(
                site,
                format!("the paint {s:?}: gradients and patterns"),
                "Use a colour, currentColor or none",
            ),
            (_, Some(value)) if is_role(value) => self.refuse(
                site,
                format!("the theme token {s:?} as SVG paint because its value is the system role {value:?}"),
                format!("Set {s} to an explicit pair such as light-dark(#FFFFFF, #1C1C1E)"),
            ),
            (Some(KPaint::Color(c)), _) => self.refuse(
                site,
                format!("the colour {s:?} ({c:?}): roles, platform colours and wide-gamut colours"),
                "Use a hex, rgb(), named or light-dark() colour, or a theme token",
            ),
            (None, _) => {
                self.refuse(site, format!("the paint {s:?}"), "Use a colour, currentColor, none or a theme token")
            }
        }
        None
    }

    fn paint(&mut self, site: u32, b: &Bindings, inherited: &Inherited) -> Inherited {
        let mut p = inherited.clone();
        let get = |s: StyleId| b.styles.binary_search_by_key(&(s as u16), |&(k, _)| k).ok().map(|i| b.styles[i].1);
        if let Some(c) = get(StyleId::TextColor).and_then(|v| self.color(site, Dynamic::Color, v, inherited.current)) {
            p.current = c;
        }
        // currentColor resolves where it is specified, to that node's color.
        if let Some(c) = get(StyleId::Fill).and_then(|v| self.color(site, Dynamic::Fill, v, p.current)) {
            p.shape.fill = c;
        }
        if let Some(c) = get(StyleId::Stroke).and_then(|v| self.color(site, Dynamic::Stroke, v, p.current)) {
            p.shape.stroke = c;
        }
        let number = |s: StyleId, slot: &mut f32, min: f32, this: &mut Self| match get(s) {
            None => {}
            Some(Value::Bound) => this.dynamic_style(site, s, "Write a literal number"),
            Some(v) => match length(v) {
                Some(n) if n >= min => *slot = n,
                _ => this.refuse(
                    site,
                    format!("{} {v:?}", attribute_name(s)),
                    format!("Write a literal number at least {min}"),
                ),
            },
        };
        number(StyleId::StrokeWidth, &mut p.shape.width, 0.0, self);
        number(StyleId::StrokeMiterlimit, &mut p.shape.miter, 1.0, self);
        number(StyleId::StrokeDashoffset, &mut p.shape.dash_offset, f32::MIN, self);
        let unit = |s: StyleId, slot: &mut f32, this: &mut Self| match get(s) {
            None => {}
            Some(Value::Bound) => this.dynamic_style(site, s, "Write a literal number from 0 to 1"),
            Some(Value::Num(n)) => *slot = (n as f32).clamp(0.0, 1.0),
            Some(v) => this.refuse(site, format!("{} {v:?}", attribute_name(s)), "Write a literal number from 0 to 1"),
        };
        unit(StyleId::FillOpacity, &mut p.shape.fill_opacity, self);
        unit(StyleId::StrokeOpacity, &mut p.shape.stroke_opacity, self);
        match get(StyleId::FillRule) {
            None => {}
            Some(Value::Str("evenodd")) => p.shape.even_odd = true,
            Some(Value::Str("nonzero")) => p.shape.even_odd = false,
            Some(v) => self.refuse(site, format!("fill-rule {v:?}"), "Write nonzero or evenodd"),
        }
        // Only a clipPath uses clip-rule. A drawn shape keeps its fill-rule.
        match get(StyleId::ClipRule) {
            None | Some(Value::Str("nonzero" | "evenodd")) => {}
            Some(Value::Bound) => self.dynamic_style(site, StyleId::ClipRule, "Write nonzero or evenodd"),
            Some(v) => self.refuse(site, format!("clip-rule {v:?}"), "Write nonzero or evenodd"),
        }
        match get(StyleId::StrokeLinecap) {
            None => {}
            Some(Value::Str("butt")) => p.shape.cap = Cap::Butt,
            Some(Value::Str("round")) => p.shape.cap = Cap::Round,
            Some(Value::Str("square")) => p.shape.cap = Cap::Square,
            Some(v) => self.refuse(site, format!("stroke-linecap {v:?}"), "Write butt, round or square"),
        }
        match get(StyleId::StrokeLinejoin) {
            None => {}
            Some(Value::Str("miter")) => p.shape.join = Join::Miter,
            Some(Value::Str("round")) => p.shape.join = Join::Round,
            Some(Value::Str("bevel")) => p.shape.join = Join::Bevel,
            Some(v) => self.refuse(
                site,
                format!("stroke-linejoin {v:?} (miter-clip and arcs are not built)"),
                "Write miter, round or bevel",
            ),
        }
        match get(StyleId::StrokeDasharray) {
            None => {}
            Some(Value::Str(s)) => match dashes(s) {
                Some(d) => p.shape.dashes = d,
                None => self.refuse(site, format!("stroke-dasharray {s:?}"), "Write none or non-negative numbers"),
            },
            Some(Value::Num(n)) if n > 0.0 => p.shape.dashes = vec![n as f32, n as f32],
            Some(v) => self.refuse(site, format!("stroke-dasharray {v:?}"), "Write it as a literal"),
        }
        p
    }

    fn geometry(
        &mut self,
        site: u32,
        ty: NodeType,
        text: &[Option<Value<'_>>; 6],
        lengths: &[Option<f32>; 9],
    ) -> Option<Geometry> {
        let len = |s: StyleId| lengths[GEOMETRY.iter().position(|&k| k == s).unwrap()];
        let prop = |p: PropId| text[PROPS.iter().position(|&k| k == p).unwrap()];
        let text_str = |p: PropId| match prop(p)? {
            Value::Str(s) => Some(Cow::Borrowed(s)),
            Value::Num(n) => Some(Cow::Owned(n.to_string())),
            _ => None,
        };
        // A line property rounds through its decimal spelling. A direct cast
        // can pick the other neighbour at an f32 midpoint.
        let at = |p| match prop(p) {
            Some(Value::Num(n)) if n.is_finite() && f64::from(n as f32) == n => n as f32,
            _ => text_str(p).and_then(|t| length(Value::Str(&t))).unwrap_or(0.0),
        };
        match ty {
            NodeType::SvgPath => {
                let d = text_str(PropId::D)?;
                let d: Cow<'_, str> = match self.seed {
                    Some(seed) => Cow::Owned(seed(&d)),
                    None => d,
                };
                match svg::parse_d_whole(&d) {
                    Some(path) if path.0.len() > u16::MAX as usize => {
                        self.refuse(
                            site,
                            format!("path has {} segments (limit {})", path.0.len(), u16::MAX),
                            "Simplify or split the path to at most 65,535 segments",
                        );
                        None
                    }
                    Some(path) => Some(Geometry::Path(path.0.iter().map(seg).collect())),
                    None if d.trim().is_empty() || d.trim() == "none" => None,
                    None => {
                        let good = svg::parse_d(&d).0.len();
                        self.refuse(
                            site,
                            format!("path data {d:?} has an error after its first {good} segments"),
                            "Correct the path data (SVG 2 §9.3 grammar)",
                        );
                        None
                    }
                }
            }
            NodeType::SvgPolyline | NodeType::SvgPolygon => {
                let pts = svg::parse_points(&text_str(PropId::Points)?);
                let closed = ty == NodeType::SvgPolygon;
                if pts.len() < 2 {
                    return None;
                }
                let seg_count = pts.len() + usize::from(closed);
                if seg_count > u16::MAX as usize {
                    let tag = ty.svg_tag().unwrap_or("polyline");
                    self.refuse(
                        site,
                        format!("{tag} has {seg_count} segments (limit {})", u16::MAX),
                        "Simplify or split the shape to at most 65,535 segments",
                    );
                    return None;
                }
                let mut segs = Vec::with_capacity(seg_count);
                segs.push(Seg::Move(pts[0].0, pts[0].1));
                segs.extend(pts[1..].iter().map(|&(x, y)| Seg::Line(x, y)));
                if closed {
                    segs.push(Seg::Close);
                }
                Some(Geometry::Path(segs))
            }
            NodeType::SvgLine => Some(Geometry::Path(vec![
                Seg::Move(at(PropId::X1), at(PropId::Y1)),
                Seg::Line(at(PropId::X2), at(PropId::Y2)),
            ])),
            _ => basic_shape(ty, len),
        }
    }
}

fn basic_shape(ty: NodeType, len: impl Fn(StyleId) -> Option<f32>) -> Option<Geometry> {
    match ty {
        NodeType::SvgCircle | NodeType::SvgEllipse => {
            let (rx, ry) = if ty == NodeType::SvgCircle {
                let r = len(StyleId::R).unwrap_or(0.0);
                (r, r)
            } else {
                let (a, b) = (len(StyleId::Rx), len(StyleId::Ry));
                a.or(b).zip(b.or(a))?
            };
            (rx > 0.0 && ry > 0.0).then(|| Geometry::Ellipse {
                cx: len(StyleId::Cx).unwrap_or(0.0),
                cy: len(StyleId::Cy).unwrap_or(0.0),
                rx,
                ry,
            })
        }
        NodeType::SvgRect => {
            let (w, h) = (len(StyleId::Width).unwrap_or(0.0), len(StyleId::Height).unwrap_or(0.0));
            if !(w > 0.0 && h > 0.0) {
                return None;
            }
            let (a, b) = (len(StyleId::Rx).filter(|v| *v >= 0.0), len(StyleId::Ry).filter(|v| *v >= 0.0));
            let (rx, ry) = a.or(b).zip(b.or(a)).unwrap_or((0.0, 0.0));
            let (rx, ry) = (rx.min(w / 2.0), ry.min(h / 2.0));
            let (rx, ry) = if rx > 0.0 && ry > 0.0 { (rx, ry) } else { (0.0, 0.0) };
            Some(Geometry::Rect { x: len(StyleId::X).unwrap_or(0.0), y: len(StyleId::Y).unwrap_or(0.0), w, h, rx, ry })
        }
        _ => None,
    }
}

/// Use the catalogue's geometry rules with the current values of bound lengths.
pub fn shape_wire(plan: &Plan, site: u32, read: impl Fn(u16) -> Option<f32>) -> Option<Vec<u8>> {
    let node = plan.node(NodesId(site));
    let ty = NodeType::from_wire(node.node_type)?;
    let mut lengths = [None; GEOMETRY.len()];
    for id in node.bindings.iter() {
        let b = plan.binding(id);
        if b.kind != BindingKind::Style {
            continue;
        }
        let Some(i) = GEOMETRY.iter().position(|&k| k as u16 == b.id) else { continue };
        let n = match value(plan, b.expr) {
            Value::Bound => read(b.id)?,
            v => length(v)?,
        };
        if !n.is_finite() || n.abs() > RUNTIME_MAX_COORD {
            return None;
        }
        lengths[i] = Some(n);
    }
    let geometry = basic_shape(ty, |s| lengths[GEOMETRY.iter().position(|&k| k == s)?])?;
    let mut bytes = outline_header(geometry.wire_kind(), 24);
    geometry.write(&mut bytes);
    Some(bytes)
}

/// What of SVG this build refuses by name rather than draw wrong.
pub const REFUSED: &[&str] = &[
    "gradients",
    "patterns",
    "use",
    "symbol",
    "defs",
    "text",
    "filters",
    "masks",
    "clip paths",
    "markers",
    "nested svg",
    "foreignObject",
    "animations and transitions",
    "pathLength",
    "percentage lengths",
    "paint-order",
    "vector-effect",
    "transform-origin",
    "miter-clip and arcs joins",
    "mix-blend-mode",
    "visibility",
    "dynamic points, non-path geometry, transform or opacity",
];

/// The paths of a one-colour icon. Each path fills independently, including
/// overlapping shapes with an even-odd fill rule. No device parses path text.
pub fn template(bounds: &str, paths: &str, even_odd: bool) -> Result<Record, String> {
    let b = view_box(bounds).ok_or("invalid template viewBox")?;
    let hint = paths.split(';').take(64).count();
    let mut nodes = Vec::with_capacity(hint);
    let mut style = Inherited::default();
    (style.shape.fill, style.shape.even_odd) = (Paint::Current, even_odd);
    for d in paths.split(';') {
        let path = svg::parse_d_whole(d).ok_or("invalid template path")?;
        if path.0.is_empty() || path.0.len() > u16::MAX as usize || nodes.len() == u16::MAX as usize {
            return Err("empty or oversized template path list".into());
        }
        nodes.push(Node {
            parent: None,
            transform: None,
            opacity: 1.0,
            shape: Some(style.clone().into_shape(Geometry::Path(path.0.iter().map(seg).collect()))),
        });
    }
    Ok(Record { view_box: Some([b.x, b.y, b.width, b.height]), nodes, ..Record::default() })
}

fn seg(s: &KSeg) -> Seg {
    match *s {
        KSeg::Move(x, y) => Seg::Move(x, y),
        KSeg::Line(x, y) => Seg::Line(x, y),
        KSeg::Cubic(a, b, c, d, e, f) => Seg::Cubic(a, b, c, d, e, f),
        KSeg::Close => Seg::Close,
    }
}

fn view_box(s: &str) -> Option<svg::ViewBox> {
    let mut it = s.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|p| !p.is_empty());
    let mut n = [0.0f32; 4];
    for slot in &mut n {
        *slot = it.next()?.parse::<f32>().ok().filter(|v| v.is_finite())?;
    }
    (it.next().is_none() && n[2] > 0.0 && n[3] > 0.0).then_some(svg::ViewBox {
        x: n[0],
        y: n[1],
        width: n[2],
        height: n[3],
    })
}

fn aspect(s: &str) -> Option<(Align, bool)> {
    let mut w = s.split_whitespace();
    let align = w.next()?;
    let slice = match (w.next(), w.next()) {
        (None | Some("meet"), None) => false,
        (Some("slice"), None) => true,
        _ => return None,
    };
    if align == "none" {
        return Some((Align::None, slice));
    }
    let pos = |t: &str| ["Min", "Mid", "Max"].iter().position(|&k| k == t).map(|i| i as u8);
    Some((Align::Fit(pos(align.strip_prefix('x')?.get(..3)?)?, pos(align.get(4..)?.strip_prefix('Y')?)?), slice))
}

/// A length in user units: a number, or a number with `px`.
fn length(v: Value) -> Option<f32> {
    let n = match v {
        Value::Num(n) => n as f32,
        Value::Str(s) => {
            let t = s.trim();
            t.strip_suffix("px").unwrap_or(t).parse::<f32>().ok()?
        }
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// A dash list repeated to an even count (SVG 2 §13.5.4); `none` or all
/// zeros is solid. A length may carry one `px`, in any case, as the check reads it.
fn dashes(s: &str) -> Option<Vec<f32>> {
    if s.trim() == "none" {
        return Some(vec![]);
    }
    let mut d: Vec<f32> = s
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| parse_length(p).filter(|v| *v >= 0.0))
        .collect::<Option<_>>()?;
    if d.iter().all(|v| *v == 0.0) {
        return Some(Vec::new());
    } else if d.len() % 2 == 1 {
        d.extend_from_within(..);
    }
    (d.len() <= 255).then_some(d)
}

fn attribute_name(s: impl std::fmt::Debug) -> String {
    format!("{s:?}").chars().fold(String::new(), |mut o, c| {
        if c.is_uppercase() && !o.is_empty() {
            o.push('-');
        }
        o.push(c.to_ascii_lowercase());
        o
    })
}
