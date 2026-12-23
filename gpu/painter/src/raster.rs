use crate::*;
pub const STRIP_HEIGHT: u32 = 4;
#[derive(Clone, Default, Debug)]
pub struct RasterStats {
    pub edge_tiles_visited: u64,
    pub atlas_bytes_written: u64,
    pub solid_spans_emitted: u64,
    pub masked_spans_emitted: u64,
    /// Samples a shadow blur reads: six passes over the shape's box grown by
    /// the blur's reach.
    pub blur_samples: u64,
}
#[derive(Clone, Debug)]
pub struct RowSpan {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub bytes: Vec<u8>,
}
impl RowSpan {
    pub fn at(&self, x: u32) -> u8 {
        if self.bytes.is_empty() {
            255
        } else {
            self.bytes[(x - self.x) as usize]
        }
    }
    pub(crate) fn end(&self) -> u32 {
        self.x + self.width
    }
}
#[derive(Clone, Default, Debug)]
pub struct SparseStripMask {
    pub spans: Vec<RowSpan>,
    pub stats: RasterStats,
}
impl SparseStripMask {
    pub fn coverage(&self, x: u32, y: u32) -> u8 {
        let i = self.spans.partition_point(|s| (s.y, s.end()) <= (y, x));
        self.spans
            .get(i)
            .filter(|s| s.y == y && s.x <= x)
            .map_or(0, |s| s.at(x))
    }
    pub(crate) fn run(&mut self, x: u32, y: u32, width: u32, byte: u8) {
        if byte == 0 || width == 0 {
            return;
        }
        let solid = byte == 255;
        if cfg!(debug_assertions) && !solid {
            self.stats.atlas_bytes_written += u64::from(width)
        }
        if let Some(s) = self.spans.last_mut()
            && s.y == y
            && s.end() == x
            && s.bytes.is_empty() == solid
        {
            s.width += width;
            if !solid {
                s.bytes.resize(s.width as usize, byte)
            }
            return;
        }
        let bytes = if solid {
            if cfg!(debug_assertions) {
                self.stats.solid_spans_emitted += 1;
            }
            vec![]
        } else {
            if cfg!(debug_assertions) {
                self.stats.masked_spans_emitted += 1;
            }
            vec![byte; width as usize]
        };
        self.spans.push(RowSpan { x, y, width, bytes })
    }
}
#[derive(Clone, Copy)]
struct Edge {
    a: Point,
    b: Point,
    dir: i32,
}
impl Edge {
    fn x(self, y: f32) -> f32 {
        self.a[0] + (y - self.a[1]) / (self.b[1] - self.a[1]) * (self.b[0] - self.a[0])
    }
}
pub(crate) fn axis_rect(path: &Path, t: Transform) -> Option<[f32; 4]> {
    let [a, b, c, d, ..] = t.0;
    if !((b == 0. && c == 0.) || (a == 0. && d == 0.)) {
        return None;
    }
    let [
        PathVerb::Move(p0),
        PathVerb::Line(p1),
        PathVerb::Line(p2),
        PathVerb::Line(p3),
        PathVerb::Close,
    ] = path.verbs()
    else {
        return None;
    };
    let corners = [p0, p1, p2, p3].map(|p| t.map_point(*p));
    if corners.iter().flatten().all(|v| v.abs() <= DEVICE_LIMIT) {
        clip::axis_bounds(corners)
    } else {
        None
    }
}

pub(crate) fn raster_axis_rect(
    [raw_x0, raw_y0, raw_x1, raw_y1]: [f32; 4],
    w: u32,
    h: u32,
) -> SparseStripMask {
    let mut mask = SparseStripMask::default();
    let (x0, x1) = (raw_x0.max(0.), raw_x1.min(w as f32));
    let (y0, y1) = (raw_y0.max(0.), raw_y1.min(h as f32));
    if x1 <= x0 || y1 <= y0 {
        return mask;
    }
    let rows = y0 as u32..y1.ceil() as u32;
    let first = x0 as u32;
    let last = x1.ceil() as u32 - 1;
    let quant = |a: f32| (a.clamp(0., 1.) * 255.).round() as u8;
    // Keep row's strip origin and ramp's subtraction order. In a single
    // column both edges contribute to the same pixel before quantization.
    let left = 1. - (x0 - first as f32);
    let right = 1. - ((x1 - first as f32) - (last - first) as f32);
    // A subpixel sliver can round to zero on every row.
    if x1 - x0 >= 1. / 255. {
        mask.spans.reserve(rows.len());
    }
    for y in rows {
        let strip = y / STRIP_HEIGHT * STRIP_HEIGHT;
        let top = (y - strip) as f32;
        let dy = (raw_y1 - strip as f32).min(top + 1.) - (raw_y0 - strip as f32).max(top);
        if dy <= 0. {
            continue;
        }
        if first == last {
            mask.run(first, y, 1, quant(dy * left - dy * right));
        } else {
            mask.run(first, y, 1, quant(dy * left));
            if last > first + 1 {
                mask.run(first + 1, y, last - first - 1, quant(dy));
            }
            mask.run(last, y, 1, quant(dy - dy * right));
        }
        if cfg!(debug_assertions) {
            mask.stats.edge_tiles_visited += if first == last { 2 } else { 4 };
        }
    }
    mask
}

pub fn rasterize(
    path: &Path,
    rule: FillRule,
    t: Transform,
    width: u32,
    height: u32,
) -> SparseStripMask {
    if let Some(rect) = axis_rect(path, t) {
        return raster_axis_rect(rect, width, height);
    }
    raster_contours(&path.flatten(t), rule, width, height)
}

#[derive(Default)]
pub(crate) struct RasterArena {
    contours: Vec<Contour>,
    scan: Scan,
}

#[derive(Default)]
struct Scan {
    edges: Vec<Edge>,
    starts: Vec<usize>,
    active: Vec<usize>,
    row: RowScratch,
}

impl RasterArena {
    pub(crate) fn rasterize_general(
        &mut self,
        path: &Path,
        rule: FillRule,
        t: Transform,
        width: u32,
        height: u32,
    ) -> SparseStripMask {
        path.flatten_into(t, &mut Allowance::unlimited(), &mut self.contours)
            .expect("an unlimited allowance");
        raster_edges(&self.contours, &mut self.scan, rule, width, height)
    }
}

#[derive(Default)]
struct RowScratch {
    local: Vec<Edge>,
    edges: Vec<Edge>,
    cuts: Vec<f32>,
    sweep: Vec<(f32, usize)>,
    events: Vec<(u32, f32, f32)>,
}

pub(crate) fn raster_contours(cs: &[Contour], rule: FillRule, w: u32, h: u32) -> SparseStripMask {
    raster_edges(cs, &mut Scan::default(), rule, w, h)
}

fn raster_edges(
    cs: &[Contour],
    scan: &mut Scan,
    rule: FillRule,
    w: u32,
    h: u32,
) -> SparseStripMask {
    let Scan {
        edges,
        starts,
        active,
        row: scratch,
    } = scan;
    edges.clear();
    let cap: usize = cs.iter().map(|c| c.points.len()).sum();
    edges.reserve(cap);
    for c in cs {
        for (&a, &b) in c.points.iter().zip(c.points.iter().cycle().skip(1)) {
            if a[1] < b[1] {
                edges.push(Edge { a, b, dir: 1 })
            } else if a[1] > b[1] {
                edges.push(Edge {
                    a: b,
                    b: a,
                    dir: -1,
                })
            }
        }
    }
    let mut mask = SparseStripMask::default();
    // Stable indices preserve contour order for coincident crossings.
    starts.clear();
    starts.extend(0..edges.len());
    starts.sort_by(|&a, &b| edges[a].a[1].total_cmp(&edges[b].a[1]));
    active.clear();
    let mut next = 0;
    let mut y = 0;
    while y < h {
        if active.is_empty() {
            let Some(&i) = starts.get(next) else { break };
            y = y.max((edges[i].a[1] as u32) / STRIP_HEIGHT * STRIP_HEIGHT);
            if y >= h {
                break;
            }
        }
        active.retain(|&i| edges[i].b[1] > y as f32);
        let end = y.saturating_add(STRIP_HEIGHT).min(h);
        while next < starts.len() && edges[starts[next]].a[1] < (end as f32) {
            let i = starts[next];
            if edges[i].b[1] > y as f32 {
                active.push(i)
            }
            next += 1
        }
        if active.is_empty() {
            y = end;
            continue;
        }
        let left = active
            .iter()
            .map(|&i| edges[i].a[0].min(edges[i].b[0]) as u32)
            .min()
            .unwrap_or(0)
            .min(w);
        scratch.local.clear();
        scratch.local.extend(active.iter().map(|&i| {
            let mut e = edges[i];
            e.a[0] -= left as f32;
            e.b[0] -= left as f32;
            e.a[1] -= y as f32;
            e.b[1] -= y as f32;
            e
        }));
        for dy in 0..end - y {
            row(&mut mask, scratch, dy, y + dy, left..w, rule)
        }
        y = end;
    }
    mask
}
// Integral over unit time of clamp(x(t) - pixel, 0, 1) for a linear boundary.
fn ramp(a: f32, b: f32, pixel: u32) -> f32 {
    let lo = a.min(b) - pixel as f32;
    let hi = a.max(b) - pixel as f32;
    if lo >= 1. {
        return 1.;
    }
    if hi <= 0. {
        return 0.;
    }
    if lo >= 0. && hi <= 1. {
        return (lo + hi) * 0.5;
    }
    let l = lo.max(0.);
    let r = hi.min(1.);
    ((r - l) * (r + l) * 0.5 + (hi - 1.).max(0.)) / (hi - lo)
}
fn row(
    mask: &mut SparseStripMask,
    scratch: &mut RowScratch,
    dy: u32,
    y: u32,
    columns: std::ops::Range<u32>,
    rule: FillRule,
) {
    let width = columns.end - columns.start;
    let top = dy as f32;
    let bottom = top + 1.;
    scratch.edges.clear();
    scratch.edges.extend(
        scratch
            .local
            .iter()
            .copied()
            .filter(|e| e.a[1] < bottom && e.b[1] > top),
    );
    if scratch.edges.is_empty() {
        return;
    }
    scratch.cuts.clear();
    scratch.cuts.extend_from_slice(&[top, bottom]);
    for (i, e) in scratch.edges.iter().enumerate() {
        scratch
            .cuts
            .extend_from_slice(&[e.a[1].max(top), e.b[1].min(bottom)]);
        for f in &scratch.edges[..i] {
            let a = top.max(e.a[1]).max(f.a[1]);
            let b = bottom.min(e.b[1]).min(f.b[1]);
            if a >= b {
                continue;
            }
            let u = e.x(a) - f.x(a);
            let v = e.x(b) - f.x(b);
            if (u < 0. && v > 0.) || (u > 0. && v < 0.) {
                scratch.cuts.push(a + (b - a) * (u / (u - v)))
            }
        }
    }
    scratch.cuts.sort_unstable_by(f32::total_cmp);
    scratch.cuts.dedup();
    // Each boundary contributes its partial pixels and one constant suffix.
    // Stored in a Vec sorted by column x and coalesced before sweeping (avoids BTreeMap in wasm32).
    scratch.events.clear();
    for slab in scratch.cuts.windows(2) {
        let (a, b) = (slab[0], slab[1]);
        let mid = (a + b) * 0.5;
        scratch.sweep.clear();
        for (idx, e) in scratch.edges.iter().enumerate() {
            if e.a[1] <= a && e.b[1] >= b {
                scratch.sweep.push((e.x(mid), idx));
            }
        }
        scratch
            .sweep
            .sort_unstable_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.cmp(&y.1)));
        let mut winding = 0;
        let mut inside = false;
        for &(_, idx) in &scratch.sweep {
            let e = scratch.edges[idx];
            winding += e.dir;
            let fill = match rule {
                FillRule::NonZero => winding != 0,
                FillRule::EvenOdd => winding % 2 != 0,
            };
            if inside == fill {
                continue;
            }
            inside = fill;
            let sign = if fill { b - a } else { a - b };
            let (u, v) = (e.x(a), e.x(b));
            let start = (u.min(v).floor() as u32).min(width);
            let end = (u.max(v).ceil() as u32).min(width);
            for x in start..end {
                scratch.events.push((x, 0.0, sign * (1. - ramp(u, v, x))));
                if cfg!(debug_assertions) {
                    mask.stats.edge_tiles_visited += 1;
                }
            }
            if cfg!(debug_assertions) {
                mask.stats.edge_tiles_visited += 1;
            }
            scratch.events.push((end, sign, 0.0));
        }
    }
    scratch.events.sort_by_key(|&(x, _, _)| x);
    let quant = |a: f32| (a.clamp(0., 1.) * 255.).round() as u8;
    let mut base = 0.;
    let mut prev = 0;
    let mut i = 0;
    while i < scratch.events.len() {
        let x = scratch.events[i].0;
        let mut delta = 0.0f32;
        let mut partial = 0.0f32;
        while i < scratch.events.len() && scratch.events[i].0 == x {
            delta += scratch.events[i].1;
            partial += scratch.events[i].2;
            i += 1;
        }
        if x > prev {
            mask.run(columns.start + prev, y, x - prev, quant(base))
        }
        base += delta;
        if x < width {
            mask.run(columns.start + x, y, 1, quant(base + partial))
        }
        prev = x + 1;
    }
}

#[cfg(test)]
#[path = "raster_tests.rs"]
mod tests;
