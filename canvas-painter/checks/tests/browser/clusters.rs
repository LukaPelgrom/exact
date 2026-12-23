//! The ledger's differing and unsupported cases, clustered by the Canvas
//! feature at work and by the kind and size of the difference, largest
//! cluster first. A reading for the person working the ledger down: it
//! judges nothing, and the ledger's verdicts stay the comparison's.
//!
//! The feature is read from the case's records, the first of a fixed
//! precedence that the case uses. Each differing bitmap pixel is placed by
//! its class (decided by the geometry, or partial and beside a partial
//! pixel) and, for a stroke, by its distance from the path's points: a cap
//! near an open subpath's end, a join near an inner vertex, and for a dashed
//! stroke a decided pixel near one of its dash ends is a dash boundary (the
//! ends walked along the recorded points, canvas coordinates as the list
//! carries them, with the dash list and offset in force at the stroke). A
//! case's place is that of its worst failing pixel (a decided pixel that
//! differs, or a partial one past the edge band), with the bitmap's counts; a
//! case whose bitmap matches is placed at the comparison that failed it,
//! with that comparison's own counts. A place is measured; a cause written
//! beside a cluster elsewhere is inferred unless a check in the tree measures
//! it.
use crate::compare::{Comparison, EDGE_DELTA};
use exact_canvas::list::{Op, records};
use std::collections::BTreeMap;

pub struct Profile {
    pub name: String,
    pub feature: &'static str,
    pub place: String,
    pub pixels: usize,
    pub max: u8,
}

#[derive(Default)]
struct Geometry {
    ends: Vec<[f64; 2]>,
    vertices: Vec<[f64; 2]>,
    segments: Vec<[[f64; 2]; 2]>,
    /// Where a dash begins or ends, in canvas coordinates.
    dash_ends: Vec<[f64; 2]>,
    half_width: f64,
}

/// The dash ends along `points` (closed when `closed`), the dash list
/// `lengths` and `offset` scaled to canvas units by `scale`.
fn dash_ends(
    points: &[[f64; 2]],
    closed: bool,
    lengths: &[f64],
    offset: f64,
    scale: f64,
) -> Vec<[f64; 2]> {
    let period: f64 = lengths.iter().sum::<f64>() * scale;
    if period.is_nan() || period <= 0. || lengths.is_empty() {
        return vec![];
    }
    let close = closed.then(|| [points[points.len() - 1], points[0]]);
    let segments = points.windows(2).map(|w| [w[0], w[1]]).chain(close);
    let mut out = vec![];
    // The distance to the next end, and the interval it closes.
    let mut phase = (offset * scale).rem_euclid(period);
    let mut index = 0;
    while phase >= lengths[index] * scale {
        phase -= lengths[index] * scale;
        index = (index + 1) % lengths.len();
    }
    let mut next = lengths[index] * scale - phase;
    for [a, b] in segments {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut at = 0.;
        while at + next <= length && out.len() < 4096 {
            at += next;
            let t = at / length;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            index = (index + 1) % lengths.len();
            next = lengths[index] * scale;
            if next == 0. && lengths.iter().all(|&l| l == 0.) {
                break;
            }
        }
        next -= length - at;
    }
    out
}

#[derive(Default)]
struct Features {
    used: Vec<&'static str>,
    stroke: Option<Geometry>,
    dashed: bool,
}

/// The precedence of features, most specific first.
const PRECEDENCE: [&str; 15] = [
    "text",
    "put-image-data",
    "image",
    "pattern",
    "shadow",
    "gradient",
    "blend",
    "clear",
    "dashed stroke",
    "clip",
    "curved stroke",
    "stroke",
    "translucent",
    "curved fill",
    "fill",
];

fn features(lists: &[Vec<u8>]) -> Features {
    let mut f = Features::default();
    let mut used = std::collections::BTreeSet::new();
    let mut matrix = [1., 0., 0., 1., 0., 0.];
    let mut stack = vec![];
    let (mut width, mut dash, mut offset) = (1f64, vec![], 0f64);
    let mut subpath: Vec<[f64; 2]> = vec![];
    let mut path: Vec<(Vec<[f64; 2]>, bool)> = vec![];
    let mut curved = false;
    let map =
        |m: [f64; 6], x: f64, y: f64| [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
    let mut geometry = Geometry::default();
    let stroked = |path: &[(Vec<[f64; 2]>, bool)],
                   m: [f64; 6],
                   width: f64,
                   dash: &[f64],
                   offset: f64,
                   g: &mut Geometry| {
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        g.half_width = g.half_width.max(width * scale / 2.);
        for (points, closed) in path {
            g.dash_ends
                .extend(dash_ends(points, *closed, dash, offset, scale));
            match (points.first(), points.last(), closed) {
                (Some(&a), Some(&b), false) => {
                    g.ends.extend([a, b]);
                    g.vertices
                        .extend(points.get(1..points.len() - 1).unwrap_or_default());
                }
                _ => g.vertices.extend(points),
            }
            let close = closed.then(|| [points[points.len() - 1], points[0]]);
            g.segments
                .extend(points.windows(2).map(|w| [w[0], w[1]]).chain(close));
        }
    };
    let flush = |subpath: &mut Vec<[f64; 2]>, path: &mut Vec<_>, closed: bool| {
        if !subpath.is_empty() {
            path.push((std::mem::take(subpath), closed));
        }
    };
    for list in lists {
        for r in records(list).unwrap_or_default() {
            let at = |i: usize| r.at(i);
            match r.op {
                Op::Save => stack.push((matrix, dash.clone(), offset)),
                Op::Restore => {
                    if let Some(saved) = stack.pop() {
                        (matrix, dash, offset) = saved;
                    }
                }
                Op::Reset => (matrix, dash, offset) = ([1., 0., 0., 1., 0., 0.], vec![], 0.),
                Op::SetTransform => matrix = [0, 1, 2, 3, 4, 5].map(at),
                Op::LineWidth => width = at(0),
                Op::LineDash => dash = r.operands().collect(),
                Op::LineDashOffset => offset = at(0),
                Op::FillText | Op::StrokeText => _ = used.insert("text"),
                Op::PutImageData => _ = used.insert("put-image-data"),
                Op::DrawImage => _ = used.insert("image"),
                Op::FillPattern | Op::StrokePattern => _ = used.insert("pattern"),
                Op::FillGradient | Op::StrokeGradient => _ = used.insert("gradient"),
                Op::ShadowColor if at(3) > 0. => _ = used.insert("shadow"),
                Op::Composite if at(0) != 0. => _ = used.insert("blend"),
                Op::GlobalAlpha if at(0) < 1. => _ = used.insert("translucent"),
                Op::FillColor | Op::StrokeColor if at(3) < 1. => _ = used.insert("translucent"),
                Op::ClearRect => _ = used.insert("clear"),
                Op::Clip | Op::ClipPath => _ = used.insert("clip"),
                Op::BeginPath => {
                    subpath.clear();
                    path.clear();
                    curved = false;
                }
                Op::MoveTo | Op::PathMoveTo => {
                    flush(&mut subpath, &mut path, false);
                    subpath.push([at(0), at(1)]);
                }
                Op::LineTo | Op::PathLineTo => subpath.push([at(0), at(1)]),
                Op::QuadTo | Op::PathQuadTo => {
                    curved = true;
                    subpath.push([at(2), at(3)]);
                }
                Op::CubicTo | Op::PathCubicTo => {
                    curved = true;
                    subpath.push([at(4), at(5)]);
                }
                Op::ClosePath | Op::PathClose => flush(&mut subpath, &mut path, true),
                Op::Fill | Op::FillPath | Op::FillRect => {
                    used.insert(if curved { "curved fill" } else { "fill" });
                }
                Op::Stroke | Op::StrokePath | Op::StrokeRect => {
                    let mut shape = path.clone();
                    if !subpath.is_empty() {
                        shape.push((subpath.clone(), false));
                    }
                    if r.op == Op::StrokeRect {
                        let [x, y, w, h] = [0, 1, 2, 3].map(at);
                        let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
                        shape = vec![(corners.map(|[u, v]| map(matrix, u, v)).to_vec(), true)];
                    }
                    // A stroke's points are in canvas space; its width is
                    // under the matrix at the stroke.
                    let dashed = dash.iter().any(|&v| v > 0.);
                    stroked(
                        &shape,
                        matrix,
                        width,
                        if dashed { &dash } else { &[] },
                        offset,
                        &mut geometry,
                    );
                    used.insert(match () {
                        _ if dashed => "dashed stroke",
                        _ if curved => "curved stroke",
                        _ => "stroke",
                    });
                    f.dashed |= dashed;
                }
                _ => {}
            }
            if matches!(r.op, Op::StrokePath | Op::FillPath | Op::ClipPath) {
                subpath.clear();
                path.clear();
            }
        }
    }
    f.used = PRECEDENCE
        .into_iter()
        .filter(|p| used.contains(p))
        .collect();
    if !geometry.ends.is_empty() || !geometry.vertices.is_empty() {
        f.stroke = Some(geometry);
    }
    f
}

fn place(f: &Features, x: usize, y: usize, decided: bool) -> &'static str {
    let p = [x as f64 + 0.5, y as f64 + 0.5];
    let near =
        |points: &[[f64; 2]], r: f64| points.iter().any(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= r);
    let feature = f.used.first().copied().unwrap_or("fill");
    if let Some(g) = &f.stroke
        && !matches!(
            feature,
            "text" | "image" | "pattern" | "gradient" | "shadow"
        )
    {
        let r = g.half_width * std::f64::consts::SQRT_2 + 1.;
        if near(&g.ends, r) {
            return "cap";
        }
        if near(&g.vertices, 2. * r) {
            return "join";
        }
        let on = |[a, b]: [[f64; 2]; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx * dx + dy * dy;
            let t = if length > 0. {
                (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0., 1.)
            } else {
                0.
            };
            (a[0] + t * dx - p[0]).hypot(a[1] + t * dy - p[1]) <= r
        };
        if f.dashed && decided && g.segments.iter().any(|&s| on(s)) && near(&g.dash_ends, r) {
            return "dash boundary";
        }
    }
    match (feature, decided) {
        ("image" | "pattern" | "put-image-data", false) => "image edge",
        ("image" | "pattern" | "put-image-data", true) => "image interior",
        ("gradient", true) => "gradient interior",
        ("shadow", _) => "shadow",
        ("blend", true) => "blended interior",
        (_, false) => "edge",
        (_, true) => "decided pixel",
    }
}

/// A differing case's profile from its bitmap, the browser's, and the
/// pixel classes; `at` names a failing comparison other than the bitmap.
pub fn profile(
    name: &str,
    lists: &[Vec<u8>],
    bgra: &[u8],
    rgba: &[u8],
    class: &[u8],
    at: Option<(&str, &Comparison)>,
    size: usize,
) -> Profile {
    let f = features(lists);
    let mut worst: Option<(u8, &str)> = None;
    let (mut pixels, mut max) = (0, 0u8);
    for (i, (p, b)) in std::iter::zip(bgra.as_chunks::<4>().0, rgba.as_chunks::<4>().0).enumerate()
    {
        let a = u32::from(b[3]);
        let premul = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
        let ours = [p[2], p[1], p[0], p[3]];
        let theirs = [premul(b[0]), premul(b[1]), premul(b[2]), b[3]];
        let delta = (0..4).map(|k| ours[k].abs_diff(theirs[k])).max().unwrap();
        if delta == 0 {
            continue;
        }
        pixels += 1;
        max = max.max(delta);
        let decided = class[i] == 0;
        if (decided || delta > EDGE_DELTA) && worst.is_none_or(|(d, _)| delta > d) {
            worst = Some((delta, place(&f, i % size, i / size, decided)));
        }
    }
    if let Some((_, failed)) = at {
        // The failing comparison's own counts, not the bitmap's.
        pixels = failed.interior.over + failed.edge.over;
        max = failed.worst[2] as u8;
    }
    let place = match at.map(|(at, _)| at) {
        Some(at) => {
            let component = at.split(' ').next().unwrap_or(at);
            match component {
                "shape" => "shape at four times the scale".to_owned(),
                "coverage" => "the draw's own coverage".to_owned(),
                "shadow" => "the shadow alone".to_owned(),
                other => other.to_owned(),
            }
        }
        None => worst.map_or("nowhere", |(_, p)| p).to_owned(),
    };
    Profile {
        name: name.to_owned(),
        feature: f.used.first().copied().unwrap_or("fill"),
        place,
        pixels,
        max,
    }
}

/// An unsupported case: its feature is the refused call.
pub fn refused(name: &str, call: &str) -> Profile {
    Profile {
        name: name.to_owned(),
        feature: "refused",
        place: call.to_owned(),
        pixels: 0,
        max: 0,
    }
}

fn size(max: u8) -> &'static str {
    match max {
        0 => "-",
        1 => "1",
        2..=3 => "2-3",
        4..=16 => "4-16",
        17..=48 => "17-48",
        49..=127 => "49-127",
        _ => "128-255",
    }
}

/// The table, largest cluster first: cases, differing pixels, the largest
/// channel difference, the cluster, and three of its cases.
pub fn table(profiles: &[Profile]) -> String {
    let mut clusters = BTreeMap::<(&str, &str, &str), Vec<&Profile>>::new();
    for p in profiles {
        clusters
            .entry((p.feature, p.place.as_str(), size(p.max)))
            .or_default()
            .push(p);
    }
    let mut rows: Vec<_> = clusters.into_iter().collect();
    rows.sort_by_key(|(key, cases)| {
        let pixels: usize = cases.iter().map(|c| c.pixels).sum();
        (
            std::cmp::Reverse(cases.len()),
            std::cmp::Reverse(pixels),
            *key,
        )
    });
    let mut out = String::from("# cases\tpixels\tmax\tfeature\twhere\tsize\texamples\n");
    for ((feature, place, size), cases) in rows {
        let pixels: usize = cases.iter().map(|c| c.pixels).sum();
        let max = cases.iter().map(|c| c.max).max().unwrap_or(0);
        let examples: Vec<_> = cases.iter().take(3).map(|c| c.name.as_str()).collect();
        out.push_str(&format!(
            "{}\t{pixels}\t{max}\t{feature}\t{place}\t{size}\t{}\n",
            cases.len(),
            examples.join(" ")
        ));
    }
    out
}

#[test]
fn seeded_a_dashed_stroke_difference_is_placed_at_its_cap_or_boundary() {
    use exact_canvas::list::Writer;
    let mut w = Writer::new();
    w.op(Op::LineWidth, &[4.]);
    w.op(Op::LineDash, &[12., 4.]);
    w.op(Op::BeginPath, &[]);
    w.op(Op::MoveTo, &[2., 8.]);
    w.op(Op::LineTo, &[30., 8.]);
    w.op(Op::Stroke, &[]);
    let lists = vec![w.finish()];
    let size = 32;
    let browser = vec![0u8; size * size * 4];
    let class = vec![0u8; size * size];
    let at = |x: usize, y: usize| {
        let mut ours = vec![0u8; size * size * 4];
        ours[(y * size + x) * 4 + 3] = 255;
        profile("case", &lists, &ours, &browser, &class, None, size)
    };
    let end = at(2, 8);
    assert_eq!(
        (end.feature, end.place.as_str(), end.max),
        ("dashed stroke", "cap", 255)
    );
    // Dash ends at 14, 18 and 30: x 14 is one, x 8 is mid-dash.
    assert_eq!(at(14, 8).place, "dash boundary");
    assert_eq!(at(8, 8).place, "decided pixel");
    assert_eq!(at(16, 28).place, "decided pixel");
    // A failing comparison's own counts when the bitmap matches.
    let mut failed = Comparison::default();
    failed.edge.over = 3;
    failed.worst = [4, 4, 60];
    let clean = profile(
        "case",
        &lists,
        &browser,
        &browser,
        &class,
        Some(("shape 0", &failed)),
        size,
    );
    assert_eq!((clean.pixels, clean.max), (3, 60));
    let t = table(&[end, at(14, 8), at(18, 8), refused("text", "fillText")]);
    let first = t.lines().nth(1).unwrap();
    assert!(
        first.starts_with("2\t2\t255\tdashed stroke\tdash boundary"),
        "{t}"
    );
}
