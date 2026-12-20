//! The vector record: what a host needs to draw one `svg` subtree, computed
//! at build so that no host parses SVG (SVG 2 §8.2, §9.3, §10, §13).
//!
//! A record is bounded: at most 65,535 nodes, each a group or one shape, in
//! document order, every parent before its children.

use serde::Serialize;

/// One `svg` element's drawing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Record {
    /// `viewBox` as min-x, min-y, width, height; `None` draws user units as points.
    pub view_box: Option<[f32; 4]>,
    /// `preserveAspectRatio`'s alignment.
    pub align: Align,
    /// `preserveAspectRatio`'s `slice` (otherwise `meet`).
    pub slice: bool,
    /// The literal accessible name, if present. Android and UIKit read bound names
    /// from the scene so instances can share a drawing.
    pub label: Option<String>,
    /// Groups and shapes in document order.
    pub nodes: Vec<Node>,
    /// The values the engine sets after build, each a row (see [`Row`]).
    pub rows: Vec<Row>,
}

/// `preserveAspectRatio`'s alignment: `none`, or x and y each min, mid or max.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Align {
    None,
    /// x then y, each 0 (min), 1 (mid) or 2 (max).
    Fit(u8, u8),
}

impl Default for Align {
    fn default() -> Self {
        Self::Fit(1, 1)
    }
}

/// A group or a shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    /// Index of the enclosing group; `None` for a child of the `svg`.
    pub parent: Option<u16>,
    /// The node's own `transform` as `[a, b, c, d, e, f]`; ancestors' are theirs.
    pub transform: Option<[f32; 6]>,
    /// Group opacity, composited as one layer (SVG 2 §13.6, CSS Color 4 §15).
    pub opacity: f32,
    /// `None` for a group (`g`).
    pub shape: Option<Shape>,
}

/// A shape with its resolved paint: SVG's inherited paint properties are
/// resolved at build, so a host never cascades.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    pub geometry: Geometry,
    pub fill: Paint,
    pub fill_opacity: f32,
    pub even_odd: bool,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    /// Stroke width in user units: the host's transform scales it once.
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter: f32,
    /// Dash lengths in user units, already repeated to an even count; empty is solid.
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
}

impl Shape {
    pub(crate) fn blank(fill: Paint, width: f32) -> Self {
        Self {
            geometry: Geometry::Path(Vec::new()),
            fill,
            fill_opacity: 1.0,
            even_odd: false,
            stroke: Paint::None,
            stroke_opacity: 1.0,
            width,
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 4.0,
            dashes: Vec::new(),
            dash_offset: 0.0,
        }
    }
}

/// What a shape draws, in its own user units.
///
/// Path data, points, `line`, `polyline` and `polygon` are segments. A
/// circle, an ellipse and a rect keep their compact forms: 4 and 6 numbers
/// against 26 and up to 34 as segments. Their outline, start point and
/// direction are SVG 2 §10's, rebuilt by [`Geometry::segments`] and by the host.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Geometry {
    Path(Vec<Seg>),
    Ellipse { cx: f32, cy: f32, rx: f32, ry: f32 },
    Rect { x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32 },
}

impl Geometry {
    pub(crate) fn wire_kind(&self) -> u8 {
        match self {
            Geometry::Path(_) => 1,
            Geometry::Ellipse { .. } => 2,
            Geometry::Rect { .. } => 3,
        }
    }

    pub(crate) fn write(&self, o: &mut Vec<u8>) {
        match self {
            Geometry::Path(segs) => write_segs(o, segs.iter().copied()),
            Geometry::Ellipse { cx, cy, rx, ry } => push_f32s(o, &[*cx, *cy, *rx, *ry]),
            Geometry::Rect { x, y, w, h, rx, ry } => push_f32s(o, &[*x, *y, *w, *h, *rx, *ry]),
        }
    }
}

/// One absolute segment. Relative and shorthand commands, implicit repeats,
/// quadratics (elevated exactly) and arcs (as cubics of at most 90°) are
/// resolved by the build.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A fill or stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Paint {
    None,
    /// `currentColor` where the subtree sets no `color`: the host's
    /// inherited text colour, which follows light and dark.
    Current,
    /// RGBA under a light and a dark scheme (equal when fixed).
    Color {
        light: u32,
        dark: u32,
    },
    /// A value the engine supplies: the index of a [`Row`].
    Row(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

/// A value bound to state: the engine evaluates the binding and the host
/// updates the corresponding layer without replacing the vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The plan node whose binding supplies the value.
    pub site: u32,
    pub what: Dynamic,
}

/// The properties that may change after build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Dynamic {
    Fill,
    Stroke,
    /// `color`, which every `currentColor` below it reads.
    Color,
    /// Bound path data in a baked catalogue names its receiving shape.
    Path(u16),
    Radius(u16),
    StrokeWidth(u16),
    StrokeOpacity(u16),
}

impl Dynamic {
    pub(crate) fn tag(self) -> u8 {
        match self {
            Self::Fill => 0,
            Self::Stroke => 1,
            Self::Color => 2,
            Self::Path(_) => 3,
            Self::Radius(_) => 4,
            Self::StrokeWidth(_) => 5,
            Self::StrokeOpacity(_) => 6,
        }
    }
}

const KAPPA: f32 = 0.552_284_8;

impl Geometry {
    /// The outline as segments, as SVG 2 §10 defines each shape's path.
    pub fn segments(&self) -> Vec<Seg> {
        use Seg::*;
        match *self {
            Geometry::Path(ref s) => s.clone(),
            Geometry::Ellipse { cx, cy, rx, ry } => {
                let (kx, ky) = (rx * KAPPA, ry * KAPPA);
                vec![
                    Move(cx + rx, cy),
                    Cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
                    Cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
                    Cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
                    Cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
                    Close,
                ]
            }
            Geometry::Rect { x, y, w, h, rx, ry } => {
                if rx <= 0.0 || ry <= 0.0 {
                    return vec![Move(x, y), Line(x + w, y), Line(x + w, y + h), Line(x, y + h), Close];
                }
                let (kx, ky, r, b) = (rx * KAPPA, ry * KAPPA, x + w, y + h);
                vec![
                    Move(x + rx, y),
                    Line(r - rx, y),
                    Cubic(r - rx + kx, y, r, y + ry - ky, r, y + ry),
                    Line(r, b - ry),
                    Cubic(r, b - ry + ky, r - rx + kx, b, r - rx, b),
                    Line(x + rx, b),
                    Cubic(x + rx - kx, b, x, b - ry + ky, x, b - ry),
                    Line(x, y + ry),
                    Cubic(x, y + ry - ky, x + rx - kx, y, x + rx, y),
                    Close,
                ]
            }
        }
    }
}

/// The binary form a host reads: little-endian, no padding.
///
/// ```text
/// record  := flags:u8 align:u8 nodes:u16 rows:u16 [viewBox:4f32] [label:u16 len, utf8]
///            node* row*
/// flags   := 1 viewBox | 2 slice | 4 label
/// align   := 0 none | 1 + x + 3y (x, y in 0..3)
/// node    := parent:u16 (0xffff none) kind:u8 (0 group 1 path 2 ellipse 3 rect)
///            bits:u8 [transform:6f32] [opacity:f32] shape?
/// bits    := 1 transform | 2 opacity | 4 even-odd | 8 stroke | 16 dashes
///            | 32 fill-opacity | 64 stroke-opacity
/// shape   := paint(fill) [fill-opacity:f32] [paint(stroke) width:f32 cap:u8 join:u8
///            miter:f32 [count:u8 dash:f32* offset:f32] [stroke-opacity:f32]] geometry
/// paint   := 0 none | 1 current | 2 rgba:u32 | 3 light:u32 dark:u32 | 4 row:u16
/// path    := count:u16 verb:u8* point:2f32* (verbs 0 move 1 line 2 cubic 3 close)
/// ellipse := 4f32; rect := 6f32
/// row     := site:u32 what:u8 (0 fill 1 stroke 2 color 3 path 4 r 5 width 6 alpha) [shape target:u16]
/// ```
pub fn encode(r: &Record) -> Vec<u8> {
    try_encode(r).expect("vector record exceeds binary wire limits")
}

fn encoded_capacity(r: &Record) -> Result<usize, String> {
    let paint_len = |p| match p {
        Paint::None | Paint::Current => 1,
        Paint::Row(_) => 3,
        Paint::Color { light, dark } if light == dark => 5,
        Paint::Color { .. } => 9,
    };
    let mut cap = 6 + usize::from(r.view_box.is_some()) * 16;
    if let Some(label) = &r.label {
        if label.len() > u16::MAX as usize {
            return Err(format!(
                "accessible label is {} bytes (limit 65535); shorten the svg aria-label to at most 65,535 UTF-8 bytes",
                label.len()
            ));
        }
        cap += 2 + label.len();
    }
    for n in &r.nodes {
        cap += 4 + usize::from(n.transform.is_some()) * 24 + usize::from(n.opacity != 1.0) * 4;
        let Some(s) = &n.shape else { continue };
        cap += paint_len(s.fill) + usize::from(s.fill_opacity != 1.0) * 4;
        if s.stroke != Paint::None {
            if s.dashes.len() > u8::MAX as usize {
                return Err(format!(
                    "stroke-dasharray has {} entries (limit 255); shorten the dash list to at most 255 entries",
                    s.dashes.len()
                ));
            }
            let dash = if s.dashes.is_empty() { 0 } else { 5 + s.dashes.len() * 4 };
            cap += paint_len(s.stroke) + 10 + dash + usize::from(s.stroke_opacity != 1.0) * 4;
        }
        cap += match &s.geometry {
            Geometry::Path(segs) => {
                if segs.len() > u16::MAX as usize {
                    return Err(format!(
                        "path has {} segments (limit 65535); simplify or split the path to at most 65,535 segments",
                        segs.len()
                    ));
                }
                2 + segs.len() + segs.iter().copied().map(seg_coord_bytes).sum::<usize>()
            }
            Geometry::Ellipse { .. } => 16,
            Geometry::Rect { .. } => 24,
        };
    }
    Ok(cap + r.rows.iter().map(|row| 5 + usize::from(row.what.tag() >= 3) * 2).sum::<usize>())
}

#[inline]
pub(crate) fn seg_coord_bytes(seg: Seg) -> usize {
    match seg {
        Seg::Move(..) | Seg::Line(..) => 8,
        Seg::Cubic(..) => 24,
        Seg::Close => 0,
    }
}

#[inline]
fn push_f32s(o: &mut Vec<u8>, vals: &[f32]) {
    let mut chunks = vals.chunks_exact(2);
    for p in &mut chunks {
        o.extend_from_slice(&(u64::from(p[0].to_bits()) | (u64::from(p[1].to_bits()) << 32)).to_le_bytes());
    }
    if let [last] = chunks.remainder() {
        o.extend_from_slice(&last.to_le_bytes());
    }
}

pub(crate) fn write_segs<I: ExactSizeIterator<Item = Seg> + Clone>(o: &mut Vec<u8>, segs: I) {
    o.extend_from_slice(&(segs.len() as u16).to_le_bytes());
    o.extend(segs.clone().map(|seg| match seg {
        Seg::Move(..) => 0,
        Seg::Line(..) => 1,
        Seg::Cubic(..) => 2,
        Seg::Close => 3,
    }));
    for seg in segs {
        match seg {
            Seg::Move(x, y) | Seg::Line(x, y) => push_f32s(o, &[x, y]),
            Seg::Cubic(a, b, c, d, e, g) => push_f32s(o, &[a, b, c, d, e, g]),
            Seg::Close => {}
        }
    }
}

/// Checked binary encoding into an existing buffer; refuses any record that exceeds the wire format's integer limits.
pub(crate) fn try_encode_into(r: &Record, o: &mut Vec<u8>) -> Result<(), String> {
    let node_count = u16::try_from(r.nodes.len()).map_err(|_| {
        format!("record has {} nodes (limit {}); simplify the svg to at most 65,535 nodes", r.nodes.len(), u16::MAX)
    })?;
    let row_count = u16::try_from(r.rows.len()).map_err(|_| {
        format!(
            "record has {} dynamic paint rows (limit {}); reduce state-bound paints to at most 65,535",
            r.rows.len(),
            u16::MAX
        )
    })?;
    let cap = encoded_capacity(r)?;
    o.clear();
    o.reserve(cap);
    let align_byte = match r.align {
        Align::None => 0,
        Align::Fit(x, y) => 1 + x + 3 * y,
    };
    o.extend([r.view_box.is_some() as u8 | (r.slice as u8) << 1 | (r.label.is_some() as u8) << 2, align_byte]);
    o.extend(node_count.to_le_bytes());
    o.extend(row_count.to_le_bytes());
    if let Some(vb) = r.view_box {
        push_f32s(o, &vb);
    }
    if let Some(label) = &r.label {
        o.extend((label.len() as u16).to_le_bytes());
        o.extend(label.as_bytes());
    }
    for n in &r.nodes {
        if n.parent == Some(u16::MAX) {
            return Err(
                "node parent 0xffff collides with the root sentinel; simplify the svg to at most 65,535 nodes".into()
            );
        }
        o.extend(n.parent.unwrap_or(u16::MAX).to_le_bytes());
        let s = n.shape.as_ref();
        let kind = s.map_or(0, |shape| shape.geometry.wire_kind());
        let stroke = s.is_some_and(|s| s.stroke != Paint::None);
        let bits = n.transform.is_some() as u8
            | ((n.opacity != 1.0) as u8) << 1
            | (s.is_some_and(|s| s.even_odd) as u8) << 2
            | (stroke as u8) << 3
            | ((stroke && s.is_some_and(|s| !s.dashes.is_empty())) as u8) << 4
            | (s.is_some_and(|s| s.fill_opacity != 1.0) as u8) << 5
            | ((stroke && s.is_some_and(|s| s.stroke_opacity != 1.0)) as u8) << 6;
        o.extend([kind, bits]);
        if let Some(t) = n.transform {
            push_f32s(o, &t);
        }
        if n.opacity != 1.0 {
            push_f32s(o, &[n.opacity]);
        }
        let Some(s) = s else { continue };
        paint(o, s.fill);
        if s.fill_opacity != 1.0 {
            push_f32s(o, &[s.fill_opacity]);
        }
        if stroke {
            paint(o, s.stroke);
            push_f32s(o, &[s.width]);
            o.extend([s.cap as u8, s.join as u8]);
            push_f32s(o, &[s.miter]);
            if !s.dashes.is_empty() {
                o.push(s.dashes.len() as u8);
                push_f32s(o, &s.dashes);
                push_f32s(o, &[s.dash_offset]);
            }
            if s.stroke_opacity != 1.0 {
                push_f32s(o, &[s.stroke_opacity]);
            }
        }
        s.geometry.write(o);
    }
    for row in &r.rows {
        o.extend(row.site.to_le_bytes());
        o.push(row.what.tag());
        if let Dynamic::Path(node) | Dynamic::Radius(node) | Dynamic::StrokeWidth(node) | Dynamic::StrokeOpacity(node) =
            row.what
        {
            if r.nodes.get(node as usize).is_none_or(|n| n.shape.is_none()) {
                return Err("invalid path row target".into());
            }
            o.extend(node.to_le_bytes());
        }
    }
    Ok(())
}

/// Checked binary encoding; refuses any record that exceeds the wire format's integer limits.
pub fn try_encode(r: &Record) -> Result<Vec<u8>, String> {
    let mut o = Vec::new();
    try_encode_into(r, &mut o)?;
    Ok(o)
}

/// Runtime ceilings for untrusted/streamed `VectorScene` records (`LLP 1210.000` D6.2).
pub const RUNTIME_MAX_NODES: usize = 256;
pub const RUNTIME_MAX_SEGMENTS: usize = 2_048;
pub const RUNTIME_MAX_DEPTH: usize = 8;
pub const RUNTIME_MAX_WIRE_BYTES: usize = 65_536;
pub const RUNTIME_MAX_COMPUTED_DASHES: usize = 1_000;
pub const RUNTIME_MIN_DASH_PERIOD: f32 = 0.25;
pub const RUNTIME_MAX_COORD: f32 = 100_000.0;
pub const RUNTIME_MAX_STROKE_WIDTH: f32 = 64.0;
pub const RUNTIME_MAX_MITER_LIMIT: f32 = 10.0;

#[inline]
fn step_seg_len(seg: Seg, (x, y, sx, sy): &mut (f32, f32, f32, f32)) -> f32 {
    match seg {
        Seg::Move(nx, ny) => {
            (*x, *y, *sx, *sy) = (nx, ny, nx, ny);
            0.0
        }
        Seg::Line(nx, ny) => {
            let d = (nx - *x).hypot(ny - *y);
            (*x, *y) = (nx, ny);
            d
        }
        Seg::Cubic(x1, y1, x2, y2, nx, ny) => {
            let d = (x1 - *x).hypot(y1 - *y) + (x2 - x1).hypot(y2 - y1) + (nx - x2).hypot(ny - y2);
            (*x, *y) = (nx, ny);
            d
        }
        Seg::Close => {
            let d = (*sx - *x).hypot(*sy - *y);
            (*x, *y) = (*sx, *sy);
            d
        }
    }
}

/// Conservative upper bound on a shape's perimeter/arc length for dash-budgeting.
pub fn estimate_path_length(g: &Geometry) -> f32 {
    match g {
        Geometry::Ellipse { rx, ry, .. } if rx.is_finite() && ry.is_finite() && *rx > 0.0 && *ry > 0.0 => {
            std::f32::consts::TAU * rx.hypot(*ry)
        }
        Geometry::Rect { w, h, .. } if w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0 => 2.0 * (w + h),
        Geometry::Path(segs) => {
            let mut st = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            segs.iter().map(|&seg| step_seg_len(seg, &mut st)).sum()
        }
        _ => 0.0,
    }
}

fn check_dash_budget_parts(len: f32, count: usize, period: f32, bad: bool) -> Result<(), &'static str> {
    if count == 0 {
        Ok(())
    } else if bad {
        Err("stroke-dasharray entry must be finite and non-negative")
    } else if !period.is_finite() {
        Err("stroke-dasharray period must be finite")
    } else if period < RUNTIME_MIN_DASH_PERIOD {
        Err("stroke-dasharray period is below minimum 0.25 user units")
    } else if !len.is_finite() || (len / period) * (count as f32) > RUNTIME_MAX_COMPUTED_DASHES as f32 {
        Err("stroke-dasharray exceeds maximum 1,000 computed dashes")
    } else {
        Ok(())
    }
}

/// Validates dash-array period and total computed dash count before 64x path expansion.
pub fn check_dash_budget(g: &Geometry, dashes: &[f32]) -> Result<(), &'static str> {
    let (period, bad) = dashes.iter().fold((0.0f32, false), |(p, b), &d| (p + d, b || !d.is_finite() || d < 0.0));
    let len = if dashes.is_empty() || bad { 0.0 } else { estimate_path_length(g) };
    check_dash_budget_parts(len, dashes.len(), period, bad)
}

/// Validates a binary vector record against runtime security ceilings without panicking.
pub fn validate_runtime_wire(bytes: &[u8]) -> Result<(), &'static str> {
    parse_runtime::<false>(bytes).map(|_| ())
}

/// Decodes and validates a binary vector record against runtime security ceilings without panicking.
pub fn decode_runtime(bytes: &[u8]) -> Result<Record, &'static str> {
    parse_runtime::<true>(bytes).map(|r| r.expect("record built"))
}

#[inline]
fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], &'static str> {
    let end = at.checked_add(n).filter(|&e| e <= bytes.len()).ok_or("truncated")?;
    let slice = &bytes[*at..end];
    *at = end;
    Ok(slice)
}

#[inline]
fn read_coords<const N: usize>(bytes: &[u8], at: &mut usize) -> Result<[f32; N], &'static str> {
    let raw = take(bytes, at, N * 4)?;
    let mut out = [0.0f32; N];
    for (slot, chunk) in out.iter_mut().zip(raw.chunks_exact(4)) {
        let v = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !(v.abs() <= RUNTIME_MAX_COORD) {
            return Err(if v.is_finite() { "coordinate out of [-1e5, 1e5] range" } else { "non-finite float" });
        }
        *slot = v;
    }
    Ok(out)
}

fn parse_runtime<const BUILD: bool>(bytes: &[u8]) -> Result<Option<Record>, &'static str> {
    if bytes.len() > RUNTIME_MAX_WIRE_BYTES {
        return Err("vector wire exceeds 64 KiB budget");
    }
    let mut at = 0usize;
    let u8r = |at: &mut usize| Ok(take(bytes, at, 1)?[0]);
    let u16r = |at: &mut usize| Ok(u16::from_le_bytes(take(bytes, at, 2)?.try_into().unwrap()));
    let u32r = |at: &mut usize| Ok(u32::from_le_bytes(take(bytes, at, 4)?.try_into().unwrap()));
    let f32r = |at: &mut usize| {
        let v = f32::from_le_bytes(take(bytes, at, 4)?.try_into().unwrap());
        v.is_finite().then_some(v).ok_or("non-finite float")
    };
    let flags = u8r(&mut at)?;
    let align = match u8r(&mut at)? {
        0 => Align::None,
        b @ 1..=9 => Align::Fit((b - 1) % 3, (b - 1) / 3),
        _ => return Err("unknown alignment"),
    };
    let (count, row_count) = (usize::from(u16r(&mut at)?), usize::from(u16r(&mut at)?));
    if count > RUNTIME_MAX_NODES {
        return Err("node count exceeds 256 limit");
    }
    let view_box = if flags & 1 != 0 { Some(read_coords::<4>(bytes, &mut at)?) } else { None };
    let label = if flags & 4 != 0 {
        let n = usize::from(u16r(&mut at)?);
        let s = core::str::from_utf8(take(bytes, &mut at, n)?).map_err(|_| "invalid utf8 label")?;
        BUILD.then(|| s.to_string())
    } else {
        None
    };
    let read_paint = |at: &mut usize| match u8r(at)? {
        0 => Ok(Paint::None),
        1 => Ok(Paint::Current),
        2 => u32r(at).map(|c| Paint::Color { light: c, dark: c }),
        3 => Ok(Paint::Color { light: u32r(at)?, dark: u32r(at)? }),
        4 => u16r(at)
            .and_then(|i| (usize::from(i) < row_count).then_some(Paint::Row(i)).ok_or("paint row index out of range")),
        _ => Err("unknown paint tag"),
    };
    // Each parent needs only its depth and one high bit to mark a shape.
    let mut meta = [0u8; RUNTIME_MAX_NODES];
    let mut nodes: Vec<Node> = Vec::with_capacity(usize::from(BUILD) * count.min((bytes.len() - at) / 4));
    let mut total_segs = 0usize;
    for i in 0..count {
        let parent_raw = u16r(&mut at)?;
        let (parent, depth) = if parent_raw == u16::MAX {
            (None, 0u8)
        } else {
            let p = usize::from(parent_raw);
            if p >= i {
                return Err("parent must precede child");
            } else if meta[p] & 0x80 != 0 {
                return Err("parent must be a group");
            }
            (Some(parent_raw), (meta[p] & 0x7f) + 1)
        };
        if usize::from(depth) > RUNTIME_MAX_DEPTH {
            return Err("group nesting exceeds depth 8");
        }
        let (kind, bits) = (u8r(&mut at)?, u8r(&mut at)?);
        meta[i] = depth | (u8::from(kind != 0) << 7);
        let transform = if bits & 1 != 0 { Some(read_coords::<6>(bytes, &mut at)?) } else { None };
        let opacity = if bits & 2 != 0 { f32r(&mut at)? } else { 1.0 };
        let shape = if kind != 0 {
            let mut s = Shape::blank(read_paint(&mut at)?, 0.0);
            s.fill_opacity = if bits & 32 != 0 { f32r(&mut at)? } else { 1.0 };
            s.even_odd = bits & 4 != 0;
            let (mut dash_count, mut dash_period, mut neg_dash) = (0usize, 0.0f32, false);
            if bits & 8 != 0 {
                s.stroke = read_paint(&mut at)?;
                s.width = f32r(&mut at)?;
                if !(0.0..=RUNTIME_MAX_STROKE_WIDTH).contains(&s.width) {
                    return Err("stroke width exceeds 64 limit");
                }
                const CAPS: [Cap; 3] = [Cap::Butt, Cap::Round, Cap::Square];
                const JOINS: [Join; 3] = [Join::Miter, Join::Round, Join::Bevel];
                s.cap = CAPS.get(usize::from(u8r(&mut at)?)).copied().unwrap_or(Cap::Butt);
                s.join = JOINS.get(usize::from(u8r(&mut at)?)).copied().unwrap_or(Join::Miter);
                s.miter = f32r(&mut at)?;
                if !(1.0..=RUNTIME_MAX_MITER_LIMIT).contains(&s.miter) {
                    return Err("miter limit out of [1, 10]");
                }
                if bits & 16 != 0 {
                    dash_count = usize::from(u8r(&mut at)?);
                    s.dashes.reserve(usize::from(BUILD) * dash_count.min((bytes.len() - at) / 4));
                    for _ in 0..dash_count {
                        let d = f32r(&mut at)?;
                        neg_dash |= d < 0.0;
                        dash_period += d;
                        if BUILD {
                            s.dashes.push(d);
                        }
                    }
                    s.dash_offset = f32r(&mut at)?;
                }
                if bits & 64 != 0 {
                    s.stroke_opacity = f32r(&mut at)?;
                }
            }
            let (geometry, path_len) = match kind {
                1 => {
                    let n = usize::from(u16r(&mut at)?);
                    total_segs = total_segs.saturating_add(n);
                    if total_segs > RUNTIME_MAX_SEGMENTS {
                        return Err("total segments exceed 2,048 limit");
                    }
                    let verbs = take(bytes, &mut at, n)?;
                    let mut segs = Vec::with_capacity(usize::from(BUILD) * n);
                    let (mut st, mut total) = ((0.0f32, 0.0f32, 0.0f32, 0.0f32), 0.0f32);
                    for &v in verbs {
                        let seg = match v {
                            0 => read_coords(bytes, &mut at).map(|[x, y]| Seg::Move(x, y))?,
                            1 => read_coords(bytes, &mut at).map(|[x, y]| Seg::Line(x, y))?,
                            2 => read_coords(bytes, &mut at).map(|[a, b, c, d, x, y]| Seg::Cubic(a, b, c, d, x, y))?,
                            3 => Seg::Close,
                            _ => return Err("unknown path verb"),
                        };
                        if dash_count > 0 {
                            total += step_seg_len(seg, &mut st);
                        }
                        if BUILD {
                            segs.push(seg);
                        }
                    }
                    (Geometry::Path(segs), total)
                }
                2 | 3 => {
                    total_segs = total_segs.saturating_add(if kind == 2 { 6 } else { 10 });
                    if total_segs > RUNTIME_MAX_SEGMENTS {
                        return Err("total segments exceed 2,048 limit");
                    }
                    let g = if kind == 2 {
                        read_coords(bytes, &mut at).map(|[cx, cy, rx, ry]| Geometry::Ellipse { cx, cy, rx, ry })?
                    } else {
                        read_coords(bytes, &mut at).map(|[x, y, w, h, rx, ry]| Geometry::Rect { x, y, w, h, rx, ry })?
                    };
                    let len = if dash_count > 0 { estimate_path_length(&g) } else { 0.0 };
                    (g, len)
                }
                _ => return Err("unknown node kind"),
            };
            check_dash_budget_parts(path_len, dash_count, dash_period, neg_dash)?;
            s.geometry = geometry;
            BUILD.then_some(s)
        } else {
            None
        };
        if BUILD {
            nodes.push(Node { parent, transform, opacity, shape });
        }
    }
    if row_count > (bytes.len() - at) / 5 {
        return Err("truncated");
    }
    let mut rows = Vec::with_capacity(usize::from(BUILD) * row_count);
    for _ in 0..row_count {
        let site = u32r(&mut at)?;
        const ROWS: [Dynamic; 3] = [Dynamic::Fill, Dynamic::Stroke, Dynamic::Color];
        let what = ROWS.get(usize::from(u8r(&mut at)?)).copied().ok_or("invalid runtime vector row")?;
        if BUILD {
            rows.push(Row { site, what });
        }
    }
    (at == bytes.len())
        .then(|| BUILD.then_some(Record { view_box, align, slice: flags & 2 != 0, label, nodes, rows }))
        .ok_or("trailing bytes")
}

fn paint(o: &mut Vec<u8>, p: Paint) {
    match p {
        Paint::None => o.push(0),
        Paint::Current => o.push(1),
        Paint::Color { light, dark } if light == dark => {
            o.push(2);
            o.extend(light.to_le_bytes());
        }
        Paint::Color { light, dark } => {
            o.push(3);
            o.extend(light.to_le_bytes());
            o.extend(dark.to_le_bytes());
        }
        Paint::Row(i) => {
            o.push(4);
            o.extend(i.to_le_bytes());
        }
    }
}
